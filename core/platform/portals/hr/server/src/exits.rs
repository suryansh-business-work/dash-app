//! Leaving, stage by stage: resigned, approved, notice, clearance, settlement, exited, or withdrawn. A case
//! (`_exit_cases`) follows one person; approving it records the exit on their employee record, and an exit recorded
//! there opens a case. The interview notes and the settlement stay on the desk: no event and no tool carries them.

use crate::checklists;
use crate::routes::care::held;
use crate::routes::{desk_user, people};
use crate::rules::employee::can_cancel_exit;
use crate::rules::input::{Check, ExitInput, LONG_NOTE_MAX, Said, clean};
use crate::rules::{now, to_paise, to_rupees};
use crate::store::{self, conflict, duplicate, opt, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::bson::doc;
use mongodb::error::Error;
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::calendar::day_name;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const STORE: &str = "_exit_cases";
const RESIGNED: &str = "resigned";
const APPROVED: &str = "approved";
const EXITED: &str = "exited";
const WITHDRAWN: &str = "withdrawn";
/// In the order they come; a case may go back among the middle ones.
const STAGES: [&str; 7] = [
    RESIGNED,
    APPROVED,
    "notice",
    "clearance",
    "settlement",
    EXITED,
    WITHDRAWN,
];
const NOTES_MAX: usize = 4000;
const AMOUNT_MAX: f64 = 1_000_000_000.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Step {
    stage: String,
    at: String,
    by: String,
    note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    employee_id: String,
    employee: String,
    employee_name: String,
    stage: String,
    open: bool,
    exit_type: String,
    resigned_on: String,
    last_day: Option<String>,
    reason: String,
    knowledge_transfer_done: bool,
    documents_issued: bool,
    interview_notes: String,
    settlement: Option<f64>,
    log: Vec<Step>,
    created_at: String,
    version: i64,
}

impl Case {
    fn step(&mut self, stage: &str, by: &str, note: Option<String>) {
        stage.clone_into(&mut self.stage);
        self.open = stage != EXITED && stage != WITHDRAWN;
        self.log.push(Step {
            stage: stage.to_owned(),
            at: now(),
            by: by.to_owned(),
            note,
        });
    }
}

fn store_of(records: &Records) -> Collection<Case> {
    records.db.collection(STORE)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), Error> {
    let one_open = IndexOptions::builder()
        .unique(true)
        .partial_filter_expression(doc! { "open": true })
        .build();
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "employeeId": 1 })
        .options(one_open)
        .build();
    store_of(records).create_index(index).await.map(|_| ())
}

async fn open_case(records: &Records, org: &str, employee: &str) -> ApiResult<Option<Case>> {
    let find = doc! { "orgId": org, "employeeId": employee, "open": true };
    Ok(store_of(records).find_one(find).await?)
}

async fn case_of(records: &Records, org: &str, id: &str) -> ApiResult<Case> {
    store_of(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("No such exit."))
}

/// Saves a case (a new one has version 0) and tells the other portals which stage it is in.
async fn put(records: &Records, case: &mut Case, actor: &Actor) -> ApiResult<()> {
    let read = case.version;
    case.version += 1;
    let saved = if read == 0 {
        store_of(records).insert_one(&*case).await.map(|_| true)
    } else {
        let find = doc! { "_id": &case.id, "orgId": &case.org_id, "version": read };
        let put = store_of(records).replace_one(find, &*case).await;
        put.map(|r| r.matched_count == 1)
    };
    match saved {
        Ok(true) => {}
        Ok(false) => return Err(store::changed_under_you()),
        Err(e) if duplicate(&e) => {
            return Err(conflict(format!(
                "{} already has an open exit",
                case.employee_name
            )));
        }
        Err(e) => return Err(e.into()),
    }
    let data = json!({
        "id": case.id, "title": case.employee_name, "source": null, "changed": ["stage"],
        "values": { "employee": case.employee, "stage": case.stage, "resignedOn": case.resigned_on, "lastDay": case.last_day },
    });
    store::tell(records, &case.org_id, "hr.exits.updated", data, actor).await
}

fn new_case(org: &str, emp: &RecordView) -> Case {
    Case {
        id: token(12),
        org_id: org.to_owned(),
        employee_id: emp.id.clone(),
        employee: s(&emp.values, "email").to_owned(),
        employee_name: s(&emp.values, "name").to_owned(),
        stage: String::new(),
        open: true,
        exit_type: String::new(),
        resigned_on: String::new(),
        last_day: None,
        reason: String::new(),
        knowledge_transfer_done: false,
        documents_issued: false,
        interview_notes: String::new(),
        settlement: None,
        log: Vec::new(),
        created_at: now(),
        version: 0,
    }
}

/// An exit was recorded on the employee record: a resignation is approved by it, and without one a case opens.
pub async fn exit_recorded(records: &Records, org: &str, actor: &Actor, emp: &RecordView) {
    let done = async {
        let found = open_case(records, org, &emp.id).await?;
        let mut case = found.unwrap_or_else(|| new_case(org, emp));
        let v = &emp.values;
        let last = opt(v, "exitDate").map(str::to_owned);
        s(v, "exitType").clone_into(&mut case.exit_type);
        s(v, "exitReason").clone_into(&mut case.reason);
        if let Some(day) = opt(v, "resignationDate").or(last.as_deref()) {
            day.clone_into(&mut case.resigned_on);
        }
        case.last_day = last;
        let stage = match case.stage.as_str() {
            RESIGNED => APPROVED,
            "" if s(v, "status") == EXITED => "clearance",
            "" => "notice",
            _ => "",
        };
        if !stage.is_empty() {
            case.step(stage, &actor.email, None);
        }
        put(records, &mut case, actor).await
    };
    kept(done.await, org);
}

/// The exit of an employee was cancelled, or they came back: their case is closed.
pub async fn exit_over(records: &Records, org: &str, actor: &Actor, employee: &str, stage: &str) {
    let done = async {
        let Some(mut case) = open_case(records, org, employee).await? else {
            return Ok(());
        };
        case.step(stage, &actor.email, None);
        put(records, &mut case, actor).await
    };
    kept(done.await, org);
}

/// The employee record is what counts: it stands when its case could not follow.
fn kept(done: ApiResult<()>, org: &str) {
    if let Err(e) = done {
        tracing::warn!(org, why = %e.message, "exit case not saved");
    }
}

pub async fn cancelled(records: &Records, org: &str, actor: &Actor, employee: &str) {
    exit_over(records, org, actor, employee, WITHDRAWN).await;
}

pub async fn came_back(records: &Records, org: &str, actor: &Actor, employee: &str) {
    exit_over(records, org, actor, employee, EXITED).await;
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ResignInput {
    pub employee_id: String,
    pub resigned_on: String,
    pub exit_type: String,
    pub reason: Option<String>,
}

/// Someone wants to leave; nothing changes on their record until it is approved.
pub async fn open_exit(
    records: &Records,
    org: &str,
    actor: &Actor,
    i: &ResignInput,
) -> ApiResult<Value> {
    let mut c = Check::default();
    c.required("employeeId", &i.employee_id, "An employee", 64);
    c.date("resignedOn", &i.resigned_on, "The day they told you");
    let types = records.choices(org, "employees", "exitType");
    c.choice("exitType", &i.exit_type, &types, "Choose an exit type");
    c.opt_max("reason", i.reason.as_ref(), LONG_NOTE_MAX);
    c.done()?;
    let emp = store::employee(records, org, &i.employee_id).await?;
    if !matches!(s(&emp.values, "status"), "onboarding" | "active") {
        return Err(conflict("Only someone still working can start to leave"));
    }
    let mut case = new_case(org, &emp);
    case.exit_type.clone_from(&i.exit_type);
    i.resigned_on.trim().clone_into(&mut case.resigned_on);
    case.reason = clean(i.reason.as_ref()).unwrap_or_default();
    case.step(RESIGNED, &actor.email, None);
    put(records, &mut case, actor).await?;
    detail(records, org, &case).await
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct MoveInput {
    pub stage: String,
    pub note: Option<String>,
    /// The last working day, when a resignation is approved.
    pub exit_date: String,
    pub eligible_for_rehire: bool,
    /// Who takes over their reports.
    pub hand_over_to: Option<String>,
    /// Ask Admin to remove their account on that day.
    pub remove_access: bool,
}

/// Moves a case to another stage.
pub async fn move_case(
    st: &AppState,
    org: &str,
    actor: &Actor,
    id: &str,
    i: &MoveInput,
) -> ApiResult<Value> {
    let records = &st.records;
    let case = case_of(records, org, id).await?;
    if !case.open {
        return Err(conflict("This exit is closed"));
    }
    let mut c = Check::default();
    c.one_of("stage", &i.stage, &STAGES[1..], "Choose a stage");
    c.opt_max("note", i.note.as_ref(), LONG_NOTE_MAX);
    c.done()?;
    if i.stage == case.stage {
        return Err(conflict("The exit is already in this stage"));
    }
    let mut access = Value::Null;
    match i.stage.as_str() {
        WITHDRAWN => withdraw(st, org, actor, &case, i).await?,
        _ if case.last_day.is_none() => access = approve(st, org, actor, &case, i).await?,
        EXITED => may_close(records, org, &case).await?,
        _ => {}
    }
    // Recording or cancelling the exit moved the case already.
    let mut case = case_of(records, org, id).await?;
    let note = clean(i.note.as_ref());
    match case.log.last_mut().filter(|l| l.stage == i.stage) {
        Some(last) if case.stage == i.stage => last.note = note,
        _ => case.step(&i.stage, &actor.email, note),
    }
    put(records, &mut case, actor).await?;
    let mut out = detail(records, org, &case).await?;
    if !access.is_null() {
        out["access"] = access;
    }
    Ok(out)
}

async fn withdraw(
    st: &AppState,
    org: &str,
    actor: &Actor,
    case: &Case,
    i: &MoveInput,
) -> ApiResult<()> {
    let mut c = Check::default();
    c.note(
        "note",
        i.note.as_ref(),
        Some("Say why they stay"),
        LONG_NOTE_MAX,
    );
    c.done()?;
    let emp = store::employee(&st.records, org, &case.employee_id).await?;
    match s(&emp.values, "status") {
        EXITED => Err(conflict(format!(
            "{} has left. Rehire them instead",
            case.employee_name
        ))),
        status if can_cancel_exit(status) => {
            let why = Said {
                reason: i.note.clone(),
                ..Said::default()
            };
            let cancelled = people::undo_exit(st, org, actor, &emp.id, &why).await;
            cancelled.map(|_| ())
        }
        _ => Ok(()),
    }
}

async fn approve(
    st: &AppState,
    org: &str,
    actor: &Actor,
    case: &Case,
    i: &MoveInput,
) -> ApiResult<Value> {
    if i.stage != APPROVED {
        return Err(conflict(
            "Approve the exit first: it needs a last working day",
        ));
    }
    let exit = ExitInput {
        exit_type: case.exit_type.clone(),
        resignation_date: Some(case.resigned_on.clone()),
        exit_date: i.exit_date.clone(),
        reason: Some(case.reason.clone()),
        eligible_for_rehire: i.eligible_for_rehire,
        hand_over_to: i.hand_over_to.clone(),
        remove_access: i.remove_access,
    };
    let mut made = people::record_exit(st, org, actor, &case.employee_id, &exit).await?;
    Ok(made["access"].take())
}

/// The last step waits for the last working day and for the equipment.
async fn may_close(records: &Records, org: &str, case: &Case) -> ApiResult<()> {
    let last = case.last_day.as_deref().unwrap_or_default();
    if last > store::today(records, org).await.as_str() {
        return Err(conflict(format!(
            "{} works until {}",
            case.employee_name,
            day_name(last)
        )));
    }
    let has = held(records, org, &case.employee).await?;
    if has.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = has.iter().filter_map(|d| d["title"].as_str()).collect();
    Err(conflict(format!(
        "{} still has: {}. Mark it as returned first",
        case.employee_name,
        names.join(", ")
    )))
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CaseInput {
    pub knowledge_transfer_done: bool,
    pub documents_issued: bool,
    pub interview_notes: String,
    pub settlement: Option<f64>,
    pub version: Option<i64>,
}

/// What HR notes on the way: the handover, the papers, the interview and the final settlement.
pub async fn change_case(
    records: &Records,
    org: &str,
    actor: &Actor,
    id: &str,
    i: &CaseInput,
) -> ApiResult<Value> {
    let mut case = case_of(records, org, id).await?;
    if case.stage == WITHDRAWN {
        return Err(conflict("This exit was withdrawn"));
    }
    if i.version.is_some_and(|v| v != case.version) {
        return Err(store::changed_under_you());
    }
    let mut c = Check::default();
    c.max("interviewNotes", &i.interview_notes, NOTES_MAX);
    if i.settlement
        .is_some_and(|x| !(-AMOUNT_MAX..=AMOUNT_MAX).contains(&x))
    {
        c.fail("settlement", "This amount is too large");
    }
    c.done()?;
    case.knowledge_transfer_done = i.knowledge_transfer_done;
    case.documents_issued = i.documents_issued;
    i.interview_notes
        .trim()
        .clone_into(&mut case.interview_notes);
    case.settlement = i.settlement.map(|x| to_rupees(to_paise(x)));
    put(records, &mut case, actor).await?;
    detail(records, org, &case).await
}

/// Whole days until `last`; None once it has passed.
fn days_left(today: &str, last: Option<&str>) -> Option<i64> {
    use portal_engine::calendar::day_number;
    let last = last.filter(|d| is_date(d))?;
    let days = day_number(last)? - day_number(today)?;
    (days >= 0).then_some(days)
}

async fn detail(records: &Records, org: &str, case: &Case) -> ApiResult<Value> {
    let today = store::today(records, org).await;
    let (has, checklist) = if case.open {
        (
            held(records, org, &case.employee).await?,
            checklists::leaving_progress(records, org, &case.employee_id).await?,
        )
    } else {
        (Vec::new(), Value::Null)
    };
    Ok(json!({
        "id": case.id, "employeeId": case.employee_id, "employee": case.employee, "employeeName": case.employee_name,
        "stage": case.stage, "open": case.open, "exitType": case.exit_type, "resignedOn": case.resigned_on,
        "lastDay": case.last_day, "daysLeft": days_left(&today, case.last_day.as_deref()), "reason": case.reason,
        "knowledgeTransferDone": case.knowledge_transfer_done, "documentsIssued": case.documents_issued,
        "interviewNotes": case.interview_notes, "settlement": case.settlement, "log": case.log,
        "version": case.version, "held": has, "checklist": checklist,
    }))
}

/// Every exit, the open ones first, then the newest.
pub async fn read_all(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Case> = store_of(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "open": -1, "createdAt": -1, "_id": 1 })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    let mut out = Vec::new();
    for case in &rows {
        out.push(detail(records, org, case).await?);
    }
    Ok(json!({ "exits": out, "stages": STAGES }))
}

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    read_all(&st.records, &org).await.map(Json)
}

pub async fn start(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ResignInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let made = open_exit(&st.records, &org, &actor, &input).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

pub async fn change(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<CaseInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    change_case(&st.records, &org, &actor, &id, &input)
        .await
        .map(Json)
}

pub async fn step(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<MoveInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    move_case(&st, &org, &actor, &id, &input).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::days_left;

    #[test]
    fn counts_the_days_to_the_last_one() {
        assert_eq!(days_left("2026-03-01", Some("2026-03-11")), Some(10));
        assert_eq!(days_left("2026-03-01", Some("2026-03-01")), Some(0));
        assert_eq!(days_left("2026-03-01", Some("2026-02-28")), None);
        assert_eq!(days_left("2026-03-01", None), None);
    }
}
