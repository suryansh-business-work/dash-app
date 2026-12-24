//! Reminders and the reminders calendar: dated to-dos on a lead or
//! on their own (a reminder without a lead is a GENERAL one), listed with filters (from / to / status / lead type /
//! lead) sorted by due date, created (title and due date required), changed, ticked done or pending, and deleted.
//! The calendar adds every lead's next follow-up date as a read-only event ("Follow-up · <lead>").
//!
//! Reminders are records of the `reminders` module (title, dueAt, lead, status pending/done, assignedTo, notes), so
//! the generic pages and record tools keep working; the lead type of a reminder is its lead's, read when listed.

use crate::leads::service;
use crate::rules::text;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

pub const MODULE: &str = "reminders";
pub const GENERAL: &str = "general";
pub const PENDING: &str = "pending";
pub const DONE: &str = "done";
pub const TITLE_MAX: usize = 200;
pub const NOTES_MAX: usize = 2000;
/// The most events one calendar answer carries.
pub const CALENDAR_MAX: usize = 2000;

/// Which reminders to list. Every part may be left out.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Filter {
    /// Due on or after this time (ISO 8601 or YYYY-MM-DD).
    pub from: Option<String>,
    /// Due on or before this time (ISO 8601 or YYYY-MM-DD; a bare date counts to its end).
    pub to: Option<String>,
    /// "pending", "done" or "all" (PENDING / DONE also work).
    pub status: Option<String>,
    /// A lead type (business, creator, …), "general" for reminders without a lead, or "all".
    pub entity_type: Option<String>,
    /// Only this lead's reminders.
    pub lead: Option<String>,
}

/// A new reminder or a change to one.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct ReminderInput {
    /// What to do (required, at most 200 characters).
    pub title: Option<String>,
    /// When it is due, ISO 8601 with a time-zone offset (required when creating).
    pub due_at: Option<String>,
    /// Notes (at most 2000 characters).
    pub notes: Option<String>,
    /// The lead it belongs to; none makes a GENERAL reminder. Only read when creating.
    pub lead: Option<String>,
    /// "pending" or "done".
    pub status: Option<String>,
    /// The teammate it is for (an email of the staff directory).
    pub assigned_to: Option<String>,
}

fn field_error(field: &str, message: &str) -> ApiError {
    let mut f = BTreeMap::new();
    f.insert(field.to_owned(), message.to_owned());
    service::invalid(f)
}

/// "pending" / "done" from any case; None for "all" or nothing.
pub fn status_of(raw: Option<&str>) -> ApiResult<Option<&'static str>> {
    match raw.map(|s| s.trim().to_lowercase()).as_deref() {
        None | Some("" | "all") => Ok(None),
        Some(PENDING) => Ok(Some(PENDING)),
        Some(DONE) => Ok(Some(DONE)),
        Some(_) => Err(field_error("status", "Pick Pending or Done.")),
    }
}

/// An ISO time as the engine stores it (`2026-12-14T10:00:00Z`), or None when it is not one. A bare date is its
/// start (`end` = false) or its last second (`end` = true).
pub fn stored_time(raw: &str, end: bool) -> Option<String> {
    let raw = raw.trim();
    if raw.len() == 10 && raw.as_bytes().get(4) == Some(&b'-') {
        let t = if end { "23:59:59" } else { "00:00:00" };
        return mongodb::bson::DateTime::parse_rfc3339_str(format!("{raw}T{t}Z"))
            .ok()
            .and_then(|d| d.try_to_rfc3339_string().ok())
            .map(|s| s.replace(".000Z", "Z"));
    }
    mongodb::bson::DateTime::parse_rfc3339_str(raw)
        .ok()
        .and_then(|d| d.try_to_rfc3339_string().ok())
        .map(|s| {
            // The engine keeps whole seconds.
            match s.find('.') {
                Some(i) => format!("{}Z", &s[..i]),
                None => s,
            }
        })
}

/// Checks a new reminder or a change.
pub fn check(input: &ReminderInput, creating: bool) -> ApiResult<Map<String, Value>> {
    let mut out = Map::new();
    if let Some(t) = &input.title {
        let t = t.trim();
        if t.is_empty() {
            return Err(field_error("title", "Title is required"));
        }
        if t.chars().count() > TITLE_MAX {
            return Err(field_error(
                "title",
                &format!("Keep the title under {TITLE_MAX} characters"),
            ));
        }
        out.insert("title".into(), json!(t));
    } else if creating {
        return Err(field_error("title", "Title is required"));
    }
    match input.due_at.as_deref().map(str::trim) {
        Some("") | None if creating => {
            return Err(field_error("dueAt", "Due date is required"));
        }
        Some("") | None => {}
        Some(d) => {
            let at = stored_time(d, false)
                .ok_or_else(|| field_error("dueAt", "Pick a valid due date & time."))?;
            out.insert("dueAt".into(), json!(at));
        }
    }
    if let Some(n) = &input.notes {
        if n.chars().count() > NOTES_MAX {
            return Err(field_error(
                "notes",
                &format!("Keep the notes under {NOTES_MAX} characters"),
            ));
        }
        out.insert("notes".into(), json!(n.trim()));
    }
    if let Some(s) = status_of(input.status.as_deref())? {
        out.insert("status".into(), json!(s));
    }
    if let Some(a) = &input.assigned_to {
        let a = a.trim().to_lowercase();
        out.insert(
            "assignedTo".into(),
            if a.is_empty() { Value::Null } else { json!(a) },
        );
    }
    Ok(out)
}

/// A reminder as the pages and tools read it.
pub fn view(r: &RecordView, lead_names: &HashMap<String, (String, String)>) -> Value {
    let lead = text(&r.values, "lead");
    let (name, kind) = lead
        .as_ref()
        .and_then(|l| lead_names.get(l).cloned())
        .unwrap_or_default();
    json!({
        "id": r.id,
        "kind": "reminder",
        "entityType": if lead.is_some() { kind } else { GENERAL.to_owned() },
        "lead": lead,
        "leadName": if name.is_empty() { Value::Null } else { json!(name) },
        "title": text(&r.values, "title").unwrap_or_default(),
        "dueAt": text(&r.values, "dueAt"),
        "notes": text(&r.values, "notes"),
        "status": text(&r.values, "status").unwrap_or_else(|| PENDING.into()),
        "assignedTo": text(&r.values, "assignedTo"),
        "createdBy": r.created_by,
        "createdAt": r.created_at,
        "updatedAt": r.updated_at,
        "version": r.version,
    })
}

/// A lead's type, or what a lead without one counts as.
fn type_or_default(records: &Records, org: &str, kind: String) -> String {
    if kind.is_empty() {
        crate::data::default_lead_type(records, org)
    } else {
        kind
    }
}

/// Names and types of the given leads (deleted ones too, so an old reminder still says whose it was).
async fn lead_names(
    records: &Records,
    org: &str,
    ids: &[String],
) -> ApiResult<HashMap<String, (String, String)>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let docs: Vec<Document> = records
        .coll(service::MODULE)
        .find(doc! { "orgId": org, "_id": { "$in": ids } })
        .projection(doc! { "values.name": 1, "values.leadType": 1 })
        .await?
        .try_collect()
        .await?;
    // A lead that is gone for good has no name, and counts as the default type.
    let gone = type_or_default(records, org, String::new());
    let mut out: HashMap<String, (String, String)> = ids
        .iter()
        .map(|id| (id.clone(), (String::new(), gone.clone())))
        .collect();
    out.extend(docs.iter().map(|d| {
        let v = d.get_document("values").ok();
        let g = |k: &str| {
            v.and_then(|v| v.get_str(k).ok())
                .unwrap_or_default()
                .to_owned()
        };
        (
            d.get_str("_id").unwrap_or_default().to_owned(),
            (g("name"), type_or_default(records, org, g("leadType"))),
        )
    }));
    Ok(out)
}

/// The lead ids of a lead type (for the type filter).
async fn leads_of_type(records: &Records, org: &str, kind: &str) -> ApiResult<Vec<String>> {
    let docs: Vec<Document> = records
        .coll(service::MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.leadType": kind })
        .projection(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .filter_map(|d| d.get_str("_id").ok().map(str::to_owned))
        .collect())
}

fn range(f: &Filter) -> ApiResult<Document> {
    let mut due = Document::new();
    if let Some(from) = f.from.as_deref().filter(|s| !s.trim().is_empty()) {
        let at = stored_time(from, false)
            .ok_or_else(|| field_error("from", "Pick a valid start date."))?;
        due.insert("$gte", at);
    }
    if let Some(to) = f.to.as_deref().filter(|s| !s.trim().is_empty()) {
        let at =
            stored_time(to, true).ok_or_else(|| field_error("to", "Pick a valid end date."))?;
        due.insert("$lte", at);
    }
    Ok(due)
}

/// Reminders matching the filter, by due date.
pub async fn list(records: &Records, org: &str, f: &Filter) -> ApiResult<Value> {
    let mut q = doc! { "orgId": org, "deletedAt": Bson::Null };
    let due = range(f)?;
    if !due.is_empty() {
        q.insert("values.dueAt", due);
    }
    if let Some(s) = status_of(f.status.as_deref())? {
        q.insert("values.status", s);
    }
    if let Some(l) = f.lead.as_deref().filter(|l| !l.is_empty()) {
        q.insert("values.lead", l);
    }
    match f
        .entity_type
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "all")
    {
        Some(GENERAL) => {
            q.insert(
                "$or",
                vec![
                    doc! { "values.lead": Bson::Null },
                    doc! { "values.lead": { "$exists": false } },
                ],
            );
        }
        Some(kind) => {
            let ids = leads_of_type(records, org, kind).await?;
            q.insert("values.lead", doc! { "$in": ids });
        }
        None => {}
    }
    let docs: Vec<Document> = records
        .coll(MODULE)
        .find(q)
        .sort(doc! { "values.dueAt": 1, "_id": 1 })
        .limit(i64::try_from(CALENDAR_MAX).unwrap_or(2000))
        .await?
        .try_collect()
        .await?;
    let items: Vec<RecordView> = docs.iter().map(RecordView::from_doc).collect();
    let ids: Vec<String> = items
        .iter()
        .filter_map(|r| text(&r.values, "lead"))
        .collect();
    let names = lead_names(records, org, &ids).await?;
    Ok(json!({ "items": items.iter().map(|r| view(r, &names)).collect::<Vec<_>>() }))
}

/// The calendar: reminders (editable) plus each lead's next follow-up date (read-only), for the filter's range.
/// Follow-ups are left out when only done reminders are asked for.
pub async fn calendar(records: &Records, org: &str, f: &Filter) -> ApiResult<Value> {
    let reminders = list(records, org, f).await?;
    let mut events: Vec<Value> = reminders["items"].as_array().cloned().unwrap_or_default();
    let status = status_of(f.status.as_deref())?;
    let kind = f
        .entity_type
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "all");
    if status != Some(DONE) && kind != Some(GENERAL) {
        let mut q = doc! { "orgId": org, "deletedAt": Bson::Null, "values.nextFollowUp": { "$nin": [Bson::Null, ""] } };
        let mut day = Document::new();
        if let Some(from) = f.from.as_deref().filter(|s| !s.trim().is_empty()) {
            day.insert("$gte", from.trim().chars().take(10).collect::<String>());
        }
        if let Some(to) = f.to.as_deref().filter(|s| !s.trim().is_empty()) {
            day.insert("$lte", to.trim().chars().take(10).collect::<String>());
        }
        if !day.is_empty() {
            day.insert("$nin", vec![Bson::Null, Bson::String(String::new())]);
            q.insert("values.nextFollowUp", day);
        }
        if let Some(k) = kind {
            q.insert("values.leadType", k);
        }
        if let Some(l) = f.lead.as_deref().filter(|l| !l.is_empty()) {
            q.insert("_id", l);
        }
        let leads: Vec<Document> = records
            .coll(service::MODULE)
            .find(q)
            .projection(doc! { "values.name": 1, "values.leadType": 1, "values.nextFollowUp": 1 })
            .limit(i64::try_from(CALENDAR_MAX).unwrap_or(2000))
            .await?
            .try_collect()
            .await?;
        for d in &leads {
            let v = d.get_document("values").ok();
            let g = |k: &str| {
                v.and_then(|v| v.get_str(k).ok())
                    .unwrap_or_default()
                    .to_owned()
            };
            let id = d.get_str("_id").unwrap_or_default();
            let name = g("name");
            events.push(json!({
                "id": format!("f-{id}"),
                "kind": "followup",
                "entityType": type_or_default(records, org, g("leadType")),
                "lead": id,
                "leadName": name,
                "title": format!("Follow-up · {name}"),
                "dueAt": g("nextFollowUp"),
                "notes": Value::Null,
                "status": Value::Null,
            }));
        }
    }
    events.sort_by(|a, b| {
        a["dueAt"]
            .as_str()
            .unwrap_or_default()
            .cmp(b["dueAt"].as_str().unwrap_or_default())
    });
    events.truncate(CALENDAR_MAX);
    Ok(json!({ "items": events }))
}

pub(super) async fn one(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Reminder not found"))
}

async fn answer(records: &Records, org: &str, r: &RecordView) -> ApiResult<Value> {
    let ids: Vec<String> = text(&r.values, "lead").into_iter().collect();
    let names = lead_names(records, org, &ids).await?;
    Ok(view(r, &names))
}

async fn check_assignee(records: &Records, org: &str, v: &Map<String, Value>) -> ApiResult<()> {
    if let Some(a) = v.get("assignedTo").and_then(Value::as_str)
        && !records.staff().is_staff(org, a).await?
    {
        return Err(field_error(
            "assignedTo",
            "Pick someone from your team for this reminder.",
        ));
    }
    Ok(())
}

/// Creates a reminder; one without a lead is GENERAL.
pub async fn create(
    records: &Records,
    org: &str,
    input: &ReminderInput,
    by: &str,
) -> ApiResult<Value> {
    let mut values = check(input, true)?;
    check_assignee(records, org, &values).await?;
    if let Some(l) = input
        .lead
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        service::lead(records, org, l).await?;
        values.insert("lead".into(), json!(l));
    }
    values.entry("status").or_insert_with(|| json!(PENDING));
    values.entry("notes").or_insert_with(|| json!(""));
    let r = records
        .create(org, MODULE, &values, None, &Actor::person(by))
        .await?;
    answer(records, org, &r).await
}

async fn save(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
    change: impl Fn(&mut Map<String, Value>),
) -> ApiResult<Value> {
    for _ in 0..3 {
        let r = one(records, org, id).await?;
        let mut values = r.values.clone();
        change(&mut values);
        match records
            .update(org, MODULE, id, &values, r.version, &Actor::person(by))
            .await?
        {
            Outcome::Done(saved) => return answer(records, org, &saved).await,
            Outcome::NotFound => return Err(ApiError::not_found("Reminder not found")),
            Outcome::Conflict(_) => {}
        }
    }
    Err(ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "Someone else changed this reminder meanwhile. Try again.",
    ))
}

/// Changes a reminder's title, due date, notes, status or assignee.
pub async fn update(
    records: &Records,
    org: &str,
    id: &str,
    input: &ReminderInput,
    by: &str,
) -> ApiResult<Value> {
    let patch = check(input, false)?;
    check_assignee(records, org, &patch).await?;
    save(records, org, id, by, |v| {
        for (k, x) in &patch {
            v.insert(k.clone(), x.clone());
        }
    })
    .await
}

/// Ticks a reminder done, or back to pending.
pub async fn toggle(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    save(records, org, id, by, |v| {
        let done = v.get("status").and_then(Value::as_str) == Some(DONE);
        v.insert("status".into(), json!(if done { PENDING } else { DONE }));
    })
    .await
}

/// Deletes a reminder.
pub async fn delete(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    one(records, org, id).await?;
    match records
        .set_deleted(org, MODULE, id, true, None, &Actor::person(by))
        .await?
    {
        Outcome::Done(_) => Ok(json!({ "ok": true })),
        _ => Err(ApiError::not_found("Reminder not found")),
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_reminder_needs_a_title_and_a_valid_due_date() {
        let err = |i: ReminderInput, c: bool| check(&i, c).unwrap_err().message;
        assert_eq!(err(ReminderInput::default(), true), "Title is required");
        assert_eq!(
            err(
                ReminderInput {
                    title: Some("  ".into()),
                    ..ReminderInput::default()
                },
                false
            ),
            "Title is required"
        );
        assert_eq!(
            err(
                ReminderInput {
                    title: Some("Call".into()),
                    ..ReminderInput::default()
                },
                true
            ),
            "Due date is required"
        );
        assert_eq!(
            err(
                ReminderInput {
                    title: Some("Call".into()),
                    due_at: Some("tomorrow".into()),
                    ..ReminderInput::default()
                },
                true
            ),
            "Pick a valid due date & time."
        );
        let ok = check(
            &ReminderInput {
                title: Some(" Call Asha ".into()),
                due_at: Some("2026-12-14T15:30:00+05:30".into()),
                notes: Some(" bring the menu ".into()),
                status: Some("DONE".into()),
                ..ReminderInput::default()
            },
            true,
        )
        .unwrap();
        assert_eq!(ok["title"], "Call Asha");
        assert_eq!(ok["dueAt"], "2026-12-14T10:00:00Z");
        assert_eq!(ok["notes"], "bring the menu");
        assert_eq!(ok["status"], "done");
        assert!(status_of(Some("later")).is_err());
        assert_eq!(status_of(Some("All")).unwrap(), None);
        assert_eq!(
            stored_time("2026-12-14", true).as_deref(),
            Some("2026-12-14T23:59:59Z")
        );
        assert_eq!(
            stored_time("2026-12-14", false).as_deref(),
            Some("2026-12-14T00:00:00Z")
        );
    }
}
