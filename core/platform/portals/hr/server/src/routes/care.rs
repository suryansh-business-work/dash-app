//! The checks every write of a goal, a training, a review, a document, an attendance mark and a candidate passes,
//! whether it comes from a page, a tool, a workflow or another portal's event.

use crate::rules::input::Check;
use crate::rules::now;
use crate::store::{self, b, employee_by_email, n, opt, push_json, s};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::records::Records;
use portal_engine::tenancy::{members, not_your_own, runs};
use serde_json::{Map, Value, json};

/// Modules whose records are about one person (`employee`, the work email).
const ABOUT_SOMEONE: [&str; 4] = ["goals", "trainings", "documents", "attendance"];
const NOBODY: &str = "No employee has this work email";

pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    let about_someone = ABOUT_SOMEONE.contains(&draft.module.as_str());
    if about_someone && draft.via != Via::Reaction {
        hr_only(records, draft).await?;
    }
    if !matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let mut c = Check::default();
    if about_someone {
        check_person(records, draft, "employee", &mut c).await?;
    }
    match draft.module.as_str() {
        "goals" => check_goal(records, draft, &mut c).await?,
        "trainings" => check_training(records, draft, &mut c).await,
        "documents" => check_document(records, draft, &mut c).await,
        "attendance" => check_attendance(records, draft, &mut c).await?,
        "reviews" => check_review(records, draft, &mut c).await?,
        "candidates" => check_candidate(draft, &mut c),
        "holidays" => check_holiday(draft, &mut c),
        "targets" => check_target(draft, &mut c),
        _ => {}
    }
    c.done()
}

/// The goals of a target, one a line: a name, a colon, a number and its unit.
const GOALS_MAX: usize = 20;

/// What is wrong with the goals of a target.
fn goals_problem(text: &str) -> Option<String> {
    let mut names = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let told = line.rsplit_once(':').and_then(|(name, rest)| {
            let number: f64 = rest.split_whitespace().next()?.parse().ok()?;
            let good = !name.trim().is_empty() && number.is_finite() && number > 0.0;
            good.then(|| name.trim().to_lowercase())
        });
        let Some(name) = told else {
            return Some(format!(
                "Write “{line}” as a name, a colon and a number above 0, like Calls: 200 calls"
            ));
        };
        if names.contains(&name) {
            return Some(format!("“{line}” has the name of another goal"));
        }
        names.push(name);
    }
    (names.len() > GOALS_MAX).then(|| format!("At most {GOALS_MAX} goals"))
}

fn check_target(draft: &Draft, c: &mut Check) {
    let goals = draft.text("goals");
    if goals == draft.was("goals") {
        return;
    }
    if let Some(problem) = goals_problem(goals) {
        c.fail("goals", problem);
    }
}

/// Members see their own records here, but only HR writes them; what they may change is on the Employee portal.
async fn hr_only(records: &Records, draft: &Draft) -> ApiResult<()> {
    let of_the_organization = members(&records.db, &draft.org)
        .await?
        .iter()
        .any(|m| m.email.eq_ignore_ascii_case(&draft.actor));
    if of_the_organization && !runs(&records.db, &draft.org, &draft.actor).await? {
        return Err(ApiError::forbidden(
            "Only HR (the organization's owners, admins and HR managers) can change this. Use the Employee portal for your part.",
        ));
    }
    Ok(())
}

/// `key` names someone on record; their email is kept as the record has it.
async fn check_person(
    records: &Records,
    draft: &mut Draft,
    key: &str,
    c: &mut Check,
) -> ApiResult<()> {
    let given = draft.text(key).trim().to_owned();
    if given.is_empty() || given == draft.was(key) {
        return Ok(());
    }
    match employee_by_email(records, &draft.org, &given).await? {
        Some(e) => {
            let email = json!(s(&e.values, "email"));
            draft.values.insert(key.into(), email);
            if draft.module == "attendance" {
                draft
                    .values
                    .insert("employeeName".into(), json!(s(&e.values, "name")));
            }
        }
        None => c.fail(key, NOBODY),
    }
    Ok(())
}

/// The kind says whether a holiday is optional (and the other way round where only that is sent). Regions and cities
/// need their country.
fn check_holiday(draft: &mut Draft, c: &mut Check) {
    let was_optional = draft
        .current
        .as_ref()
        .is_some_and(|r| b(&r.values, "optional"));
    let optional = b(&draft.values, "optional");
    let same_kind = draft.text("kind") == draft.was("kind") || draft.text("kind").is_empty();
    if same_kind && (optional != was_optional || draft.text("kind").is_empty()) {
        let kind = if optional { "optional" } else { "public" };
        draft.values.insert("kind".into(), json!(kind));
    }
    let optional = draft.text("kind") != "public";
    draft.values.insert("optional".into(), json!(optional));
    let empty = |key: &str| {
        let list = draft.values.get(key).and_then(Value::as_array);
        list.is_none_or(Vec::is_empty)
    };
    if empty("countries") && !(empty("regions") && empty("cities")) {
        c.fail("countries", "Choose the country of these places");
    }
}

fn range(c: &mut Check, v: &Map<String, Value>, key: &str, max: f64) {
    if n(v, key).is_some_and(|x| !(0.0..=max).contains(&x)) {
        c.fail(key, format!("Use a number from 0 to {max}"));
    }
}

/// `later` is not before `earlier`, when both are given.
fn order(c: &mut Check, v: &Map<String, Value>, earlier: &str, later: &str, message: &str) {
    if let (Some(a), Some(z)) = (opt(v, earlier), opt(v, later))
        && z < a
    {
        c.fail(later, message);
    }
}

async fn check_goal(records: &Records, draft: &mut Draft, c: &mut Check) -> ApiResult<()> {
    let v = &draft.values;
    range(c, v, "weight", 100.0);
    range(c, v, "progress", 100.0);
    order(
        c,
        v,
        "startDate",
        "dueDate",
        "The due day cannot be before the first day",
    );
    let weight = n(v, "weight").unwrap_or(0.0);
    if draft.text("status") != "active" || weight <= 0.0 {
        return Ok(());
    }
    let mut of_person = Map::new();
    of_person.insert("employee".into(), json!(draft.text("employee")));
    of_person.insert("status".into(), json!("active"));
    let id = draft.current.as_ref().map_or("", |r| r.id.as_str());
    let others: f64 = records
        .all(&draft.org, "goals", &of_person)
        .await?
        .iter()
        .filter(|g| g.id != id)
        .filter_map(|g| n(&g.values, "weight"))
        .sum();
    if others + weight > 100.0 {
        let left = (100.0 - others).max(0.0);
        c.fail(
            "weight",
            format!("The person's active goals add up to at most 100. {left} is left"),
        );
    }
    Ok(())
}

fn fill(draft: &mut Draft, key: &str, value: &str) {
    if draft.text(key).is_empty() {
        draft.values.insert(key.into(), json!(value));
    }
}

async fn check_training(records: &Records, draft: &mut Draft, c: &mut Check) {
    let today = store::today(records, &draft.org).await;
    if draft.kind == WriteKind::Create {
        fill(draft, "assignedOn", &today);
    }
    if draft.text("status") == "completed" {
        fill(draft, "completedOn", &today);
    } else {
        draft.values.insert("completedOn".into(), Value::Null);
    }
    order(
        c,
        &draft.values,
        "assignedOn",
        "dueDate",
        "The due day cannot be before the day it was given",
    );
}

async fn check_document(records: &Records, draft: &mut Draft, c: &mut Check) {
    let equipment = draft.text("area") == "equipment";
    if equipment && draft.kind == WriteKind::Create {
        let today = store::today(records, &draft.org).await;
        fill(draft, "issuedOn", &today);
    }
    if !equipment && !draft.text("returnedOn").is_empty() {
        c.fail("returnedOn", "Only equipment is returned");
    }
    let v = &draft.values;
    order(
        c,
        v,
        "issuedOn",
        "expiresOn",
        "This cannot end before it was issued",
    );
    order(
        c,
        v,
        "issuedOn",
        "returnedOn",
        "It cannot come back before it was given",
    );
}

async fn check_attendance(records: &Records, draft: &mut Draft, c: &mut Check) -> ApiResult<()> {
    if draft.via != Via::Reaction {
        draft.values.insert("markedFrom".into(), json!("hr"));
    }
    let today = store::today(records, &draft.org).await;
    if draft.text("day") > today.as_str() {
        c.fail("day", "A day to come cannot be marked yet");
    }
    range(c, &draft.values, "hours", 24.0);
    order(
        c,
        &draft.values,
        "firstIn",
        "lastOut",
        "This is before the first in",
    );
    Ok(())
}

async fn check_review(records: &Records, draft: &mut Draft, c: &mut Check) -> ApiResult<()> {
    check_person(records, draft, "employeeEmail", c).await?;
    range(c, &draft.values, "score", 10.0);
    let before = draft.current.as_ref().map(|r| r.values.clone());
    let judged = ["rating", "score", "managerAssessment"].iter().any(|k| {
        let new = draft.values.get(*k).unwrap_or(&Value::Null);
        let old = before.as_ref().and_then(|v| v.get(*k));
        !new.is_null() && Some(new) != old
    });
    if judged && draft.via != Via::Reaction {
        let person = draft.text("employeeEmail").to_owned();
        not_your_own(
            &records.db,
            &draft.org,
            &draft.actor,
            &person,
            "rate your own review",
        )
        .await?;
    }
    Ok(())
}

/// One line of a candidate's history.
pub fn stage_entry(by: &str, from: &str, to: &str, note: &str) -> Value {
    json!({ "at": now(), "by": by, "from": from, "to": to, "note": note })
}

fn check_candidate(draft: &mut Draft, c: &mut Check) {
    range(c, &draft.values, "rating", 5.0);
    // Written here and on the HR desk only, whatever a form sends.
    let kept = |key: &str| {
        draft
            .current
            .as_ref()
            .and_then(|r| r.values.get(key))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let (log, record) = (kept("stageLog"), kept("employeeRecord"));
    draft.values.insert("stageLog".into(), log.clone());
    draft.values.insert("employeeRecord".into(), record);
    let (from, to) = (
        draft.was("stage").to_owned(),
        draft.text("stage").to_owned(),
    );
    // Left out on creation: the record starts at the first stage.
    let to = if to.is_empty() { "applied".into() } else { to };
    if from == to {
        return;
    }
    let note = draft.text("stageNote").trim().to_owned();
    let entry = stage_entry(&draft.actor, &from, &to, &note);
    draft
        .values
        .insert("stageLog".into(), push_json(Some(&log), entry));
    draft.values.insert("stageNote".into(), Value::Null);
}

/// Equipment that someone still has.
pub async fn held(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Value>> {
    let mut theirs = Map::new();
    theirs.insert("employee".into(), json!(email));
    theirs.insert("area".into(), json!("equipment"));
    Ok(records
        .all(org, "documents", &theirs)
        .await?
        .iter()
        .filter(|d| opt(&d.values, "returnedOn").is_none())
        .map(|d| json!({ "id": d.id, "title": s(&d.values, "title"), "issuedOn": opt(&d.values, "issuedOn") }))
        .collect())
}

/// May the person themselves see this document?
pub fn is_shared(v: &Map<String, Value>) -> bool {
    !v.contains_key("shared") || v["shared"].is_null() || b(v, "shared")
}
