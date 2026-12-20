//! Time away from the computer. The person claims it, somebody who manages their time approves it, and only then it
//! counts. The same functions serve the app, the pages and the AI tools.

use crate::people::{self, Grant, Viewer};
use crate::store::{DAY, coll, int, now, text};
use crate::{hours, mail, projects, settings, sync, zone};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use portal_engine::values::{FieldErrors, civil_from_days, is_date};
use portal_engine::writes;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// The most one person can claim for one day.
const DAY_MINUTES: i64 = 16 * 60;
const MOST: i64 = 500;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ClaimInput {
    /// The id the app gave it.
    pub id: String,
    pub day: String,
    pub from: String,
    pub minutes: i64,
    pub reason: String,
    pub project: Option<String>,
    /// An open task of that project.
    pub task: Option<String>,
    pub note: String,
}

fn value(r: &RecordView, k: &str) -> String {
    r.values
        .get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn minutes(r: &RecordView) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    r.values
        .get("minutes")
        .and_then(Value::as_f64)
        .map_or(0, |m| m.round() as i64)
}

/// A claim as the app and the pages read it.
pub fn view(r: &RecordView) -> Value {
    let v = |k: &str| value(r, k);
    json!({
        "id": r.id, "person": v("employee"), "day": v("day"), "from": v("from"), "minutes": minutes(r), "reason": v("reason"),
        "project": Some(v("project")).filter(|p| !p.is_empty()), "task": Some(v("task")).filter(|t| !t.is_empty()), "note": v("note"), "status": v("status"),
        "decidedBy": v("decidedBy"), "decisionNote": v("decisionNote"), "createdAt": r.created_at,
    })
}

/// Claims that match, newest day first, with what their project and task are called.
pub async fn list(
    records: &Records,
    org: &str,
    only: Document,
    most: i64,
) -> ApiResult<Vec<Value>> {
    let mut filter = only;
    filter.extend(doc! { "orgId": org, "deletedAt": Bson::Null });
    let sort = doc! { "values.day": -1, "createdAt": -1, "_id": 1 };
    let rows: Vec<Document> = records
        .coll("claims")
        .find(filter)
        .sort(sort)
        .limit(most.clamp(1, MOST))
        .await?
        .try_collect()
        .await?;
    let projects = projects::called(records, org, "projects", "name").await?;
    let tasks = projects::called(records, org, "tasks", "title").await?;
    let named = |d: &Document| {
        let mut claim = view(&RecordView::from_doc(d));
        claim["projectName"] = json!(claim["project"].as_str().and_then(|p| projects.get(p)));
        claim["taskTitle"] = json!(claim["task"].as_str().and_then(|t| tasks.get(t)));
        claim
    };
    Ok(rows.iter().map(named).collect())
}

pub async fn of_person(
    records: &Records,
    org: &str,
    email: &str,
    most: i64,
) -> ApiResult<Vec<Value>> {
    list(records, org, doc! { "values.employee": email }, most).await
}

/// Minutes this person claimed for a day already, whatever became of them but a no.
async fn claimed(records: &Records, org: &str, email: &str, day: &str) -> ApiResult<i64> {
    let filter = doc! {
        "orgId": org, "deletedAt": Bson::Null, "values.employee": email, "values.day": day,
        "values.status": { "$in": ["pending", "approved"] },
    };
    let rows: Vec<Document> = records
        .coll("claims")
        .find(filter)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .filter_map(|d| d.get_document("values").ok())
        .map(|v| int(v, "minutes"))
        .sum())
}

async fn problems(
    records: &Records,
    org: &str,
    g: &Grant,
    c: &ClaimInput,
) -> ApiResult<FieldErrors> {
    let (s, _) = settings::read(records, org).await?;
    let local = zone::local(&records.db, &g.zone, now()).await?;
    let mut out = FieldErrors::new();
    let mut wrong = |bad: bool, field: &str, why: String| {
        if bad {
            out.entry(field.into()).or_insert(why);
        }
    };
    wrong(!is_date(&c.day), "day", "Use a day like 2026-09-21.".into());
    wrong(
        c.day > local.day,
        "day",
        "This day is still to come.".into(),
    );
    let back = s.off_computer.max_days_back;
    wrong(
        c.day < calendar::add_days(&local.day, -back),
        "day",
        format!("Claim time of the last {back} days."),
    );
    let from = settings::clock(&c.from);
    wrong(
        !c.from.is_empty() && from.is_none(),
        "from",
        "Use a time like 14:30, or leave it empty.".into(),
    );
    wrong(
        !(1..=DAY_MINUTES).contains(&c.minutes),
        "minutes",
        format!("Use 1 to {DAY_MINUTES} minutes."),
    );
    let ends = from.unwrap_or(0) + c.minutes;
    wrong(
        c.day == local.day && ends > local.minute + 1,
        "minutes",
        "This time is still to come.".into(),
    );
    let reasons = records.offered(org, "claims", "reason");
    wrong(
        !reasons.iter().any(|(v, _)| *v == c.reason),
        "reason",
        "Choose a reason of the list.".into(),
    );
    let note = c.note.trim().chars().count();
    wrong(
        !(3..=500).contains(&note),
        "note",
        "Say in 3 to 500 characters what you did.".into(),
    );
    if out.is_empty() && claimed(records, org, &g.email, &c.day).await? + c.minutes > DAY_MINUTES {
        out.insert(
            "minutes".into(),
            "All claims of a day together are at most 16 hours.".into(),
        );
    }
    Ok(out)
}

/// The claim the app sent before with this id.
async fn known(
    records: &Records,
    org: &str,
    email: &str,
    id: &str,
) -> ApiResult<Option<RecordView>> {
    if id.is_empty() {
        return Ok(None);
    }
    let same = doc! { "orgId": org, "values.employee": email, "values.clientId": id };
    Ok(records
        .coll("claims")
        .find_one(same)
        .await?
        .map(|d| RecordView::from_doc(&d)))
}

/// The person claims time of their own.
pub async fn add(
    records: &Records,
    origin: &str,
    org: &str,
    g: &Grant,
    c: ClaimInput,
) -> ApiResult<Value> {
    if !settings::read(records, org).await?.0.off_computer.enabled {
        return Err(ApiError::forbidden(
            "This organization does not use off-computer time.",
        ));
    }
    if let Some(r) = known(records, org, &g.email, &c.id).await? {
        return Ok(view(&r));
    }
    let mut wrong = problems(records, org, g, &c).await?;
    let (project, task) = (c.project.as_deref(), c.task.as_deref());
    let about = projects::chosen(records, org, &g.email, project, task).await?;
    let other = |id: Option<&str>, kept: &str| id.is_some_and(|i| !i.is_empty() && i != kept);
    if other(project, &about.project) {
        wrong.insert("project".into(), "Choose an open project.".into());
    }
    if other(task, &about.task) {
        wrong.insert("task".into(), "Choose an open task of the project.".into());
    }
    if !c.id.is_empty() && !sync::is_uuid(&c.id) {
        wrong.insert("id".into(), "Use a lowercase UUID.".into());
    }
    if !wrong.is_empty() {
        return Err(ApiError::invalid(wrong));
    }
    let values = json!({
        "employee": &g.email, "day": c.day, "from": c.from, "minutes": c.minutes, "reason": c.reason,
        "project": about.project, "task": about.task, "note": c.note.trim(), "status": "pending", "clientId": c.id,
    });
    let made = writes::create(records, org, "claims", map(values), &g.email).await?;
    for boss in people::bosses(records, org, g)
        .await?
        .into_iter()
        .filter(|b| *b != g.email)
    {
        let letter = mail::Letter {
            kind: "claim",
            name: records.staff().name_of(&boss).await?,
            to: boss,
            subject: format!(
                "{} asks for {} of off-computer time",
                g.called(),
                mail::spell(c.minutes)
            ),
            lines: vec![format!(
                "{} claims {} on {}.",
                g.called(),
                mail::spell(c.minutes),
                calendar::day_name(&c.day)
            )],
            button: Some(("Decide", format!("{origin}/o/{org}/approvals"))),
            ..mail::Letter::default()
        };
        mail::send(records, org, letter, &g.email).await?;
    }
    Ok(view(&made))
}

fn map(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn decided() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "This claim was decided already. Reload the page.",
    )
}

pub async fn withdraw(records: &Records, org: &str, email: &str, id: &str) -> ApiResult<Value> {
    let r = match known(records, org, email, id).await? {
        Some(r) => r,
        None => writes::live(records, org, "claims", id).await?,
    };
    if value(&r, "employee") != email {
        return Err(ApiError::not_found("Claim not found"));
    }
    if value(&r, "status") != "pending" {
        return Err(decided());
    }
    let saved = writes::save(
        records,
        org,
        "claims",
        &r,
        map(json!({ "status": "withdrawn" })),
        email,
    )
    .await?;
    Ok(view(&saved))
}

/// Yes or no to somebody's claim; a no says why.
pub async fn decide(
    records: &Records,
    origin: &str,
    v: &Viewer,
    id: &str,
    yes: bool,
    note: &str,
) -> ApiResult<Value> {
    let r = writes::live(records, &v.org, "claims", id).await?;
    let (email, day) = (value(&r, "employee"), value(&r, "day"));
    if !v.manages(&email) {
        return Err(ApiError::not_found("Claim not found"));
    }
    tenancy::not_your_own(
        &records.db,
        &v.org,
        &v.email,
        &email,
        "decide on your own claim",
    )
    .await?;
    if value(&r, "status") != "pending" {
        return Err(decided());
    }
    let note = note.trim();
    let mut wrong = FieldErrors::new();
    if note.chars().count() > 500 {
        wrong.insert("note".into(), "Use at most 500 characters.".into());
    } else if !yes && note.chars().count() < 3 {
        wrong.insert("note".into(), "Say why, in at least 3 characters.".into());
    }
    if !wrong.is_empty() {
        return Err(ApiError::invalid(wrong));
    }
    let at = DateTime::from_millis(now())
        .try_to_rfc3339_string()
        .unwrap_or_default();
    let set = json!({ "status": if yes { "approved" } else { "rejected" }, "decidedBy": v.email, "decidedAt": at, "decisionNote": note });
    let saved = writes::save(records, &v.org, "claims", &r, map(set), &v.email).await?;
    hours::rebuild(records, &v.org, &email, &day).await?;
    if email != v.email {
        answer(records, origin, v, &email, &saved, yes, note).await?;
    }
    Ok(view(&saved))
}

async fn answer(
    records: &Records,
    origin: &str,
    v: &Viewer,
    email: &str,
    r: &RecordView,
    yes: bool,
    note: &str,
) -> ApiResult<()> {
    let said = if yes { "approved" } else { "did not approve" };
    let mut lines = vec![format!(
        "{} {said} your {} on {}.",
        v.name,
        mail::spell(minutes(r)),
        calendar::day_name(&value(r, "day"))
    )];
    if !note.is_empty() {
        lines.push(format!("Their answer: {note}"));
    }
    let letter = mail::Letter {
        kind: "claim",
        to: email.to_owned(),
        name: records.staff().name_of(email).await?,
        subject: format!(
            "Your off-computer time was {}",
            if yes { "approved" } else { "not approved" }
        ),
        lines,
        button: Some(("My claims", format!("{origin}/o/{}/off-computer", v.org))),
        ..mail::Letter::default()
    };
    mail::send(records, &v.org, letter, &v.email).await
}

/// Approved minutes per person and project between two days, for billing: `(email, project, minutes)`.
pub async fn approved(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
) -> ApiResult<Vec<(String, String, i64)>> {
    let pipeline = [
        doc! { "$match": {
            "orgId": org, "deletedAt": Bson::Null, "values.status": "approved", "values.day": { "$gte": from, "$lte": to },
        } },
        doc! { "$group": {
            "_id": { "email": "$values.employee", "project": "$values.project" }, "minutes": { "$sum": "$values.minutes" },
        } },
    ];
    let rows: Vec<Document> = coll(&records.db, "claims")
        .aggregate(pipeline)
        .await?
        .try_collect()
        .await?;
    let row = |d: &Document| {
        let id = d.get_document("_id").cloned().unwrap_or_default();
        (text(&id, "email"), text(&id, "project"), int(d, "minutes"))
    };
    Ok(rows.iter().map(row).collect())
}

/// The earliest day anything can have been recorded on, for sums over all time.
pub fn beginning() -> String {
    civil_from_days(0)
}

/// Today in UTC, a day ahead for people east of it.
pub fn latest_day() -> String {
    civil_from_days(now().div_euclid(DAY) + 1)
}
