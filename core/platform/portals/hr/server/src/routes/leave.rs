//! Leave decisions, balances and adjustments, and decisions on bank-account changes.

use super::{desk_user, not_own};
use crate::rules::input::{
    BankInput, Check, Decision, LeaveAdjustInput, Said, bank_values, check_decision,
    check_leave_adjustment, clean,
};
use crate::rules::leave::leave_year_of;
use crate::rules::now;
use crate::rules::payroll::NOTE_MAX;
use crate::store::{
    self, Change, LeaveData, Settings, conflict, employee_by_email, history, leave_data,
    refresh_balances, s, save,
};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::Sealer;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Default)]
pub struct YearQuery {
    pub year: Option<i64>,
}

/// Everyone's balances for a leave year (the current one by default).
pub async fn balances(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<YearQuery>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    balances_of_year(&st, &org, &actor, &q).await.map(Json)
}

pub async fn balances_of_year(
    st: &AppState,
    org: &str,
    actor: &Actor,
    q: &YearQuery,
) -> ApiResult<Value> {
    let records = &st.records;
    let settings = Settings::from(&store::settings(records, org, actor).await?);
    let data = leave_data(records, org).await?;
    let day = store::today(records, org).await;
    let mut people = records.all(org, "employees", &Map::new()).await?;
    people.retain(|p| s(&p.values, "status") != "exited");
    people.sort_by_key(|p| s(&p.values, "name").to_lowercase());
    let mut head = json!({});
    let rows: Vec<Value> = people
        .iter()
        .map(|p| {
            let b = data.balances(p, &settings, q.year, &day);
            head = json!({ "year": b["year"], "from": b["from"], "to": b["to"] });
            json!({
                "employee": { "id": p.id, "name": s(&p.values, "name"), "email": s(&p.values, "email"), "employeeCode": store::opt(&p.values, "employeeCode") },
                "balances": b["balances"],
            })
        })
        .collect();
    if rows.is_empty() {
        let year = q
            .year
            .unwrap_or_else(|| crate::rules::leave::leave_year_of(&day, settings.start_month));
        let (from, to) = crate::rules::leave::leave_year_range(year, settings.start_month);
        head = json!({ "year": year, "from": from, "to": to });
    }
    head["rows"] = json!(rows);
    Ok(head)
}

pub async fn adjust(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<LeaveAdjustInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let made = adjust_balance(&st, &org, &actor, &a).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

pub async fn adjust_balance(
    st: &AppState,
    org: &str,
    actor: &Actor,
    a: &LeaveAdjustInput,
) -> ApiResult<Value> {
    let records = &st.records;
    let mut c = check_leave_adjustment(a);
    c.choice(
        "leaveType",
        &a.leave_type,
        &records.choices(org, "leave", "leaveType"),
        "Choose a leave type",
    );
    let emp = records
        .get(org, "employees", a.employee_id.trim())
        .await?
        .filter(|r| r.deleted_at.is_none());
    if c.ok("employeeId") && emp.is_none() {
        c.fail("employeeId", "Choose the employee");
    }
    let mut by_code = Map::new();
    by_code.insert("code".into(), json!(a.leave_type));
    if c.ok("leaveType") {
        match records.all(org, "leave-types", &by_code).await?.first() {
            None => c.fail("leaveType", "Choose a leave type"),
            Some(t) if t.values.get("paid").and_then(Value::as_bool) == Some(false) => {
                c.fail("leaveType", "Unpaid leave has no balance to adjust");
            }
            Some(_) => {}
        }
    }
    c.done()?;
    let emp = emp.ok_or_else(|| ApiError::not_found("No such employee."))?;
    not_own(
        st,
        org,
        actor,
        s(&emp.values, "email"),
        "change your own leave balance",
    )
    .await?;
    let mut v = Map::new();
    v.insert(
        "note".into(),
        json!(clean(a.note.as_ref()).unwrap_or_default()),
    );
    v.insert("employee".into(), json!(emp.id));
    v.insert("leaveType".into(), json!(a.leave_type));
    v.insert("leaveYear".into(), json!(a.leave_year));
    v.insert("days".into(), json!(a.days));
    let adjustment = records
        .create(org, "leave-adjustments", &v, None, actor)
        .await?;
    let balances = refresh_balances(records, org, &emp.id, actor).await?;
    Ok(json!({ "adjustment": adjustment, "balances": balances }))
}

pub async fn decide(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(d): Json<Decision>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    decide_leave(&st, &org, &actor, &id, &d).await.map(Json)
}

pub async fn decide_leave(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    d: &Decision,
) -> ApiResult<Value> {
    let records = &st.records;
    let leave = store::live(records, org, "leave", id, "No such leave request.").await?;
    not_own(
        st,
        org,
        actor,
        s(&leave.values, "employee"),
        "decide your own leave request",
    )
    .await?;
    if s(&leave.values, "status") != "pending" {
        return Err(conflict("This request has already been decided"));
    }
    check_decision(d, "Say why the request is declined").done()?;
    let note = clean(d.note.as_ref());
    let saved = settle(records, org, &leave, d.approve, note, &actor.email, actor).await?;
    Ok(json!({ "leave": saved }))
}

/// Saves the answer on a waiting request: an approval only while its months are open and the balance covers it.
/// `by` is who decided.
async fn settle(
    records: &Records,
    org: &str,
    leave: &RecordView,
    approve: bool,
    note: Option<String>,
    by: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    if approve {
        let settings = Settings::from(&store::settings(records, org, actor).await?);
        let data = leave_data(records, org).await?;
        month_open(records, org, leave, &data, &settings).await?;
        enough_left(records, org, leave, &data, &settings).await?;
    }
    let mut patch = Map::new();
    patch.insert(
        "status".into(),
        json!(if approve { "approved" } else { "rejected" }),
    );
    patch.insert("approver".into(), json!(by));
    patch.insert("decidedAt".into(), json!(now()));
    patch.insert(
        "decisionNote".into(),
        note.map_or(Value::Null, Value::String),
    );
    let saved = save(records, org, "leave", leave, patch, actor).await?;
    if let Some(emp) = employee_by_email(records, org, s(&leave.values, "employee")).await? {
        refresh_balances(records, org, &emp.id, actor).await?;
    }
    Ok(saved)
}

/// The manager answered a request on the Employee portal (a reaction kept the answer). Where the organization lets
/// managers decide, it settles the request under the same checks as HR's; what those refuse keeps waiting for HR.
/// Only the manager on the HR record counts: the Employee portal may still know an earlier one.
pub async fn manager_answered(
    records: &Records,
    ev: &portal_engine::events::Envelope,
    actor: &Actor,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let Some(id) = ev.data["id"].as_str() else {
        return Ok(());
    };
    let source = format!("employee.leave-requests:{id}");
    let Some(leave) = records.find_by_source(org, "leave", &source).await? else {
        return Ok(());
    };
    let v = &leave.values;
    let answer = s(v, "managerDecision");
    if s(v, "status") != "pending" || answer.is_empty() {
        return Ok(());
    }
    if !Settings::from(&store::settings(records, org, actor).await?).manager_decides {
        return Ok(());
    }
    let manager = employee_by_email(records, org, s(v, "employee"))
        .await?
        .and_then(|e| store::opt(&e.values, "managerEmail").map(str::to_owned))
        .filter(|m| m.eq_ignore_ascii_case(&ev.actor));
    let Some(manager) = manager else {
        return Ok(());
    };
    let note = store::opt(v, "managerNote").map(str::to_owned);
    let approve = answer == "approved";
    match settle(records, org, &leave, approve, note, &manager, actor).await {
        Err(e) if e.status == StatusCode::CONFLICT => {
            tracing::info!(org, leave = leave.id, why = %e.message, "the manager's answer waits for HR");
            Ok(())
        }
        done => done.map(|_| ()),
    }
}

/// Unpaid leave changes what a month pays, so it stays as it is once that month's payroll is approved or released.
async fn month_open(
    records: &Records,
    org: &str,
    leave: &RecordView,
    data: &LeaveData,
    settings: &Settings,
) -> ApiResult<()> {
    if data.paid(s(&leave.values, "leaveType")) {
        return Ok(());
    }
    let months: BTreeSet<String> = data
        .days_of(leave, settings)
        .into_iter()
        .map(|(day, _)| day[..7].to_owned())
        .collect();
    for run in records.all(org, "payroll-runs", &Map::new()).await? {
        let month = s(&run.values, "month");
        if s(&run.values, "status") != "draft" && months.contains(month) {
            return Err(conflict(format!(
                "The payroll for {month} is already {}, so unpaid leave in it cannot change. Send that run back to draft first, or correct the next month's salary.",
                s(&run.values, "status")
            )));
        }
    }
    Ok(())
}

/// Paid leave is approved only while the balance covers it: it may have been adjusted, or other leave approved, since
/// the request was made. Each leave year the request touches is checked as of its last day asked for.
async fn enough_left(
    records: &Records,
    org: &str,
    leave: &RecordView,
    data: &LeaveData,
    settings: &Settings,
) -> ApiResult<()> {
    let code = s(&leave.values, "leaveType");
    if !data.paid(code) {
        return Ok(());
    }
    let Some(emp) = employee_by_email(records, org, s(&leave.values, "employee")).await? else {
        return Ok(());
    };
    // year → (days asked for, the last of them)
    let mut years: BTreeMap<i64, (f64, String)> = BTreeMap::new();
    for (day, part) in data.days_of(leave, settings) {
        let year = years
            .entry(leave_year_of(&day, settings.start_month))
            .or_default();
        year.0 += part;
        year.1 = day;
    }
    for (year, (asked, last)) in years {
        let figures = data.balances(&emp, settings, Some(year), &last);
        // Without a leave type of this code there is no quota to check against.
        let Some(b) = figures["balances"]
            .as_array()
            .and_then(|all| all.iter().find(|b| b["code"] == code))
        else {
            continue;
        };
        // Closing leaves other waiting requests out: the first one decided gets the days.
        let left = b["closing"].as_f64().unwrap_or(0.0);
        if asked > left {
            return Err(conflict(format!(
                "{} has {left} of the {asked} days of {} this request takes. Adjust the balance first, or decline it.",
                s(&emp.values, "name"),
                b["name"].as_str().unwrap_or(code)
            )));
        }
    }
    Ok(())
}

pub async fn cancel(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Said>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    cancel_leave(&st, &org, &actor, &id, &body).await.map(Json)
}

/// HR takes back a waiting or approved request, saying why; the days return to the balance and the employee sees it.
pub async fn cancel_leave(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    body: &Said,
) -> ApiResult<Value> {
    let records = &st.records;
    let leave = store::live(records, org, "leave", id, "No such leave request.").await?;
    let email = s(&leave.values, "employee");
    not_own(st, org, actor, email, "cancel your own leave here").await?;
    let status = s(&leave.values, "status");
    if !matches!(status, "pending" | "approved") {
        return Err(conflict("Only waiting or approved leave can be cancelled"));
    }
    let mut c = Check::default();
    c.note(
        "note",
        body.note.as_ref(),
        Some("Say why the leave is cancelled"),
        NOTE_MAX,
    );
    c.done()?;
    if status == "approved" {
        let settings = Settings::from(&store::settings(records, org, actor).await?);
        let data = leave_data(records, org).await?;
        month_open(records, org, &leave, &data, &settings).await?;
    }
    let mut patch = Map::new();
    patch.insert("status".into(), json!("cancelled"));
    patch.insert("approver".into(), json!(actor.email));
    patch.insert("decidedAt".into(), json!(now()));
    patch.insert(
        "decisionNote".into(),
        clean(body.note.as_ref()).map_or(Value::Null, Value::String),
    );
    let saved = save(records, org, "leave", &leave, patch, actor).await?;
    if let Some(emp) = employee_by_email(records, org, email).await? {
        refresh_balances(records, org, &emp.id, actor).await?;
    }
    Ok(json!({ "leave": saved }))
}

/// Approving a bank change puts the new account on the employee's record (and history); rejecting needs a reason.
pub async fn bank_decision(
    State(st): State<AppState>,
    axum::Extension(sealer): axum::Extension<Sealer>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(d): Json<Decision>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let req = store::live(records, &org, "bank-requests", &id, "No such bank change.").await?;
    if s(&req.values, "status") != "pending" {
        return Err(conflict("This request has already been decided"));
    }
    not_own(
        &st,
        &org,
        &actor,
        s(&req.values, "employee"),
        "decide your own bank change",
    )
    .await?;
    check_decision(&d, "Say why the request is rejected").done()?;
    let emp = employee_by_email(records, &org, s(&req.values, "employee")).await?;
    if d.approve {
        let Some(emp) = &emp else {
            return Err(conflict(
                "There is no employee record with this work email, so the account cannot be saved",
            ));
        };
        let v = &req.values;
        let number = crate::bank::request_number(records, &sealer, &org, &req.id, v).await?;
        crate::bank::put(records, &sealer, &org, "employees", &emp.id, &number).await?;
        let bank = BankInput {
            account_name: Some(s(v, "accountName").to_owned()),
            account_number: Some(number),
            ifsc: Some(s(v, "ifsc").to_owned()),
            bank_name: store::opt(v, "bankName").map(str::to_owned),
            pan: store::opt(&emp.values, "pan").map(str::to_owned),
            uan: store::opt(&emp.values, "uan").map(str::to_owned),
            reason: None,
        };
        let patch = bank_values(&bank);
        let labels = [
            ("bankAccountName", "Account holder"),
            ("bankAccountMasked", "Account"),
            ("ifsc", "Bank code"),
            ("bankName", "Bank"),
        ];
        let details: Vec<Change> = store::changes(&emp.values, &patch, &labels);
        save(records, &org, "employees", emp, patch, &actor).await?;
        history(
            records,
            &org,
            &emp.id,
            "bank-updated",
            "Bank account changed at the employee's request",
            Some(&store::today(records, &org).await),
            store::opt(v, "reason"),
            &details,
            &actor,
        )
        .await?;
    }
    let mut patch = Map::new();
    patch.insert(
        "status".into(),
        json!(if d.approve { "approved" } else { "rejected" }),
    );
    patch.insert(
        "decisionNote".into(),
        clean(d.note.as_ref()).map_or(Value::Null, Value::String),
    );
    patch.insert("decidedBy".into(), json!(actor.email));
    let saved = save(records, &org, "bank-requests", &req, patch, &actor).await?;
    Ok(Json(json!({ "request": saved })))
}
