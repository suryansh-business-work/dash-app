//! Payroll runs: a month drafted into one salary line per person, checked (issues, adjustments, holds), approved,
//! sent back or released. Releasing publishes the payable lines, which become payslips on the Employee portal.

use super::pay_month::{Kept, Worked, line_for, load_inputs, rework, work_out};
use super::{desk_user, not_own};
use crate::mails;
use crate::rules::amount::short;
use crate::rules::input::{
    Check, LineAdjustmentInput, Said, check_line_adjustment, clean, is_month,
};
use crate::rules::pay_types::Basis;
use crate::rules::payroll::{
    BLOCKING, NOTE_MAX, can_edit_run, can_release_run, can_return_run, is_payable,
    months_due_for_draft, pay_date_for,
};
use crate::rules::{now, to_paise, to_rupees};
use crate::store::{self, Settings, b, conflict, event, n, opt, push_json, s, save};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use mongodb::bson::doc;
use portal_engine::calendar::{month_length, month_name, shift_month};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::payslip::{self, Payslip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::org_name;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

fn not_draft() -> ApiError {
    conflict("Only a draft run can change. Send it back to draft first.")
}

pub fn by_run(run_id: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("run".into(), json!(run_id));
    m
}

fn issues_of(v: &Map<String, Value>) -> Vec<&str> {
    v.get("issues")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn is_blocked(line: &RecordView) -> bool {
    !b(&line.values, "held") && issues_of(&line.values).iter().any(|i| BLOCKING.contains(i))
}

async fn lines_of_run(records: &Records, org: &str, run_id: &str) -> ApiResult<Vec<RecordView>> {
    let mut lines = records.all(org, "payroll-lines", &by_run(run_id)).await?;
    lines.sort_by_key(|l| s(&l.values, "employeeName").to_lowercase());
    Ok(lines)
}

/// The run's totals from its lines, saved with `extra` (status, history…).
async fn save_totals(
    records: &Records,
    org: &str,
    run: &RecordView,
    mut extra: Map<String, Value>,
    actor: &Actor,
) -> ApiResult<(RecordView, Vec<RecordView>)> {
    let lines = lines_of_run(records, org, &run.id).await?;
    let sum = |k: &str| {
        to_rupees(
            lines
                .iter()
                .map(|l| to_paise(n(&l.values, k).unwrap_or(0.0)))
                .sum(),
        )
    };
    extra.insert("employees".into(), json!(lines.len()));
    extra.insert(
        "held".into(),
        json!(lines.iter().filter(|l| b(&l.values, "held")).count()),
    );
    extra.insert("gross".into(), json!(sum("gross")));
    extra.insert("deductions".into(), json!(sum("deductions")));
    extra.insert("net".into(), json!(sum("net")));
    extra.insert("employer".into(), json!(sum("employer")));
    extra.insert(
        "blocking".into(),
        json!(lines.iter().filter(|l| is_blocked(l)).count()),
    );
    let run = save(records, org, "payroll-runs", run, extra, actor).await?;
    Ok((run, lines))
}

/// Saves the lines as they work out now; lines of people no longer paid go.
async fn compute(records: &Records, org: &str, run: &RecordView, actor: &Actor) -> ApiResult<()> {
    for worked in work_out(records, org, run, actor).await? {
        match worked {
            (Some(l), Some(values)) => {
                save(records, org, "payroll-lines", &l, values, actor).await?;
            }
            (None, Some(values)) => {
                records
                    .create(org, "payroll-lines", &values, None, actor)
                    .await?;
            }
            (Some(l), None) => {
                store::remove(records, org, "payroll-lines", &l.id, actor).await?;
            }
            (None, None) => {}
        }
    }
    Ok(())
}

/// Would this line be saved differently now? Only what decides the pay counts, not a new name or code.
fn is_stale((old, now): &Worked) -> bool {
    let (Some(old), Some(now)) = (old, now) else {
        return true;
    };
    let money = |v: &Map<String, Value>| {
        [
            "payableDays",
            "lopDays",
            "gross",
            "deductions",
            "net",
            "employer",
        ]
        .map(|k| to_paise(n(v, k).unwrap_or(0.0)))
    };
    let issues = |v: &Map<String, Value>| -> HashSet<String> {
        issues_of(v).into_iter().map(str::to_owned).collect()
    };
    money(&old.values) != money(now)
        || issues(&old.values) != issues(now)
        || s(&old.values, "breakdown") != s(now, "breakdown")
}

/// Whose salary in a draft run no longer matches their pay, leave, targets or bank details, by name.
async fn stale_people(
    records: &Records,
    org: &str,
    run: &RecordView,
    actor: &Actor,
) -> ApiResult<Vec<String>> {
    if !can_edit_run(s(&run.values, "status")) {
        return Ok(Vec::new());
    }
    let mut names: Vec<String> = work_out(records, org, run, actor)
        .await?
        .iter()
        .filter(|w| is_stale(w))
        .map(|(old, now)| {
            let values = now.as_ref().or(old.as_ref().map(|l| &l.values));
            values
                .map(|v| s(v, "employeeName").to_owned())
                .unwrap_or_default()
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names)
}

/// "Asha, Ravi": at most five names, then how many more.
fn some_names(names: &[String]) -> String {
    let shown = names[..names.len().min(5)].join(", ");
    match names.len().saturating_sub(5) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

async fn run_of(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    store::live(records, org, "payroll-runs", id, "No such payroll run.").await
}

fn answer(run: RecordView, lines: Vec<RecordView>) -> Value {
    json!({ "run": run, "lines": lines })
}

pub async fn runs(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    list_runs(&st, &org, &actor).await.map(Json)
}

pub async fn list_runs(st: &AppState, org: &str, actor: &Actor) -> ApiResult<Value> {
    let records = &st.records;
    let mut runs = records.all(org, "payroll-runs", &Map::new()).await?;
    runs.sort_by(|a, b| s(&b.values, "month").cmp(s(&a.values, "month")));
    let settings = Settings::from(&store::settings(records, org, actor).await?);
    let due = due_months(&store::today(records, org).await, &settings, &runs);
    Ok(json!({ "runs": runs, "dueMonths": due }))
}

/// The months whose drafting day has come, that may be prepared and have no run yet.
pub fn due_months(today: &str, settings: &Settings, runs: &[RecordView]) -> Vec<String> {
    months_due_for_draft(today, &settings.schedule)
        .into_iter()
        .filter(|m| closed_until(m, today, settings).is_none())
        .filter(|m| !runs.iter().any(|r| s(&r.values, "month") == m))
        .collect()
}

/// The day a month opens for payroll, while it is still ahead.
fn closed_until(month: &str, today: &str, settings: &Settings) -> Option<String> {
    let day = settings.run_from_day?.min(month_length(month));
    let opens = format!("{month}-{day:02}");
    (today < opens.as_str()).then_some(opens)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct MonthBody {
    pub month: String,
    /// Only these employees (record ids); everyone who can be paid without it.
    pub employees: Option<Vec<String>>,
}

/// Can this month's payroll be prepared today?
async fn check_month(
    records: &Records,
    org: &str,
    month: &str,
    settings: &Settings,
) -> ApiResult<()> {
    let today = store::today(records, org).await;
    let mut c = Check::default();
    if !is_month(month) {
        c.fail("month", "Use a YYYY-MM month");
    } else if let Some(opens) = closed_until(month, &today, settings) {
        let name = month_name(month);
        c.fail("month", format!("The payroll of {name} opens on {opens}"));
    } else if month > shift_month(&today[..7], 1).as_str() {
        c.fail("month", "Prepare payroll at most one month ahead");
    }
    c.done()
}

/// Everyone who works in a month and whether a run can pay them: ready (with the pay it comes to), already in a run,
/// without a salary, or of an employment type that payroll does not pay.
pub async fn plan_month(
    records: &Records,
    org: &str,
    actor: &Actor,
    month: &str,
) -> ApiResult<Value> {
    let settings = Settings::from(&store::settings(records, org, actor).await?);
    check_month(records, org, month, &settings).await?;
    let inputs = load_inputs(records, org, month, "", actor).await?;
    let mut totals = [0_i64; 2];
    let mut rows: Vec<Value> = Vec::new();
    for p in &inputs.employed {
        let v = &p.values;
        let line = inputs
            .people
            .iter()
            .find(|r| r.id == p.id)
            .and_then(|p| line_for(p, "", &inputs, &Kept::default()));
        let status = if inputs.taken.contains_key(&p.id) {
            "already-run"
        } else if inputs.not_paid.contains(&p.id) {
            "not-in-payroll"
        } else if line.is_some() {
            "ready"
        } else {
            "no-salary"
        };
        let amount = |key: &str| line.as_ref().and_then(|l| n(l, key));
        for (total, key) in totals.iter_mut().zip(["gross", "net"]) {
            *total += to_paise(amount(key).unwrap_or(0.0));
        }
        rows.push(json!({
            "id": p.id, "name": s(v, "name"), "employeeCode": opt(v, "employeeCode"), "department": opt(v, "department"),
            "employmentType": opt(v, "employmentType"), "status": status, "run": inputs.taken.get(&p.id),
            "gross": amount("gross"), "net": amount("net"), "issues": line.as_ref().map(issues_of).unwrap_or_default(),
        }));
    }
    rows.sort_by_key(|r| r["name"].as_str().unwrap_or_default().to_lowercase());
    Ok(json!({
        "month": month, "people": rows, "currency": inputs.currency,
        "gross": to_rupees(totals[0]), "net": to_rupees(totals[1]),
    }))
}

pub async fn plan(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let month = q.get("month").map_or("", String::as_str);
    plan_month(&st.records, &org, &actor, month).await.map(Json)
}

/// The chosen people, every one of them ready to be paid.
fn check_chosen(plan: &Value, chosen: &[String]) -> ApiResult<()> {
    let empty = Vec::new();
    let rows = plan["people"].as_array().unwrap_or(&empty);
    let ready = |id: &String| {
        rows.iter()
            .any(|r| r["id"] == **id && r["status"] == "ready")
    };
    let mut c = Check::default();
    if chosen.is_empty() {
        c.fail("employees", "Choose at least one person");
    } else if let Some(other) = chosen.iter().find(|id| !ready(id)) {
        let row = rows.iter().find(|r| r["id"] == **other);
        let name = row
            .and_then(|r| r["name"].as_str())
            .unwrap_or("Someone you chose");
        c.fail(
            "employees",
            format!("{name} cannot be paid in this run. Reload the plan"),
        );
    }
    c.done()
}

pub async fn create_run(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<MonthBody>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let made = prepare_month(&st.records, &org, &actor, &body, None).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// Drafts a month's run and works its lines out; `note` goes into the run's history.
pub async fn prepare_month(
    records: &Records,
    org: &str,
    actor: &Actor,
    body: &MonthBody,
    note: Option<&str>,
) -> ApiResult<Value> {
    let month = body.month.trim().to_owned();
    let settings = Settings::from(&store::settings(records, org, actor).await?);
    let plan = plan_month(records, org, actor, &month).await?;
    let has = |status: &str| {
        let rows = plan["people"].as_array();
        rows.is_some_and(|all| all.iter().any(|r| r["status"] == status))
    };
    if has("already-run") && !has("ready") {
        return Err(conflict(format!(
            "There is already a payroll run for {month}, and nobody else to pay"
        )));
    }
    let mut v = Map::new();
    if let Some(chosen) = &body.employees {
        check_chosen(&plan, chosen)?;
        v.insert("people".into(), json!(json!(chosen).to_string()));
    }
    v.insert("month".into(), json!(month));
    v.insert("status".into(), json!("draft"));
    v.insert(
        "payOn".into(),
        json!(pay_date_for(
            &month,
            settings.schedule.timing,
            settings.schedule.pay_day
        )),
    );
    v.insert(
        "history".into(),
        push_json(None, event(&actor.email, "drafted", note)),
    );
    let run = records.create(org, "payroll-runs", &v, None, actor).await?;
    let filled = async {
        compute(records, org, &run, actor).await?;
        save_totals(records, org, &run, Map::new(), actor).await
    }
    .await;
    let (run, lines) = match filled {
        Ok(done) => done,
        Err(e) => {
            // A half-made run would block the month.
            remove_run(records, org, &run.id, actor).await?;
            return Err(e);
        }
    };
    Ok(answer(run, lines))
}

pub async fn run(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    read_run(&st, &org, &actor, &id).await.map(Json)
}

/// A run with its lines and, while it is a draft, whose salary changed since it was worked out (`stale`).
pub async fn read_run(st: &AppState, org: &str, actor: &Actor, id: &str) -> ApiResult<Value> {
    let records = &st.records;
    let run = run_of(records, org, id).await?;
    let lines = lines_of_run(records, org, id).await?;
    let stale = stale_people(records, org, &run, actor).await?;
    let mut out = answer(run, lines);
    out["stale"] = json!(stale);
    Ok(out)
}

pub async fn recompute(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    recompute_run(&st, &org, &actor, &id).await.map(Json)
}

pub async fn recompute_run(st: &AppState, org: &str, actor: &Actor, id: &str) -> ApiResult<Value> {
    let records = &st.records;
    let run = run_of(records, org, id).await?;
    if !can_edit_run(s(&run.values, "status")) {
        return Err(not_draft());
    }
    compute(records, org, &run, actor).await?;
    let mut extra = Map::new();
    extra.insert(
        "history".into(),
        push_json(
            run.values.get("history"),
            event(&actor.email, "recomputed", None),
        ),
    );
    let (run, lines) = save_totals(records, org, &run, extra, actor).await?;
    Ok(answer(run, lines))
}

pub async fn approve(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    approve_run(&st, &org, &actor, &id).await.map(Json)
}

pub async fn approve_run(st: &AppState, org: &str, actor: &Actor, id: &str) -> ApiResult<Value> {
    let records = &st.records;
    let run = run_of(records, org, id).await?;
    if !can_edit_run(s(&run.values, "status")) {
        return Err(conflict("Only a draft run can be approved"));
    }
    let lines = lines_of_run(records, org, id).await?;
    if lines.iter().any(is_blocked) {
        return Err(conflict(
            "Some salaries have issues that stop payment. Fix them or hold those salaries first.",
        ));
    }
    let stale = stale_people(records, org, &run, actor).await?;
    if !stale.is_empty() {
        return Err(conflict(format!(
            "Pay, leave, targets or bank details changed since this run was worked out, for {}. Recompute it, check it, then approve.",
            some_names(&stale)
        )));
    }
    let mut extra = Map::new();
    extra.insert("status".into(), json!("approved"));
    extra.insert("approvedBy".into(), json!(actor.email));
    extra.insert("approvedAt".into(), json!(now()));
    extra.insert("returnNote".into(), Value::Null);
    extra.insert(
        "history".into(),
        push_json(
            run.values.get("history"),
            event(&actor.email, "approved", None),
        ),
    );
    let (run, lines) = save_totals(records, org, &run, extra, actor).await?;
    Ok(answer(run, lines))
}

pub async fn send_back(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Said>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    return_run(&st, &org, &actor, &id, &body).await.map(Json)
}

pub async fn return_run(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    body: &Said,
) -> ApiResult<Value> {
    let records = &st.records;
    let run = run_of(records, org, id).await?;
    if !can_return_run(s(&run.values, "status")) {
        return Err(conflict("Only an approved run can be sent back"));
    }
    let mut c = Check::default();
    c.note(
        "note",
        body.note.as_ref(),
        Some("Say what needs to change"),
        NOTE_MAX,
    );
    c.done()?;
    let note = clean(body.note.as_ref()).unwrap_or_default();
    let mut extra = Map::new();
    extra.insert("status".into(), json!("draft"));
    extra.insert("approvedBy".into(), Value::Null);
    extra.insert("approvedAt".into(), Value::Null);
    extra.insert("returnNote".into(), json!(note));
    extra.insert(
        "history".into(),
        push_json(
            run.values.get("history"),
            event(&actor.email, "returned", Some(&note)),
        ),
    );
    let (run, lines) = save_totals(records, org, &run, extra, actor).await?;
    Ok(answer(run, lines))
}

pub async fn release(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    release_run(&st, &org, &actor, &id).await.map(Json)
}

pub async fn release_run(st: &AppState, org: &str, actor: &Actor, id: &str) -> ApiResult<Value> {
    let records = &st.records;
    let run = run_of(records, org, id).await?;
    if !can_release_run(s(&run.values, "status")) {
        return Err(conflict("Only an approved run can be released"));
    }
    publish_lines(records, org, &run, actor).await?;
    let mut extra = Map::new();
    extra.insert("status".into(), json!("released"));
    extra.insert("releasedAt".into(), json!(now()));
    extra.insert(
        "history".into(),
        push_json(
            run.values.get("history"),
            event(&actor.email, "released", None),
        ),
    );
    let (run, lines) = save_totals(records, org, &run, extra, actor).await?;
    mails::after_release(records, org, actor, &run.id).await;
    Ok(answer(run, lines))
}

/// Publishes the run's payable lines, which become payslips on the Employee portal. Lines already out stay.
async fn publish_lines(
    records: &Records,
    org: &str,
    run: &RecordView,
    actor: &Actor,
) -> ApiResult<()> {
    let pay_on = s(&run.values, "payOn");
    for line in lines_of_run(records, org, &run.id).await? {
        let v = &line.values;
        if !b(v, "published")
            && is_payable(
                b(v, "held"),
                &issues_of(v),
                to_paise(n(v, "net").unwrap_or(0.0)),
            )
        {
            let mut patch = Map::new();
            patch.insert("published".into(), json!(true));
            if !pay_on.is_empty() {
                patch.insert("payOn".into(), json!(pay_on));
            }
            save(records, org, "payroll-lines", &line, patch, actor).await?;
        }
    }
    Ok(())
}

/// Finance released or returned the payroll it got from an approved run. The reaction in portal.json has put the
/// status on the run; this does what HR's own button does besides: publish the payslips, and write the run's history.
pub async fn finance_decided(
    records: &Records,
    ev: &portal_engine::events::Envelope,
    actor: &Actor,
) -> ApiResult<()> {
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|source| source.strip_prefix("hr.payroll-runs:"))
    else {
        return Ok(());
    };
    let org = &ev.org_id;
    let Some(run) = records
        .get(org, "payroll-runs", id)
        .await?
        .filter(|r| r.deleted_at.is_none())
    else {
        return Ok(());
    };
    let status = s(&run.values, "status");
    let last = serde_json::from_str::<Vec<Value>>(s(&run.values, "history"))
        .ok()
        .and_then(|h| {
            h.last()
                .and_then(|e| e["action"].as_str().map(str::to_owned))
        })
        .unwrap_or_default();
    let (action, note) = match ev.data["values"]["status"].as_str() {
        Some("released") if status == "released" => {
            publish_lines(records, org, &run, actor).await?;
            ("released", Some("Released by Finance"))
        }
        // Only an approval is answered; HR may have taken the run back itself.
        Some("returned") if status == "draft" && last == "approved" => {
            ("returned", opt(&run.values, "returnNote"))
        }
        _ => return Ok(()),
    };
    if last == action {
        return Ok(());
    }
    let by = if ev.actor.is_empty() {
        &actor.email
    } else {
        &ev.actor
    };
    let mut patch = Map::new();
    patch.insert(
        "history".into(),
        push_json(run.values.get("history"), event(by, action, note)),
    );
    save(records, org, "payroll-runs", &run, patch, actor).await?;
    if action == "released" {
        mails::after_release(records, org, actor, &run.id).await;
    }
    Ok(())
}

/// Drafts the months whose drafting day has come, in an organization that asked for it (`autoDraft`). A month HR
/// deleted the draft of is left alone: HR prepares it again when it wants to.
pub async fn draft_due(records: &Records, org: &str, actor: &Actor) -> ApiResult<usize> {
    let none = Map::new();
    let Some(rec) = records
        .all(org, "settings", &none)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(0);
    };
    if !b(&rec.values, "autoDraft") || records.all(org, "compensation", &none).await?.is_empty() {
        return Ok(0);
    }
    let mut made = 0;
    for month in due_months(
        &store::today(records, org).await,
        &Settings::from(&rec),
        &[],
    ) {
        let ever = records
            .coll("payroll-runs")
            .count_documents(doc! { "orgId": org, "values.month": &month })
            .await?;
        if ever > 0 {
            continue;
        }
        let body = MonthBody {
            month,
            employees: None,
        };
        prepare_month(records, org, actor, &body, Some("On schedule")).await?;
        made += 1;
    }
    Ok(made)
}

pub async fn delete_run(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let actor = desk_user(&st, &headers, &org).await?;
    drop_run(&st, &org, &actor, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn drop_run(st: &AppState, org: &str, actor: &Actor, id: &str) -> ApiResult<()> {
    let records = &st.records;
    let run = run_of(records, org, id).await?;
    if !can_edit_run(s(&run.values, "status")) {
        return Err(conflict("Only a draft run can be deleted"));
    }
    remove_run(records, org, id, actor).await
}

async fn remove_run(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<()> {
    for l in lines_of_run(records, org, id).await? {
        store::remove(records, org, "payroll-lines", &l.id, actor).await?;
    }
    store::remove(records, org, "payroll-runs", id, actor).await
}

/// The line and its run, when the run is still a draft and the line is not the actor's own salary.
async fn draft_line(
    st: &AppState,
    org: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<(RecordView, RecordView)> {
    let records = &st.records;
    let line = store::live(records, org, "payroll-lines", id, "No such salary line.").await?;
    let run = run_of(records, org, s(&line.values, "run")).await?;
    if !can_edit_run(s(&run.values, "status")) {
        return Err(not_draft());
    }
    not_own(
        st,
        org,
        actor,
        s(&line.values, "employeeEmail"),
        "change your own salary line",
    )
    .await?;
    Ok((line, run))
}

/// Saves the line, then the run's totals with a history entry.
async fn line_changed(
    records: &Records,
    org: &str,
    (line, run): (&RecordView, &RecordView),
    patch: Map<String, Value>,
    action: &str,
    note: Option<&str>,
    actor: &Actor,
) -> ApiResult<Value> {
    let line = save(records, org, "payroll-lines", line, patch, actor).await?;
    let mut extra = Map::new();
    let what = format!(
        "{} · {}",
        s(&line.values, "employeeName"),
        note.unwrap_or_default()
    );
    extra.insert(
        "history".into(),
        push_json(
            run.values.get("history"),
            event(&actor.email, action, Some(what.trim_end_matches(" · "))),
        ),
    );
    let (run, _) = save_totals(records, org, run, extra, actor).await?;
    Ok(json!({ "run": run, "line": line }))
}

pub async fn add_adjustment(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<LineAdjustmentInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    check_line_adjustment(&a).done()?;
    let (line, run) = draft_line(&st, &org, &id, &actor).await?;
    let mut kept = Kept::of(&line);
    let mut item = json!({ "label": a.label.trim(), "kind": a.kind, "amount": a.amount, "by": actor.email, "at": now() });
    if let Some(note) = clean(a.note.as_ref()) {
        item["note"] = json!(note);
    }
    if a.tax_free {
        item["taxFree"] = json!(true);
    }
    kept.adjustments.push(item);
    let patch = rework(records, &org, &run, &line, &kept, &actor).await?;
    line_changed(
        records,
        &org,
        (&line, &run),
        patch,
        "adjusted",
        Some(a.label.trim()),
        &actor,
    )
    .await
    .map(Json)
}

pub async fn remove_adjustment(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id, index)): Path<(String, String, usize)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let (line, run) = draft_line(&st, &org, &id, &actor).await?;
    let mut kept = Kept::of(&line);
    if index >= kept.adjustments.len() {
        return Err(ApiError::not_found("No such adjustment."));
    }
    let gone = kept.adjustments.remove(index);
    let patch = rework(records, &org, &run, &line, &kept, &actor).await?;
    let label = format!("removed {}", gone["label"].as_str().unwrap_or_default());
    line_changed(
        records,
        &org,
        (&line, &run),
        patch,
        "adjusted",
        Some(&label),
        &actor,
    )
    .await
    .map(Json)
}

/// Hours or days worked, entered by HR for someone paid by the hour or the day; none: as attendance says.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct UnitsInput {
    pub units: Option<f64>,
}

pub async fn units(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<UnitsInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    set_units(&st, &org, &actor, &id, &body).await.map(Json)
}

pub async fn set_units(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    body: &UnitsInput,
) -> ApiResult<Value> {
    let records = &st.records;
    let mut c = Check::default();
    if body.units.is_some_and(|u| !(0.0..=744.0).contains(&u)) {
        c.fail("units", "Use 0 to 744");
    }
    c.done()?;
    let (line, run) = draft_line(st, org, id, actor).await?;
    let basis: Value = serde_json::from_str(s(&line.values, "workings")).unwrap_or_default();
    if !Basis::of(basis["basis"].as_str().unwrap_or_default()).by_unit() {
        return Err(conflict("This person is not paid by the hour or the day"));
    }
    let kept = Kept {
        units: body.units,
        ..Kept::of(&line)
    };
    let patch = rework(records, org, &run, &line, &kept, actor).await?;
    let note = body.units.map_or_else(
        || "worked time from attendance".to_owned(),
        |u| format!("worked time set to {}", short(u)),
    );
    line_changed(
        records,
        org,
        (&line, &run),
        patch,
        "adjusted",
        Some(&note),
        actor,
    )
    .await
}

pub async fn hold(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Said>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    hold_line(&st, &org, &actor, &id, &body).await.map(Json)
}

pub async fn hold_line(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    body: &Said,
) -> ApiResult<Value> {
    let records = &st.records;
    let mut c = Check::default();
    c.note(
        "reason",
        body.reason.as_ref(),
        Some("Say why this salary is held"),
        NOTE_MAX,
    );
    c.done()?;
    let (line, run) = draft_line(st, org, id, actor).await?;
    let reason = clean(body.reason.as_ref()).unwrap_or_default();
    let mut patch = Map::new();
    patch.insert("held".into(), json!(true));
    patch.insert("holdReason".into(), json!(reason));
    line_changed(
        records,
        org,
        (&line, &run),
        patch,
        "held",
        Some(&reason),
        actor,
    )
    .await
}

/// The payslip of a salary line as a PDF; marked as a draft until it is released.
pub async fn payslip_pdf(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let line = store::live(records, &org, "payroll-lines", &id, "No such salary line.").await?;
    let (name, bytes) = payslip_of(records, &org, &line).await?;
    Ok(files::made(&name, "application/pdf", bytes))
}

/// The payslip of a salary line as a PDF, with its file name.
pub async fn payslip_of(
    records: &Records,
    org: &str,
    line: &RecordView,
) -> ApiResult<(String, Vec<u8>)> {
    let person = records
        .get(org, "employees", s(&line.values, "employee"))
        .await?;
    let settings = records.all(org, "settings", &Map::new()).await?;
    let set = |key| settings.first().map_or("", |r| s(&r.values, key));
    let paper = Payslip {
        organization: &org_name(&records.db, org).await?,
        logo: payslip::logo(&records.db, org).await?,
        address: set("payslipAddress"),
        contact: set("payslipContact"),
        currency: &records.currency(org),
        salary: &line.values,
        person: person.as_ref().map(|p| &p.values),
        banner: if b(&line.values, "published") {
            ""
        } else {
            "Draft, not released"
        },
    };
    paper.pdf()
}

pub async fn unhold(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    unhold_line(&st, &org, &actor, &id).await.map(Json)
}

pub async fn unhold_line(st: &AppState, org: &str, actor: &Actor, id: &str) -> ApiResult<Value> {
    let records = &st.records;
    let (line, run) = draft_line(st, org, id, actor).await?;
    let mut patch = Map::new();
    patch.insert("held".into(), json!(false));
    patch.insert("holdReason".into(), Value::Null);
    line_changed(
        records,
        org,
        (&line, &run),
        patch,
        "released-hold",
        None,
        actor,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(values: Value) -> RecordView {
        let mut r = RecordView::from_doc(&mongodb::bson::doc! { "_id": "l1", "version": 1_i64 });
        r.values = values.as_object().cloned().unwrap_or_default();
        r
    }

    #[test]
    fn a_held_line_does_not_block_the_run() {
        assert!(is_blocked(&line(
            json!({ "issues": ["no-bank"], "held": false })
        )));
        assert!(!is_blocked(&line(
            json!({ "issues": ["no-bank"], "held": true })
        )));
        assert!(!is_blocked(&line(json!({ "issues": ["pending-leave"] }))));
    }
}
