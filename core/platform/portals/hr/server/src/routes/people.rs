//! People: hire, the profile, job changes, personal and bank details, exits, rehires and pay revisions. Every
//! change is saved on the employee record and written to its history.

use super::care::stage_entry;
use super::{desk_user, not_own};
use crate::access::{self, AskInput, ask_beside};
use crate::rules::employee::{
    Totals, can_cancel_exit, can_rehire, can_schedule_exit, compensation_totals, effective_on,
    exit_status_for, format_employee_code, is_editable, lines_of, status_on_joining,
};
use crate::rules::input::{
    AccountInput, BANK_CODE_INVALID, BankInput, Check, CompInput, ExitInput, HireInput,
    JOB_REASONS, JobInput, LONG_NOTE_MAX, PersonalInput, RehireInput, Said, bank_values,
    check_bank, check_compensation, check_exit, check_hire, check_job, check_personal, clean,
    personal_values, text_value,
};
use crate::rules::to_rupees;
use crate::store::{
    self, Change, Entry, Settings, b, changes, conflict, employee, history, leave_data, opt,
    refresh_balances, s, save, today,
};
use crate::{checklists, details, exits, pay_rules, setup, verify};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use portal_engine::calendar::{days_in_month, parse_month, shift_month};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::Sealer;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const JOB_LABELS: [(&str, &str); 9] = [
    ("jobTitle", "Job title"),
    ("department", "Department"),
    ("manager", "Manager"),
    ("managerEmail", "Manager's email"),
    ("location", "Location"),
    ("employmentType", "Employment"),
    ("probationEndDate", "Probation ends"),
    ("noticePeriodDays", "Notice period (days)"),
    ("joinDate", "Joined"),
];
const PERSONAL_LABELS: [(&str, &str); 8] = [
    ("name", "Name"),
    ("phone", "Phone"),
    ("personalEmail", "Personal email"),
    ("dateOfBirth", "Date of birth"),
    ("gender", "Gender"),
    ("address", "Address"),
    ("permanentAddress", "Permanent address"),
    ("emergencyContact", "Emergency contact"),
];
const BANK_LABELS: [(&str, &str); 6] = [
    ("bankAccountName", "Account holder"),
    ("bankAccountMasked", "Account"),
    ("ifsc", "Bank code"),
    ("bankName", "Bank"),
    ("pan", "Tax ID"),
    ("uan", "Social security number"),
];
const EXIT_LABELS: [(&str, &str); 6] = [
    ("status", "Status"),
    ("exitType", "Exit type"),
    ("resignationDate", "Resigned on"),
    ("exitDate", "Last working day"),
    ("exitReason", "Exit reason"),
    ("eligibleForRehire", "Eligible for rehire"),
];

const REASON_NEEDED: &str = "Say why this changes";

/// `day` moved on by whole months, the day clamped to the month's end (a probation from 31 Aug ends 28 Feb).
fn add_months(day: &str, months: i64) -> String {
    let (Some((y, m)), Some(d)) = (
        parse_month(&day[..7.min(day.len())]),
        day.get(8..10).and_then(|d| d.parse::<u32>().ok()),
    ) else {
        return day.to_owned();
    };
    let target = shift_month(&portal_engine::calendar::month_key(y, m), months);
    let (ty, tm) = parse_month(&target).unwrap_or((y, m));
    format!("{target}-{:02}", d.min(days_in_month(ty, tm)))
}

fn frozen() -> ApiError {
    conflict("An exited employee's record stays as it was until a rehire")
}

fn json_record(r: &RecordView) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}

/// How far up the reporting line a loop is looked for.
const CHAIN_MAX: usize = 50;

/// Does the reporting line that starts at `from` pass through `id`?
async fn reports_up_to(
    records: &Records,
    org: &str,
    from: &RecordView,
    id: &str,
) -> ApiResult<bool> {
    let mut above = opt(&from.values, "manager").map(str::to_owned);
    for _ in 0..CHAIN_MAX {
        let Some(next) = above else { return Ok(false) };
        if next == id {
            return Ok(true);
        }
        above = records
            .get(org, "employees", &next)
            .await?
            .and_then(|m| opt(&m.values, "manager").map(str::to_owned));
    }
    Ok(false)
}

/// The manager a job names: someone still working, not the person themselves and not anyone under them.
async fn manager_of(
    records: &Records,
    org: &str,
    manager_id: Option<&String>,
    own_id: Option<&str>,
    c: &mut Check,
) -> ApiResult<Option<RecordView>> {
    let Some(id) = clean(manager_id) else {
        return Ok(None);
    };
    if own_id == Some(id.as_str()) {
        c.fail("managerId", "Someone cannot report to themselves");
        return Ok(None);
    }
    let found = records
        .get(org, "employees", &id)
        .await?
        .filter(|r| r.deleted_at.is_none());
    let Some(manager) = found else {
        c.fail("managerId", "Choose a manager from the list");
        return Ok(None);
    };
    if !is_editable(s(&manager.values, "status")) {
        c.fail(
            "managerId",
            "This manager has left. Choose someone who still works here",
        );
    } else if let Some(own) = own_id
        && reports_up_to(records, org, &manager, own).await?
    {
        c.fail(
            "managerId",
            format!(
                "{} already reports up to this person, so this would go round in a circle",
                s(&manager.values, "name")
            ),
        );
    }
    Ok(Some(manager))
}

fn job_values(j: &JobInput, manager: Option<&RecordView>) -> Map<String, Value> {
    let mut v = Map::new();
    v.insert("jobTitle".into(), json!(j.job_title.trim()));
    v.insert("department".into(), text_value(j.department.as_ref()));
    v.insert("location".into(), text_value(j.location.as_ref()));
    v.insert("employmentType".into(), json!(j.employment_type));
    v.insert(
        "manager".into(),
        manager.map_or(Value::Null, |m| json!(m.id)),
    );
    v.insert(
        "managerEmail".into(),
        manager.map_or(Value::Null, |m| json!(s(&m.values, "email"))),
    );
    v.insert(
        "probationEndDate".into(),
        text_value(j.probation_end_date.as_ref()),
    );
    if let Some(nd) = j.notice_period_days {
        v.insert("noticePeriodDays".into(), json!(nd));
    }
    v
}

/// A pay revision from a checked input: the lines as JSON and the totals worked out here.
async fn create_compensation(
    records: &Records,
    org: &str,
    emp: &RecordView,
    p: &CompInput,
    actor: &Actor,
) -> ApiResult<(RecordView, Totals)> {
    let rules = pay_rules::of(records, org).await?;
    let given = clean(p.pay_type.as_ref());
    let pay_type = rules
        .pay_type(given.as_deref())
        .cloned()
        .unwrap_or_default();
    let by_rate = pay_type.basis.by_unit();
    let lines = if by_rate { &[][..] } else { &p.lines[..] };
    let paid: Vec<_> = lines
        .iter()
        .map(crate::rules::employee::PayLine::from)
        .collect();
    let t = compensation_totals(&paid);
    let stored: Vec<Value> = lines
        .iter()
        .map(|l| json!({ "label": l.label.trim(), "kind": l.kind, "amount": l.amount, "targetLinked": l.target_linked }))
        .collect();
    let from = p.effective_from.trim();
    let mut v = Map::new();
    v.insert("title".into(), json!(format!("Pay from {from}")));
    v.insert("employee".into(), json!(emp.id));
    v.insert("employeeEmail".into(), json!(s(&emp.values, "email")));
    v.insert("effectiveFrom".into(), json!(from));
    v.insert("reason".into(), json!(p.reason));
    v.insert("currency".into(), json!(p.currency.trim().to_uppercase()));
    v.insert("payType".into(), json!(pay_type.name));
    v.insert("payTypeId".into(), json!(pay_type.id));
    v.insert("basis".into(), json!(pay_type.basis));
    v.insert(
        "rate".into(),
        p.rate.filter(|_| by_rate).map_or(Value::Null, |r| json!(r)),
    );
    v.insert("fixedMonthly".into(), json!(to_rupees(t.fixed)));
    v.insert("variableMonthly".into(), json!(to_rupees(t.variable)));
    v.insert("deductionsMonthly".into(), json!(to_rupees(t.deductions)));
    v.insert("employerMonthly".into(), json!(to_rupees(t.employer)));
    v.insert("grossMonthly".into(), json!(to_rupees(t.gross)));
    v.insert("netMonthly".into(), json!(to_rupees(t.net)));
    v.insert("annualCtc".into(), json!(to_rupees(t.annual_ctc)));
    v.insert("lines".into(), json!(Value::Array(stored).to_string()));
    v.insert("note".into(), text_value(p.note.as_ref()));
    let rec = records.create(org, "compensation", &v, None, actor).await?;
    let details: Vec<Change> = vec![if by_rate {
        ("rate", "Rate", Value::Null, json!(p.rate))
    } else {
        let gross = json!(to_rupees(t.gross));
        ("grossMonthly", "Gross a month", Value::Null, gross)
    }];
    history(
        records,
        org,
        &emp.id,
        "compensation-added",
        &format!("Pay revision from {from}"),
        Some(from),
        Some(&p.reason),
        &details,
        actor,
    )
    .await?;
    Ok((rec, t))
}

/// The next employee code nobody has, and the number after it. Codes given by hand are stepped over.
pub async fn next_code(
    records: &Records,
    org: &str,
    settings: &Settings,
) -> ApiResult<(String, i64)> {
    let taken: HashSet<String> = records
        .all(org, "employees", &Map::new())
        .await?
        .iter()
        .filter_map(|e| opt(&e.values, "employeeCode").map(str::to_uppercase))
        .collect();
    let mut n = settings.next_code;
    loop {
        let code = format_employee_code(&settings.code_prefix, n, settings.code_digits);
        if !taken.contains(&code) {
            return Ok((code, n + 1));
        }
        n += 1;
    }
}

/// Checks a pay revision against the organization's pay types; `at` is put before its field names.
async fn check_pay(
    records: &Records,
    org: &str,
    c: &mut Check,
    at: &str,
    p: &CompInput,
) -> ApiResult<()> {
    let rules = pay_rules::of(records, org).await?;
    let given = clean(p.pay_type.as_ref());
    let mut inner = Check::default();
    if let Some(t) = rules.pay_type(given.as_deref()) {
        check_compensation(&mut inner, p, t.basis.by_unit());
    } else {
        inner.fail("payType", "Choose a pay type from the list");
    }
    for (k, v) in inner.0 {
        c.fail(&format!("{at}{k}"), v);
    }
    Ok(())
}

fn check_pay_start(c: &mut Check, key: &str, p: &CompInput, joining: &str) {
    if c.ok(key) && !joining.is_empty() && p.effective_from.trim() < joining {
        c.fail(key, "Pay cannot start before the joining date");
    }
}

/// A gender, when given, is one of the organization's own list.
fn check_gender(records: &Records, org: &str, gender: Option<&String>, c: &mut Check) {
    if let Some(g) = clean(gender) {
        let offered = records.choices(org, "employees", "gender");
        c.choice("gender", &g, &offered, "Choose a gender from the list");
    }
}

pub async fn hire(
    State(st): State<AppState>,
    axum::Extension(sealer): axum::Extension<Sealer>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(h): Json<HireInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let made = hire_person(&st, &sealer, &org, &actor, &h).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

pub async fn hire_person(
    st: &AppState,
    sealer: &Sealer,
    org: &str,
    actor: &Actor,
    h: &HireInput,
) -> ApiResult<Value> {
    let records = &st.records;
    let mut c = check_hire(h);
    c.choice(
        "employmentType",
        &h.employment_type,
        &records.choices(org, "employees", "employmentType"),
        "Choose an employment type",
    );
    check_gender(records, org, h.gender.as_ref(), &mut c);
    let manager = manager_of(records, org, h.manager_id.as_ref(), None, &mut c).await?;
    if let Some(p) = &h.compensation {
        check_pay(records, org, &mut c, "compensation.", p).await?;
        check_pay_start(&mut c, "compensation.effectiveFrom", p, h.join_date.trim());
    }
    c.done()?;
    let candidate = candidate_of(records, org, h.candidate_id.as_ref()).await?;
    let settings_rec = store::settings(records, org, actor).await?;
    let settings = Settings::from(&settings_rec);
    let join = h.join_date.trim().to_owned();
    let (code, following) = match clean(h.employee_code.as_ref()) {
        Some(given) => (given.to_uppercase(), None),
        None => {
            let (code, after) = next_code(records, org, &settings).await?;
            (code, Some(after))
        }
    };

    let mut job = h.job();
    if clean(job.probation_end_date.as_ref()).is_none() && settings.probation_months > 0 {
        job.probation_end_date = Some(add_months(&join, settings.probation_months));
    }
    job.notice_period_days = job.notice_period_days.or(Some(settings.notice_days as f64));
    let mut v = personal_values(&h.personal());
    v.insert("email".into(), json!(h.email.trim().to_lowercase()));
    v.insert("employeeCode".into(), json!(code));
    v.extend(job_values(&job, manager.as_ref()));
    v.insert("joinDate".into(), json!(join));
    v.insert(
        "status".into(),
        json!(status_on_joining(&join, &today(records, org).await)),
    );
    if let Some(bank) = &h.bank {
        v.extend(bank_values(bank));
    }
    let created = records.create(org, "employees", &v, None, actor).await?;
    if let Some(n) = h
        .bank
        .as_ref()
        .and_then(|b| clean(b.account_number.as_ref()))
    {
        crate::bank::put(records, sealer, org, "employees", &created.id, &n).await?;
    }
    if let Some(after) = following {
        let mut patch = Map::new();
        patch.insert("nextCode".into(), json!(after));
        save(records, org, "settings", &settings_rec, patch, actor).await?;
    }
    history(
        records,
        org,
        &created.id,
        "hired",
        &format!("Hired as {}", h.job_title.trim()),
        Some(&join),
        None,
        &[],
        actor,
    )
    .await?;
    if let Some(p) = &h.compensation {
        create_compensation(records, org, &created, p, actor).await?;
    }
    refresh_balances(records, org, &created.id, actor).await?;
    details::tell_about(records, org, actor, &created).await?;
    let employee = employee(records, org, &created.id).await?;
    if let Some(c) = candidate {
        close_candidate(records, org, actor, &c, &created.id).await?;
    }
    checklists::follow(records, org, actor, &employee, checklists::JOINING).await;
    let mut out = json!({ "employee": employee });
    if let Some(a) = &h.account {
        let wish = AskInput::new("invite", a);
        out["access"] = ask_beside(records, org, actor, (&employee, Some(&join)), &wish).await;
    }
    Ok(out)
}

/// The candidate a hire came from: one that nobody hired yet.
async fn candidate_of(
    records: &Records,
    org: &str,
    id: Option<&String>,
) -> ApiResult<Option<RecordView>> {
    let Some(id) = clean(id) else {
        return Ok(None);
    };
    let found = store::live(records, org, "candidates", &id, "No such candidate.").await?;
    if opt(&found.values, "employeeRecord").is_some() {
        return Err(conflict("This candidate is already hired"));
    }
    Ok(Some(found))
}

/// The candidate is hired: the stage, the history and the employee's record.
async fn close_candidate(
    records: &Records,
    org: &str,
    actor: &Actor,
    candidate: &RecordView,
    employee: &str,
) -> ApiResult<()> {
    let v = &candidate.values;
    let mut patch = Map::new();
    if s(v, "stage") != "hired" {
        let entry = stage_entry(&actor.email, s(v, "stage"), "hired", "");
        patch.insert(
            "stageLog".into(),
            store::push_json(v.get("stageLog"), entry),
        );
    }
    patch.insert("stage".into(), json!("hired"));
    patch.insert("employeeRecord".into(), json!(employee));
    save(records, org, "candidates", candidate, patch, actor).await?;
    Ok(())
}

fn by_key<'a>(m: &'a str) -> impl Fn(&RecordView) -> String + 'a {
    move |r| s(&r.values, m).to_owned()
}

pub async fn profile(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    read_profile(&st, &org, &actor, &id).await.map(Json)
}

/// What someone earns a month at their present pay; nothing without one.
pub async fn pay_now(records: &Records, org: &str, id: &str) -> ApiResult<Option<Value>> {
    let mut of_employee = Map::new();
    of_employee.insert("employee".into(), json!(id));
    let mut comp = records.all(org, "compensation", &of_employee).await?;
    comp.sort_by_key(by_key("effectiveFrom"));
    let now = effective_on(&comp, &today(records, org).await, |r| {
        s(&r.values, "effectiveFrom")
    });
    Ok(now.map(|r| compensation_totals(&lines_of(r.values.get("lines"))).json()))
}

pub async fn read_profile(st: &AppState, org: &str, actor: &Actor, id: &str) -> ApiResult<Value> {
    let records = &st.records;
    let emp = employee(records, org, id).await?;
    let mut of_employee = Map::new();
    of_employee.insert("employee".into(), json!(id));
    let mut of_email = Map::new();
    of_email.insert("employee".into(), json!(s(&emp.values, "email")));

    let mut hist = records.all(org, "employee-history", &of_employee).await?;
    hist.reverse();
    let mut comp = records.all(org, "compensation", &of_employee).await?;
    comp.sort_by_key(by_key("effectiveFrom"));
    let current = effective_on(&comp, &today(records, org).await, |r| {
        s(&r.values, "effectiveFrom")
    })
    .map(|r| compensation_totals(&lines_of(r.values.get("lines"))).json());
    comp.reverse();
    let settings = Settings::from(&store::settings(records, org, actor).await?);
    let data = leave_data(records, org).await?;
    let balances = data.balances(&emp, &settings, None, &today(records, org).await);
    let mut adjustments = records.all(org, "leave-adjustments", &of_employee).await?;
    adjustments.reverse();
    let mut leave = records.all(org, "leave", &of_email).await?;
    leave.sort_by_key(by_key("startDate"));
    leave.reverse();
    let mut targets = records.all(org, "targets", &of_email).await?;
    targets.sort_by_key(by_key("month"));
    targets.reverse();
    let mut lines = records.all(org, "payroll-lines", &of_employee).await?;
    lines.sort_by_key(by_key("month"));
    lines.reverse();
    let manager = match opt(&emp.values, "manager") {
        Some(m) => records
            .get(org, "employees", m)
            .await?
            .filter(|r| r.deleted_at.is_none())
            .map(|r| json!({ "id": r.id, "name": s(&r.values, "name") })),
        None => None,
    };
    let reports: Vec<Value> = direct_reports(records, org, id)
        .await?
        .iter()
        .map(|r| json!({ "id": r.id, "name": s(&r.values, "name"), "jobTitle": opt(&r.values, "jobTitle") }))
        .collect();
    let seats = super::org::seats_of(records, org, id).await?;
    let more = details::of(records, org, id).await?;
    let more = more.view(&setup::all(records, org).await?);
    let emails = verify::state(records, org, &emp).await?;
    Ok(json!({
        "seats": seats, "details": more, "emails": emails,
        "employee": emp, "history": hist, "compensation": comp, "current": current, "balances": balances,
        "adjustments": adjustments, "leave": leave, "targets": targets, "lines": lines,
        "manager": manager, "reports": reports,
    }))
}

/// Saves `patch` on the employee and writes a history entry with what changed.
#[allow(clippy::too_many_arguments)]
async fn change(
    records: &Records,
    org: &str,
    emp: &RecordView,
    patch: Map<String, Value>,
    labels: &[(&'static str, &'static str)],
    kind: &str,
    summary: &str,
    effective: Option<&str>,
    reason: Option<&str>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let details = changes(&emp.values, &patch, labels);
    let saved = save(records, org, "employees", emp, patch, actor).await?;
    history(
        records, org, &emp.id, kind, summary, effective, reason, &details, actor,
    )
    .await?;
    Ok(saved)
}

pub async fn job(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(j): Json<JobInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    change_job(&st, &org, &actor, &id, &j).await.map(Json)
}

pub async fn change_job(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    j: &JobInput,
) -> ApiResult<Value> {
    let records = &st.records;
    let emp = employee(records, org, id).await?;
    if !is_editable(s(&emp.values, "status")) {
        return Err(frozen());
    }
    let mut c = Check::default();
    check_job(&mut c, j, s(&emp.values, "joinDate"));
    c.choice(
        "employmentType",
        &j.employment_type,
        &records.choices(org, "employees", "employmentType"),
        "Choose an employment type",
    );
    c.date("effectiveDate", &j.effective_date, "Effective date");
    c.one_of("reason", &j.reason, &JOB_REASONS, "Choose a reason");
    c.opt_max("note", j.note.as_ref(), LONG_NOTE_MAX);
    let manager = manager_of(records, org, j.manager_id.as_ref(), Some(id), &mut c).await?;
    c.done()?;
    let patch = job_values(j, manager.as_ref());
    let details = changes(&emp.values, &patch, &JOB_LABELS);
    if details.is_empty() {
        return Err(conflict("Nothing in the job changed"));
    }
    let saved = save(records, org, "employees", &emp, patch, actor).await?;
    if details.iter().any(|d| d.0 == "location") {
        details::tell_about(records, org, actor, &saved).await?;
    }
    let entry = Entry {
        kind: "job-changed",
        summary: "Job changed",
        effective: Some(j.effective_date.trim()),
        reason: Some(&j.reason),
        note: clean(j.note.as_ref()),
    };
    entry.write(records, org, id, &details, actor).await?;
    Ok(json!({ "employee": saved }))
}

pub async fn personal(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<PersonalInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let emp = employee(records, &org, &id).await?;
    let mut c = Check::default();
    check_personal(&mut c, &p);
    check_gender(records, &org, p.gender.as_ref(), &mut c);
    c.done()?;
    let saved = change(
        records,
        &org,
        &emp,
        personal_values(&p),
        &PERSONAL_LABELS,
        "personal-updated",
        "Personal details changed",
        Some(&today(records, &org).await),
        None,
        &actor,
    )
    .await?;
    Ok(Json(json!({ "employee": saved })))
}

/// What a person may change about themselves on the Employee portal.
const CONTACT: [&str; 4] = ["phone", "personalEmail", "address", "emergencyContact"];

/// A contact detail changed on the Employee portal: onto the record, with a history entry that says who changed what.
pub async fn contact_changed(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let changed = ev.data.get("changed").and_then(Value::as_array);
    if !changed.is_some_and(|c| c.iter().any(|k| k == "contactUpdatedAt")) {
        return Ok(());
    }
    let source = ev.data.get("source").and_then(Value::as_str);
    let Some(id) = source.and_then(|s| s.strip_prefix("hr.employees:")) else {
        return Ok(());
    };
    let found = records.get(&ev.org_id, "employees", id).await?;
    let Some(emp) = found.filter(|r| r.deleted_at.is_none()) else {
        return Ok(());
    };
    let patch: Map<String, Value> = CONTACT
        .iter()
        .map(|k| ((*k).to_owned(), ev.data["values"][*k].clone()))
        .filter(|(k, v)| emp.values.get(k).unwrap_or(&Value::Null) != v)
        .collect();
    if patch.is_empty() {
        return Ok(());
    }
    let actor = Actor {
        email: if ev.actor.is_empty() {
            "employee@events".into()
        } else {
            ev.actor.clone()
        },
        hops: ev.hops + 1,
    };
    change(
        records,
        &ev.org_id,
        &emp,
        patch,
        &PERSONAL_LABELS,
        "contact-updated",
        "Contact details changed by the employee",
        Some(&today(records, &ev.org_id).await),
        None,
        &actor,
    )
    .await?;
    Ok(())
}

pub async fn bank(
    State(st): State<AppState>,
    axum::Extension(sealer): axum::Extension<Sealer>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(bk): Json<BankInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let emp = employee(records, &org, &id).await?;
    not_own(
        &st,
        &org,
        &actor,
        s(&emp.values, "email"),
        "change your own bank account",
    )
    .await?;
    if !is_editable(s(&emp.values, "status")) {
        return Err(frozen());
    }
    let mut c = Check::default();
    check_bank(&mut c, &bk);
    if clean(bk.account_number.as_ref()).is_none() {
        c.fail("accountNumber", "Account number is 6 to 18 digits");
    }
    if bk.ifsc().is_none() {
        c.fail("ifsc", BANK_CODE_INVALID);
    }
    c.note("reason", bk.reason.as_ref(), Some(REASON_NEEDED), 1000);
    c.done()?;
    if let Some(n) = clean(bk.account_number.as_ref()) {
        crate::bank::put(records, &sealer, &org, "employees", &emp.id, &n).await?;
    }
    let saved = change(
        records,
        &org,
        &emp,
        bank_values(&bk),
        &BANK_LABELS,
        "bank-updated",
        "Bank account changed",
        Some(&today(records, &org).await),
        clean(bk.reason.as_ref()).as_deref(),
        &actor,
    )
    .await?;
    Ok(Json(json!({ "employee": saved })))
}

pub async fn exit(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(e): Json<ExitInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    record_exit(&st, &org, &actor, &id, &e).await.map(Json)
}

pub async fn record_exit(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    e: &ExitInput,
) -> ApiResult<Value> {
    let records = &st.records;
    let emp = employee(records, org, id).await?;
    if !can_schedule_exit(s(&emp.values, "status")) {
        return Err(conflict(
            "Only someone still working can be given a last working day",
        ));
    }
    let mut c = check_exit(e);
    c.choice(
        "exitType",
        &e.exit_type,
        &records.choices(org, "employees", "exitType"),
        "Choose an exit type",
    );
    if c.ok("exitDate") && e.exit_date.trim() < s(&emp.values, "joinDate") {
        c.fail(
            "exitDate",
            "The last working day cannot be before the joining date",
        );
    }
    c.done()?;
    let moved = hand_over(records, org, &emp, e.hand_over_to.as_ref(), actor).await?;
    let last = e.exit_date.trim();
    let status = exit_status_for(last, &today(records, org).await);
    let mut patch = Map::new();
    patch.insert("status".into(), json!(status));
    patch.insert("exitType".into(), json!(e.exit_type));
    patch.insert(
        "resignationDate".into(),
        text_value(e.resignation_date.as_ref()),
    );
    patch.insert("exitDate".into(), json!(last));
    patch.insert("exitReason".into(), text_value(e.reason.as_ref()));
    patch.insert("eligibleForRehire".into(), json!(e.eligible_for_rehire));
    let saved = change(
        records,
        org,
        &emp,
        patch,
        &EXIT_LABELS,
        "exit-scheduled",
        &format!("Last working day set to {last}"),
        Some(last),
        clean(e.reason.as_ref()).as_deref(),
        actor,
    )
    .await?;
    if status == "exited" {
        history(
            records,
            org,
            id,
            "exited",
            "Left the organization",
            Some(last),
            None,
            &[],
            actor,
        )
        .await?;
    }
    checklists::follow(records, org, actor, &saved, checklists::LEAVING).await;
    exits::exit_recorded(records, org, actor, &saved).await;
    let mut out = json!({ "employee": saved, "handedOver": moved });
    // Asked for another last day before.
    access::keep_account(records, org, actor, id).await?;
    if e.remove_access {
        let wish = AskInput::new("remove", &AccountInput::default());
        out["access"] = ask_beside(records, org, actor, (&saved, Some(last)), &wish).await;
    }
    Ok(out)
}

/// Moves the leaver's direct reports to `to` before the exit is written, so nobody is left reporting to someone who
/// is gone. Answers how many moved; refuses the exit while there are reports and nobody takes them over.
async fn hand_over(
    records: &Records,
    org: &str,
    leaver: &RecordView,
    to: Option<&String>,
    actor: &Actor,
) -> ApiResult<usize> {
    let reports = direct_reports(records, org, &leaver.id).await?;
    if reports.is_empty() {
        return Ok(0);
    }
    let key = "handOverTo";
    let mut c = Check::default();
    let Some(to) = clean(to) else {
        let people = if reports.len() == 1 {
            "1 person reports".to_owned()
        } else {
            format!("{} people report", reports.len())
        };
        c.fail(
            key,
            format!(
                "{people} to {}. Choose who they report to next",
                s(&leaver.values, "name")
            ),
        );
        return Err(ApiError::invalid(c.0));
    };
    let found = records
        .get(org, "employees", &to)
        .await?
        .filter(|r| r.deleted_at.is_none() && is_editable(s(&r.values, "status")));
    let Some(next) = found.filter(|r| r.id != leaver.id) else {
        c.fail(key, "Choose someone else who still works here");
        return Err(ApiError::invalid(c.0));
    };
    // One of the reports may take over: they then report to the leaver's own manager.
    let above = match opt(&leaver.values, "manager") {
        Some(m) => records.get(org, "employees", m).await?.filter(|r| {
            r.deleted_at.is_none() && is_editable(s(&r.values, "status")) && r.id != next.id
        }),
        None => None,
    };
    for r in reports.iter().filter(|r| r.id != next.id) {
        if reports_up_to(records, org, &next, &r.id).await? {
            c.fail(
                key,
                format!(
                    "{} works under {}, so they cannot take over. Choose someone else",
                    s(&next.values, "name"),
                    s(&r.values, "name")
                ),
            );
            return Err(ApiError::invalid(c.0));
        }
    }
    for r in &reports {
        let manager = if r.id == next.id {
            above.as_ref()
        } else {
            Some(&next)
        };
        let mut patch = Map::new();
        patch.insert(
            "manager".into(),
            manager.map_or(Value::Null, |m| json!(m.id)),
        );
        patch.insert(
            "managerEmail".into(),
            manager.map_or(Value::Null, |m| json!(s(&m.values, "email"))),
        );
        change(
            records,
            org,
            r,
            patch,
            &JOB_LABELS,
            "job-changed",
            &format!("Moved from {}, who is leaving", s(&leaver.values, "name")),
            Some(&today(records, org).await),
            Some("manager-change"),
            actor,
        )
        .await?;
    }
    Ok(reports.len())
}

/// Everyone still working who reports to `id`.
async fn direct_reports(records: &Records, org: &str, id: &str) -> ApiResult<Vec<RecordView>> {
    let mut of_manager = Map::new();
    of_manager.insert("manager".into(), json!(id));
    let mut reports = records.all(org, "employees", &of_manager).await?;
    reports.retain(|r| is_editable(s(&r.values, "status")));
    Ok(reports)
}

pub async fn cancel_exit(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Said>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    undo_exit(&st, &org, &actor, &id, &r).await.map(Json)
}

pub async fn undo_exit(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    r: &Said,
) -> ApiResult<Value> {
    let records = &st.records;
    let emp = employee(records, org, id).await?;
    if !can_cancel_exit(s(&emp.values, "status")) {
        return Err(conflict(
            "Only someone on notice can have their exit cancelled",
        ));
    }
    let mut c = Check::default();
    c.note("reason", r.reason.as_ref(), Some(REASON_NEEDED), 1000);
    c.done()?;
    let mut patch = Map::new();
    patch.insert(
        "status".into(),
        json!(status_on_joining(
            s(&emp.values, "joinDate"),
            &today(records, org).await
        )),
    );
    for k in [
        "exitType",
        "resignationDate",
        "exitDate",
        "exitReason",
        "eligibleForRehire",
    ] {
        patch.insert(k.into(), Value::Null);
    }
    let saved = change(
        records,
        org,
        &emp,
        patch,
        &EXIT_LABELS,
        "exit-cancelled",
        "Exit cancelled",
        Some(&today(records, org).await),
        clean(r.reason.as_ref()).as_deref(),
        actor,
    )
    .await?;
    checklists::exit_cancelled(records, org, actor, id).await;
    exits::cancelled(records, org, actor, id).await;
    access::keep_account(records, org, actor, id).await?;
    Ok(json!({ "employee": saved }))
}

pub async fn rehire(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<RehireInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    rehire_person(&st, &org, &actor, &id, &r).await.map(Json)
}

pub async fn rehire_person(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    r: &RehireInput,
) -> ApiResult<Value> {
    let records = &st.records;
    let emp = employee(records, org, id).await?;
    if !can_rehire(s(&emp.values, "status")) {
        return Err(conflict("Only someone who has left can be rehired"));
    }
    let mut c = Check::default();
    c.date("joinDate", &r.join_date, "Date of joining");
    if c.ok("joinDate")
        && opt(&emp.values, "exitDate").is_some_and(|last| r.join_date.trim() <= last)
    {
        c.fail(
            "joinDate",
            "The new joining date must come after the last working day",
        );
    }
    // What the form leaves out stays as it was in the old job; an empty text clears it.
    let keep = |given: &Option<String>, key: &str| {
        given
            .clone()
            .or_else(|| opt(&emp.values, key).map(str::to_owned))
    };
    let job = JobInput {
        job_title: clean(r.job_title.as_ref())
            .unwrap_or_else(|| s(&emp.values, "jobTitle").to_owned()),
        department: keep(&r.department, "department"),
        location: keep(&r.location, "location"),
        manager_id: r.manager_id.clone(),
        employment_type: clean(r.employment_type.as_ref())
            .unwrap_or_else(|| s(&emp.values, "employmentType").to_owned()),
        probation_end_date: r.probation_end_date.clone(),
        notice_period_days: r.notice_period_days,
        ..JobInput::default()
    };
    check_job(&mut c, &job, r.join_date.trim());
    if clean(r.employment_type.as_ref()).is_some() {
        c.choice(
            "employmentType",
            &job.employment_type,
            &records.choices(org, "employees", "employmentType"),
            "Choose an employment type",
        );
    }
    let manager = if r.manager_id.is_some() {
        manager_of(records, org, r.manager_id.as_ref(), Some(id), &mut c).await?
    } else {
        // The old manager, unless they left too.
        match opt(&emp.values, "manager") {
            Some(m) => records
                .get(org, "employees", m)
                .await?
                .filter(|m| m.deleted_at.is_none() && is_editable(s(&m.values, "status"))),
            None => None,
        }
    };
    c.note("reason", Some(&r.reason), Some(REASON_NEEDED), 1000);
    c.done()?;
    let join = r.join_date.trim();
    let mut patch = Map::new();
    patch.insert("joinDate".into(), json!(join));
    patch.insert(
        "status".into(),
        json!(status_on_joining(join, &today(records, org).await)),
    );
    for k in [
        "exitType",
        "resignationDate",
        "exitDate",
        "exitReason",
        "eligibleForRehire",
    ] {
        patch.insert(k.into(), Value::Null);
    }
    patch.extend(job_values(&job, manager.as_ref()));
    let mut labels = EXIT_LABELS.to_vec();
    labels.extend(JOB_LABELS);
    let saved = change(
        records,
        org,
        &emp,
        patch,
        &labels,
        "rehired",
        &format!("Rehired from {join}"),
        Some(join),
        Some(r.reason.trim()),
        actor,
    )
    .await?;
    refresh_balances(records, org, id, actor).await?;
    exits::came_back(records, org, actor, id).await;
    checklists::follow(records, org, actor, &saved, checklists::JOINING).await;
    let mut out = json!({ "employee": saved });
    access::keep_account(records, org, actor, id).await?;
    if r.restore_access
        && let Some(wish) = access::back_again(records, org, &saved).await?
    {
        out["access"] = ask_beside(records, org, actor, (&saved, Some(join)), &wish).await;
    }
    Ok(out)
}

pub async fn add_compensation(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<CompInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let emp = employee(records, &org, &id).await?;
    not_own(
        &st,
        &org,
        &actor,
        s(&emp.values, "email"),
        "change your own pay",
    )
    .await?;
    if !is_editable(s(&emp.values, "status")) {
        return Err(frozen());
    }
    let mut c = Check::default();
    check_pay(records, &org, &mut c, "", &p).await?;
    check_pay_start(&mut c, "effectiveFrom", &p, s(&emp.values, "joinDate"));
    let mut same_day = Map::new();
    same_day.insert("employee".into(), json!(id));
    same_day.insert("effectiveFrom".into(), json!(p.effective_from.trim()));
    if c.ok("effectiveFrom")
        && !records
            .all(&org, "compensation", &same_day)
            .await?
            .is_empty()
    {
        c.fail(
            "effectiveFrom",
            "There is already a pay revision from this day. Choose another day, or withdraw that one first",
        );
    }
    c.done()?;
    let (rec, _) = create_compensation(records, &org, &emp, &p, &actor).await?;
    let mut of_employee = Map::new();
    of_employee.insert("employee".into(), json!(id));
    let comp = records.all(&org, "compensation", &of_employee).await?;
    let current = effective_on(&comp, &today(records, &org).await, |r| {
        s(&r.values, "effectiveFrom")
    })
    .map(|r| compensation_totals(&lines_of(r.values.get("lines"))).json());
    Ok((
        StatusCode::CREATED,
        Json(json!({ "compensation": json_record(&rec), "current": current })),
    )
        .into_response())
}

/// Withdraws a pay revision that has not been paid in a released run.
pub async fn remove_compensation(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let rec = store::live(records, &org, "compensation", &id, "No such pay revision.").await?;
    let from = s(&rec.values, "effectiveFrom").to_owned();
    let emp_id = s(&rec.values, "employee").to_owned();
    let emp = employee(records, &org, &emp_id).await?;
    not_own(
        &st,
        &org,
        &actor,
        s(&emp.values, "email"),
        "change your own pay",
    )
    .await?;
    let mut of_employee = Map::new();
    of_employee.insert("employee".into(), json!(emp_id));
    let paid = records
        .all(&org, "payroll-lines", &of_employee)
        .await?
        .iter()
        .any(|l| {
            b(&l.values, "published")
                && portal_engine::calendar::last_day_of(s(&l.values, "month")) >= from
        });
    if paid {
        return Err(conflict(
            "This pay revision has been paid in a released run, so it stays. Add a correction instead.",
        ));
    }
    store::remove(records, &org, "compensation", &id, &actor).await?;
    history(
        records,
        &org,
        &emp_id,
        "compensation-removed",
        &format!("Pay revision from {from} withdrawn"),
        Some(&from),
        None,
        &[],
        &actor,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::add_months;

    #[test]
    fn adds_months_clamping_the_day_to_the_months_end() {
        assert_eq!(add_months("2026-08-31", 6), "2027-02-28");
        assert_eq!(add_months("2026-01-15", 6), "2026-07-15");
        assert_eq!(add_months("2026-11-30", 3), "2027-02-28");
    }
}
