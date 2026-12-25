//! The meetings the Note Taker (the AI portal) records about a lead. The CRM never reads the AI portal: it asks for a
//! note taker with an event (`crm.meeting-requests.created`), hears the answer (`ai.meeting-requests.answered`), and
//! keeps its own copy of what the AI portal says about the meetings linked to its leads (`ai.meetings.*`) and of the
//! notes once a person has reviewed them there (`ai.meeting-notes.created`). A person reads the notes here and chooses
//! what to keep on the lead: a note, tasks from the action items. Nothing is kept by itself, and the lead's stage is
//! never moved.

use super::inbound::{leads_with, matching};
use super::notes::{Author, NoteInput};
use super::reminders::{self, ReminderInput};
use super::{notes, service, social::vs};
use crate::rules::email_key;
use crate::store;
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// One document per meeting about a lead.
pub const COPIES: &str = "crm_meetings";
/// One document per time a note taker was asked for.
pub const ASKED: &str = "crm_meeting_requests";
/// What the AI portal tells of meetings, of their notes and of the answers to the CRM's requests.
pub const EVENTS: [&str; 3] = [
    "ai.meetings.*",
    "ai.meeting-notes.*",
    "ai.meeting-requests.*",
];
/// What the CRM tells the AI portal to ask for a note taker.
pub const REQUEST: &str = "crm.meeting-requests.created";
/// The kinds of meeting the Note Taker knows.
pub const USES: [&str; 5] = ["general", "sales", "standup", "interview", "support"];
/// The languages the Note Taker is asked for; none means the organization's own.
pub const LANGUAGES: [&str; 4] = ["auto", "mixed", "hi", "en"];
/// A waiting request is called unanswered after this many minutes.
const STALE_MINUTES: i64 = 10;
/// The most meetings one read looks at.
const MOST: i64 = 2000;
/// The most of a list in the notes (and of one line) that is kept.
const MOST_LINES: usize = 50;
const LINE: usize = 600;
const SUMMARY: usize = 8000;
/// Page sizes the Note Taker page offers.
const PAGE_SIZES: [usize; 4] = [10, 25, 50, 100];

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    let by_lead = doc! { "org": 1, "lead": 1 };
    for name in [COPIES, ASKED] {
        store::coll(db, name)
            .create_index(IndexModel::builder().keys(by_lead.clone()).build())
            .await?;
    }
    // A request that was answered is only a trace; one nobody answers is not kept for ever.
    let keep = mongodb::options::IndexOptions::builder()
        .expire_after(std::time::Duration::from_secs(30 * 86_400))
        .build();
    store::coll(db, ASKED)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(keep)
                .build(),
        )
        .await?;
    Ok(())
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

fn field_error(field: &str, message: &str) -> ApiError {
    let mut f = BTreeMap::new();
    f.insert(field.to_owned(), message.to_owned());
    service::invalid(f)
}

/* ----------------------------------- events ----------------------------------- */

/// The lead a meeting is about, as the AI portal says it: a `link` of its own, or the meeting's linked fields.
fn link_of(v: &Map<String, Value>) -> Option<(String, String)> {
    let (portal, module, id, label) = match v.get("link").and_then(Value::as_object) {
        Some(l) => (
            vs(l, "portal"),
            vs(l, "module"),
            vs(l, "id"),
            vs(l, "label"),
        ),
        None => (
            vs(v, "linkedPortal"),
            vs(v, "linkedModule"),
            vs(v, "linkedId"),
            vs(v, "linkedLabel"),
        ),
    };
    let ours = portal == "crm" && (module.is_empty() || module == "leads");
    (ours && !id.is_empty()).then(|| (id, clip(&label, 200)))
}

/// The notes of a reviewed meeting, as far as the CRM keeps them: a summary, decisions, action items, follow-ups and
/// blockers, cut to a size a page can show.
fn notes_of(v: &Map<String, Value>) -> Value {
    let lines = |k: &str| -> Vec<String> {
        v.get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| clip(s, LINE))
            .filter(|s| !s.is_empty())
            .take(MOST_LINES)
            .collect()
    };
    let items: Vec<Value> = v
        .get("actionItems")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .map(|i| json!({ "text": clip(&vs(i, "text"), LINE), "owner": clip(&vs(i, "owner"), 120), "due": clip(&vs(i, "due"), 60) }))
        .filter(|i| i["text"] != "")
        .take(MOST_LINES)
        .collect();
    json!({
        "summary": clip(&vs(v, "summary"), SUMMARY), "decisions": lines("decisions"), "actionItems": items,
        "followUps": lines("followUps"), "blockers": lines("blockers"),
    })
}

/// Keeps the CRM's copy of a meeting, of its reviewed notes and of a request's answer. Other events are ignored.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let done = match ev.kind.as_str() {
        "ai.meetings.created" | "ai.meetings.updated" | "ai.meetings.restored" => {
            meeting(records, ev).await
        }
        "ai.meetings.deleted" => gone(records, ev).await,
        "ai.meeting-notes.created" | "ai.meeting-notes.updated" => reviewed(records, ev).await,
        "ai.meeting-requests.answered" => answered(records, ev).await,
        _ => return Ok(()),
    };
    done.map_err(|e| e.message)
}

fn copy_key(ev: &Envelope, id: &str) -> Document {
    doc! { "_id": format!("{}:{id}", ev.org_id) }
}

async fn gone(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if let Some(id) = ev.data["id"].as_str() {
        store::coll(&records.db, COPIES)
            .delete_one(copy_key(ev, id))
            .await?;
    }
    Ok(())
}

/// The addresses of the people a meeting is with, as the AI portal says them.
fn guests_of(v: &Map<String, Value>) -> Vec<String> {
    let all = v.get("guests").and_then(Value::as_array);
    all.into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(email_key)
        .take(MOST_LINES)
        .collect()
}

/// Who of the guests the CRM knows: the first one's lead, else a contact, for whom the lead stays empty (their page
/// and their deals find the meeting by its guests).
async fn of_guests(
    records: &Records,
    org: &str,
    guests: &[String],
) -> ApiResult<Option<(String, String)>> {
    for email in guests {
        if let Some(l) = leads_with(records, org, email).await?.first() {
            let name = crate::rules::text(&l.values, "name").unwrap_or_default();
            return Ok(Some((l.id.clone(), clip(&name, 200))));
        }
    }
    let by = doc! { "$or": [{ "values.email": { "$in": guests } }, { "values.moreEmails": { "$in": guests } }] };
    let contacts = matching(records, org, crate::sales::CONTACTS, by).await?;
    Ok(contacts.first().map(|c| {
        let name = crate::rules::text(&c.values, "name").unwrap_or_default();
        (String::new(), clip(&name, 200))
    }))
}

/// The id, values and lead of an event about a meeting; None when it is about nobody this organization's CRM knows.
async fn about_lead<'a>(
    records: &Records,
    ev: &'a Envelope,
) -> ApiResult<Option<(&'a str, &'a Map<String, Value>, String, String)>> {
    let (Some(id), Some(v)) = (
        ev.data["id"].as_str().filter(|i| !i.is_empty()),
        ev.data["values"].as_object(),
    ) else {
        return Ok(None);
    };
    let coll = store::coll(&records.db, COPIES);
    if let Some((lead, label)) = link_of(v) {
        if service::lead(records, &ev.org_id, &lead).await.is_err() {
            return Ok(None);
        }
        return Ok(Some((id, v, lead, label)));
    }
    // Reviewed notes do not say who was invited: they go where the meeting is.
    if ev.kind.starts_with("ai.meeting-notes.") {
        let at = coll.find_one(copy_key(ev, id)).await?;
        return Ok(at.map(|d| (id, v, text(&d, "lead"), text(&d, "label"))));
    }
    let known = of_guests(records, &ev.org_id, &guests_of(v)).await?;
    if known.is_none() {
        // A meeting that is no longer about a lead, or with anybody the CRM knows, is no longer ours.
        coll.delete_one(copy_key(ev, id)).await?;
    }
    Ok(known.map(|(lead, label)| (id, v, lead, label)))
}

async fn meeting(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some((id, v, lead, label)) = about_lead(records, ev).await? else {
        return Ok(());
    };
    let coll = store::coll(&records.db, COPIES);
    let key = copy_key(ev, id);
    // An older event that arrives late changes nothing.
    let before = coll.find_one(key.clone()).await?;
    if before
        .as_ref()
        .is_some_and(|b| b.get_str("statusAt").unwrap_or_default() > ev.occurred_at.as_str())
    {
        return Ok(());
    }
    let mut set = doc! {
        "org": &ev.org_id, "meeting": id, "lead": lead, "label": label, "statusAt": &ev.occurred_at,
        "updatedAt": DateTime::now(), "guests": guests_of(v),
    };
    for (to, from) in [
        ("title", "title"),
        ("status", "status"),
        ("scheduledAt", "scheduledAt"),
        ("use", "use"),
        ("owner", "owner"),
        ("notesStatus", "notesStatus"),
    ] {
        if v.contains_key(from) {
            set.insert(to, clip(&vs(v, from), 200));
        }
    }
    if v.contains_key("failureReason") {
        set.insert("failure", clip(&vs(v, "failureReason"), 500));
    }
    let first = doc! { "reviewed": false, "notesRev": 0_i64, "kept": [] };
    coll.update_one(key, doc! { "$set": set, "$setOnInsert": first })
        .upsert(true)
        .await?;
    Ok(())
}

async fn reviewed(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some((id, v, lead, label)) = about_lead(records, ev).await? else {
        return Ok(());
    };
    let coll = store::coll(&records.db, COPIES);
    let key = copy_key(ev, id);
    let before = coll.find_one(key.clone()).await?;
    let notes = notes_of(v);
    let same = before
        .as_ref()
        .is_some_and(|b| store::to_json(b.get("notes")) == notes);
    let mut set = doc! {
        "org": &ev.org_id, "meeting": id, "lead": lead, "label": label, "reviewed": true,
        "reviewedBy": clip(&vs(v, "reviewedBy"), 200), "notesAt": &ev.occurred_at, "notes": store::to_bson(&notes)?,
        "notesStatus": "ready", "updatedAt": DateTime::now(),
    };
    let title = clip(ev.data["title"].as_str().unwrap_or_default(), 200);
    if !title.is_empty() {
        set.insert("title", title);
    }
    let first = doc! { "status": "completed", "scheduledAt": clip(&vs(v, "meetingAt"), 40), "use": "", "owner": "", "kept": [], "statusAt": "" };
    let mut update = doc! { "$set": set, "$setOnInsert": first };
    // Notes that were edited and reviewed again are new notes: they may be kept once more.
    update.insert("$inc", doc! { "notesRev": i64::from(!same) });
    coll.update_one(key, update).upsert(true).await?;
    Ok(())
}

async fn answered(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(v) = ev.data["values"].as_object() else {
        return Ok(());
    };
    let id = match vs(v, "requestId") {
        s if s.is_empty() => ev.data["id"].as_str().unwrap_or_default().to_owned(),
        s => s,
    };
    if id.is_empty() {
        return Ok(());
    }
    let asked = store::coll(&records.db, ASKED);
    let key = copy_key(ev, &id);
    let Some(req) = asked.find_one(key.clone()).await? else {
        return Ok(());
    };
    if req.get_str("status").unwrap_or_default() != "waiting" {
        return Ok(());
    }
    let meeting = vs(v, "meetingId");
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        let why = match clip(&vs(v, "error"), 500) {
            s if s.is_empty() => "The note taker could not take this meeting.".to_owned(),
            s => s,
        };
        let set = doc! { "status": "failed", "error": why, "answeredAt": DateTime::now() };
        asked.update_one(key, doc! { "$set": set }).await?;
        return Ok(());
    }
    asked
        .update_one(key, doc! { "$set": { "status": "accepted", "meeting": &meeting, "answeredAt": DateTime::now() } })
        .await?;
    if meeting.is_empty() {
        return Ok(());
    }
    // The meeting shows at once; the AI portal's own events fill in the rest.
    let s = |k: &str| req.get_str(k).unwrap_or_default().to_owned();
    let first = doc! {
        "org": &ev.org_id, "meeting": &meeting, "lead": s("lead"), "label": s("label"), "title": s("title"),
        "status": "scheduled", "scheduledAt": s("scheduledAt"), "use": s("use"), "owner": s("requestedBy"),
        "notesStatus": "none", "reviewed": false, "notesRev": 0_i64, "kept": [], "statusAt": "", "updatedAt": DateTime::now(),
    };
    store::coll(&records.db, COPIES)
        .update_one(copy_key(ev, &meeting), doc! { "$setOnInsert": first })
        .upsert(true)
        .await?;
    Ok(())
}

/// A lead that is gone takes its meetings and requests along.
pub async fn forget(records: &Records, org: &str, lead: &str) -> ApiResult<()> {
    for name in [COPIES, ASKED] {
        store::coll(&records.db, name)
            .delete_many(doc! { "org": org, "lead": lead })
            .await?;
    }
    Ok(())
}

/* ----------------------------------- reading ----------------------------------- */

/// The tab a status belongs to, as in the Note Taker.
pub fn bucket_of(status: &str) -> &'static str {
    match status {
        "joining" | "waiting-admission" | "recording" | "processing" => "live",
        "completed" => "completed",
        "failed" | "cancelled" => "failed",
        _ => "upcoming",
    }
}

fn iso(d: &Document, k: &str) -> String {
    d.get_datetime(k)
        .ok()
        .and_then(|t| t.try_to_rfc3339_string().ok())
        .unwrap_or_default()
}

fn text(d: &Document, k: &str) -> String {
    d.get_str(k).unwrap_or_default().to_owned()
}

/// Where a meeting opens in the AI portal.
fn open_url(org: &str, meeting: &str) -> String {
    format!(
        "{}/o/{org}/notetaker?meeting={meeting}",
        portal_engine::config::portal_url("ai")
    )
}

/// What of a meeting has been kept on the lead.
fn kept(d: &Document) -> Value {
    let rev = d.get_i64("notesRev").unwrap_or(0);
    let list: Vec<&Document> = d
        .get_array("kept")
        .into_iter()
        .flatten()
        .filter_map(|k| k.as_document())
        .collect();
    let note = list
        .iter()
        .find(|k| k.get_str("key").unwrap_or_default() == format!("note:{rev}"));
    let tasks: Vec<Value> = list
        .iter()
        .filter(|k| k.get_str("key").unwrap_or_default().starts_with("task:"))
        .map(|k| json!({ "key": text(k, "key").trim_start_matches("task:"), "reminder": text(k, "ref"), "by": text(k, "by") }))
        .collect();
    json!({
        "note": note.is_some(), "noteId": note.map(|k| text(k, "ref")), "noteBy": note.map(|k| text(k, "by")),
        "tasks": tasks, "everKept": !list.is_empty(),
    })
}

/// One meeting as the pages and tools read it. The notes only come with `with_notes`.
fn meeting_item(d: &Document, with_notes: bool) -> Value {
    let status = text(d, "status");
    let notes = store::to_json(d.get("notes"));
    let reviewed = d.get_bool("reviewed").unwrap_or(false);
    let id = text(d, "meeting");
    let mut item = json!({
        "kind": "meeting", "id": id, "meeting": id, "title": text(d, "title"), "status": status,
        "bucket": bucket_of(&status), "scheduledAt": text(d, "scheduledAt"), "use": text(d, "use"),
        "askedBy": text(d, "owner"), "lead": { "id": text(d, "lead"), "name": text(d, "label") },
        "notesStatus": text(d, "notesStatus"), "reviewed": reviewed, "reviewedBy": text(d, "reviewedBy"),
        "error": text(d, "failure"), "hasNotes": reviewed && !notes.is_null(), "kept": kept(d),
        "url": open_url(&text(d, "org"), &id), "updatedAt": iso(d, "updatedAt"),
    });
    if with_notes {
        item["notes"] = if reviewed { notes } else { Value::Null };
    }
    item
}

/// A request for a note taker that has no meeting yet: waiting for the answer, or refused.
fn request_item(d: &Document) -> Value {
    let status = text(d, "status");
    let at = iso(d, "at");
    let stale = status == "waiting"
        && d.get_datetime("at").is_ok_and(|t| {
            DateTime::now().timestamp_millis() - t.timestamp_millis() > STALE_MINUTES * 60_000
        });
    let id = text(d, "request");
    json!({
        "kind": "request", "id": id, "meeting": "", "title": text(d, "title"), "status": status,
        "bucket": if status == "failed" { "failed" } else { "upcoming" },
        "scheduledAt": text(d, "scheduledAt"), "use": text(d, "use"), "askedBy": text(d, "requestedBy"),
        "lead": { "id": text(d, "lead"), "name": text(d, "label") }, "notesStatus": "none", "reviewed": false, "reviewedBy": "",
        "error": text(d, "error"), "hasNotes": false, "kept": Value::Null, "url": "", "updatedAt": at, "requestedAt": at, "stale": stale,
    })
}

/// When an item is about: its start, else the time it was asked for.
pub(crate) fn when(item: &Value) -> String {
    match item["scheduledAt"].as_str().filter(|s| !s.is_empty()) {
        Some(s) => s.to_owned(),
        None => item["requestedAt"]
            .as_str()
            .or(item["updatedAt"].as_str())
            .unwrap_or_default()
            .to_owned(),
    }
}

/// The meetings of an organization (of one lead when given) and the requests still waiting or refused.
pub(crate) async fn gather(
    records: &Records,
    org: &str,
    lead: Option<&str>,
) -> ApiResult<Vec<Value>> {
    let mut by = doc! { "org": org };
    if let Some(l) = lead {
        by.insert("lead", l);
    } else {
        // A meeting with a contact who is no lead shows on the contact's page.
        by.insert("lead", doc! { "$ne": "" });
    }
    let copies: Vec<Document> = store::coll(&records.db, COPIES)
        .find(by.clone())
        .limit(MOST)
        .await?
        .try_collect()
        .await?;
    by.insert("status", doc! { "$in": ["waiting", "failed"] });
    let asked: Vec<Document> = store::coll(&records.db, ASKED)
        .find(by)
        .limit(MOST)
        .await?
        .try_collect()
        .await?;
    let mut items: Vec<Value> = copies.iter().map(|d| meeting_item(d, true)).collect();
    items.extend(asked.iter().map(request_item));
    Ok(items)
}

/// The meetings people with these addresses were invited to, without those of `but` (leads whose meetings are read
/// already).
pub(crate) async fn with_guests(
    records: &Records,
    org: &str,
    people: &[String],
    but: &[&str],
) -> ApiResult<Vec<Value>> {
    let by = doc! { "org": org, "guests": { "$in": people }, "lead": { "$nin": but } };
    let copies: Vec<Document> = store::coll(&records.db, COPIES)
        .find(by)
        .limit(MOST)
        .await?
        .try_collect()
        .await?;
    Ok(copies.iter().map(|d| meeting_item(d, true)).collect())
}

/// A lead's meetings, the latest first, with how many are in each tab.
pub async fn of_lead(records: &Records, org: &str, lead: &str) -> ApiResult<Value> {
    service::lead(records, org, lead).await?;
    let mut items = gather(records, org, Some(lead)).await?;
    items.sort_by_key(|i| std::cmp::Reverse(when(i)));
    let count = |b: &str| items.iter().filter(|i| i["bucket"] == b).count();
    let counts = json!({
        "total": items.len(), "upcoming": count("upcoming"), "live": count("live"),
        "completed": count("completed"), "failed": count("failed"),
        "toReview": items.iter().filter(|i| i["status"] == "completed" && i["reviewed"] == false).count(),
    });
    Ok(json!({ "items": items, "counts": counts }))
}

/// How many meetings and waiting or refused requests a lead has.
pub async fn count(records: &Records, org: &str, lead: &str) -> ApiResult<u64> {
    let by = doc! { "org": org, "lead": lead };
    let meetings = store::coll(&records.db, COPIES)
        .count_documents(by.clone())
        .await?;
    let asked = store::coll(&records.db, ASKED).count_documents(by).await?;
    Ok(meetings + asked)
}

/// Which meetings the Note Taker page lists. Every part may be left out.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Filter {
    /// upcoming (default), live, completed or failed (failed or cancelled).
    pub bucket: String,
    /// Words in the title, the lead's name or who asked.
    pub q: String,
    /// Only this lead's meetings.
    pub lead: String,
    /// all (default), reviewed, or pending (finished meetings whose notes nobody reviewed yet).
    pub notes: String,
    /// Only the meetings asked for by the signed-in person.
    pub mine: bool,
    /// Page, from 1.
    pub page: usize,
    /// 10, 25, 50 or 100 (default 25).
    pub page_size: usize,
}

fn passes(i: &Value, f: &Filter, me: &str) -> bool {
    let q = f.q.trim().to_lowercase();
    let hay = format!(
        "{} {} {}",
        i["title"].as_str().unwrap_or_default(),
        i["lead"]["name"].as_str().unwrap_or_default(),
        i["askedBy"].as_str().unwrap_or_default()
    )
    .to_lowercase();
    (q.is_empty() || hay.contains(&q))
        && (!f.mine
            || i["askedBy"]
                .as_str()
                .is_some_and(|a| a.eq_ignore_ascii_case(me)))
        && match f.notes.as_str() {
            "reviewed" => i["reviewed"] == true,
            "pending" => i["status"] == "completed" && i["reviewed"] == false,
            _ => true,
        }
}

/// Every meeting linked to a lead, in the Note Taker's four tabs, with the counts of the tabs.
pub async fn list(records: &Records, org: &str, f: &Filter, me: &str) -> ApiResult<Value> {
    if !f.lead.is_empty() {
        service::lead(records, org, &f.lead).await?;
    }
    let lead = Some(f.lead.as_str()).filter(|l| !l.is_empty());
    let all: Vec<Value> = gather(records, org, lead)
        .await?
        .into_iter()
        .filter(|i| passes(i, f, me))
        .collect();
    let bucket = match f.bucket.as_str() {
        b @ ("live" | "completed" | "failed") => b,
        _ => "upcoming",
    };
    let count = |b: &str| all.iter().filter(|i| i["bucket"] == b).count();
    let counts = json!({
        "upcoming": count("upcoming"), "live": count("live"), "completed": count("completed"), "failed": count("failed"),
    });
    let mut items: Vec<Value> = all.into_iter().filter(|i| i["bucket"] == bucket).collect();
    // What is still to come goes soonest first, the rest latest first.
    items.sort_by_key(when);
    if bucket != "upcoming" {
        items.reverse();
    }
    let total = items.len();
    let size = if PAGE_SIZES.contains(&f.page_size) {
        f.page_size
    } else {
        25
    };
    let page = f.page.max(1);
    let items: Vec<Value> = items
        .into_iter()
        .skip((page - 1) * size)
        .take(size)
        .collect();
    Ok(json!({ "items": items, "total": total, "page": page, "pageSize": size, "counts": counts }))
}

/// One meeting with its notes, and the lead it is about.
pub async fn get(records: &Records, org: &str, meeting: &str) -> ApiResult<Value> {
    let d = find(records, org, meeting).await?;
    Ok(meeting_item(&d, true))
}

async fn find(records: &Records, org: &str, meeting: &str) -> ApiResult<Document> {
    store::coll(&records.db, COPIES)
        .find_one(doc! { "_id": format!("{org}:{meeting}"), "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("That meeting is not on any lead."))
}

/* ------------------------------ asking for a note taker ------------------------------ */

/// What a person gives to send a note taker to a meeting.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct NoteTaker {
    /// What to call the meeting (default: "Call with <lead>"), at most 200 characters.
    pub title: String,
    /// The Google Meet link, like https://meet.google.com/abc-defg-hij.
    pub meet_url: String,
    /// When the meeting starts (ISO 8601 with a time zone); empty: join now.
    pub scheduled_at: String,
    /// auto, mixed, hi or en; empty: the organization's own.
    pub language: String,
    /// general, sales (default), standup, interview or support.
    #[serde(rename = "use")]
    pub kind: String,
    /// True when everyone in the meeting was told that it is recorded.
    pub consent: bool,
}

/// A Google Meet address as a person pasted it, as `https://meet.google.com/abc-defg-hij`.
pub fn meet_link(raw: &str) -> Option<String> {
    let rest = raw.trim().strip_prefix("https://meet.google.com/")?;
    let code = rest.split(['?', '#', '/']).next().unwrap_or_default();
    let parts: Vec<&str> = code.split('-').collect();
    let shape = [3, 4, 3];
    let ok = parts.len() == 3
        && parts
            .iter()
            .zip(shape)
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_lowercase()));
    ok.then(|| format!("https://meet.google.com/{code}"))
}

/// Asks the AI portal for a note taker at a lead's meeting. The answer comes back as an event; until it does the
/// request shows as waiting.
pub async fn send(
    records: &Records,
    org: &str,
    lead: &str,
    input: &NoteTaker,
    by: &str,
) -> ApiResult<Value> {
    let record = service::lead(records, org, lead).await?;
    let name = crate::rules::text(&record.values, "name").unwrap_or_else(|| "lead".into());
    let mut errors = BTreeMap::new();
    let meet = meet_link(&input.meet_url);
    if meet.is_none() {
        errors.insert(
            "meetUrl".to_owned(),
            "Paste the Google Meet link, like https://meet.google.com/abc-defg-hij.".to_owned(),
        );
    }
    if !input.consent {
        errors.insert(
            "consent".to_owned(),
            "Tick this once everyone in the meeting knows it is recorded.".to_owned(),
        );
    }
    let kind = match input.kind.trim() {
        "" => "sales",
        k if USES.contains(&k) => k,
        _ => {
            errors.insert(
                "use".to_owned(),
                "Pick a kind of meeting from the list.".to_owned(),
            );
            "sales"
        }
    };
    let language = input.language.trim();
    if !language.is_empty() && !LANGUAGES.contains(&language) {
        errors.insert(
            "language".to_owned(),
            "Pick a language from the list.".to_owned(),
        );
    }
    let title = match clip(&input.title, 201) {
        t if t.chars().count() > 200 => {
            errors.insert(
                "title".to_owned(),
                "Keep the title under 200 characters.".to_owned(),
            );
            t
        }
        t if t.is_empty() => format!("Call with {name}"),
        t => t,
    };
    let at = match input.scheduled_at.trim() {
        "" => String::new(),
        t => reminders::stored_time(t, false).unwrap_or_else(|| {
            errors.insert(
                "scheduledAt".to_owned(),
                "Use a date and time, or leave it empty to join now.".to_owned(),
            );
            String::new()
        }),
    };
    if !errors.is_empty() {
        return Err(service::invalid(errors));
    }
    let meet = meet.unwrap_or_default();
    let asked = store::coll(&records.db, ASKED);
    // The same meeting asked for twice in a row is one request.
    let twice = doc! { "org": org, "lead": lead, "meetUrl": &meet, "status": "waiting" };
    if asked.find_one(twice).await?.is_some() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "A note taker was already asked for this meeting. Wait for its answer.",
        ));
    }
    if !records.events {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "The note taker is not reachable here: this portal runs without events.",
        ));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    asked
        .insert_one(doc! {
            "_id": format!("{org}:{id}"), "org": org, "request": &id, "lead": lead, "label": clip(&name, 200),
            "title": &title, "meetUrl": &meet, "scheduledAt": &at, "use": kind, "requestedBy": by,
            "status": "waiting", "at": DateTime::now(),
        })
        .await?;
    let mut values = json!({
        "title": title, "meetUrl": meet, "scheduledAt": at, "use": kind, "consent": true, "requestedBy": by,
        "link": { "portal": "crm", "module": "leads", "id": lead, "label": clip(&name, 200) },
    });
    if !language.is_empty() {
        values["language"] = json!(language);
    }
    let data = json!({ "id": id, "title": title, "values": values, "changed": [], "source": null });
    let ev = Envelope::new(REQUEST, "crm", org, by, 0, data);
    store::coll(&records.db, OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    let row = asked
        .find_one(doc! { "_id": format!("{org}:{id}") })
        .await?
        .unwrap_or_default();
    Ok(request_item(&row))
}

/// Takes an unanswered or refused request off the lead's list.
pub async fn dismiss(records: &Records, org: &str, request: &str) -> ApiResult<Value> {
    let key = doc! { "_id": format!("{org}:{request}"), "org": org };
    let asked = store::coll(&records.db, ASKED);
    let Some(row) = asked.find_one(key.clone()).await? else {
        return Err(ApiError::not_found("That request is gone already."));
    };
    let item = request_item(&row);
    if item["status"] == "waiting" && item["stale"] != true || item["status"] == "accepted" {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This request is still waiting for the note taker's answer.",
        ));
    }
    asked.delete_one(key).await?;
    Ok(json!({ "ok": true, "id": request }))
}

/* ------------------------------ keeping what was said ------------------------------ */

/// A task made from an action item.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Task {
    /// The action item's text, exactly as the notes have it.
    pub text: String,
    /// When it is due (ISO 8601 or YYYY-MM-DD); empty: the date the notes name, when they name one.
    pub due_at: Option<String>,
    /// The teammate it is for (an email of the staff directory).
    pub assigned_to: Option<String>,
}

/// What a person chooses to keep of reviewed notes.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Keep {
    /// Save the notes as a manual log on the lead.
    pub note: bool,
    /// Action items to make reminders of.
    pub tasks: Vec<Task>,
}

fn same_text(a: &str) -> String {
    a.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn esc(s: &str) -> String {
    ammonia::clean_text(s)
}

fn list_html(title: &str, lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let li: String = lines
        .iter()
        .map(|l| format!("<li>{}</li>", esc(l)))
        .collect();
    format!("<h3>{}</h3><ul>{li}</ul>", esc(title))
}

/// The notes as the rich text of a manual log.
fn note_html(title: &str, when: &str, by: &str, n: &Value) -> String {
    let lines = |k: &str| -> Vec<String> {
        n[k].as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let items: Vec<String> = n["actionItems"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| {
            let extra: Vec<&str> = ["owner", "due"]
                .iter()
                .filter_map(|k| i[*k].as_str().filter(|s| !s.is_empty()))
                .collect();
            let text = i["text"].as_str().unwrap_or_default();
            if extra.is_empty() {
                text.to_owned()
            } else {
                format!("{text} ({})", extra.join(", "))
            }
        })
        .collect();
    let summary = n["summary"].as_str().unwrap_or_default();
    let mut html = format!("<h3>{}</h3>", esc(&format!("Meeting notes: {title}")));
    if !summary.is_empty() {
        html += &format!("<p>{}</p>", esc(summary));
    }
    html += &list_html("Decisions", &lines("decisions"));
    html += &list_html("Action items", &items);
    html += &list_html("Follow-ups", &lines("followUps"));
    html += &list_html("Blockers", &lines("blockers"));
    let from = [
        (!when.is_empty()).then(|| format!("Meeting on {}", when.get(..10).unwrap_or(when))),
        (!by.is_empty()).then(|| format!("notes reviewed by {by}")),
    ];
    let from: Vec<String> = from.into_iter().flatten().collect();
    if !from.is_empty() {
        html += &format!("<p>{}</p>", esc(&from.join(", ")));
    }
    html
}

fn push(out: &mut Value, list: &str, item: Value) {
    if let Some(a) = out[list].as_array_mut() {
        a.push(item);
    }
}

/// Makes the claim on one thing to keep: false when it was kept already, so that it is kept only once.
async fn claim(
    records: &Records,
    org: &str,
    meeting: &str,
    key: &str,
    by: &str,
) -> ApiResult<bool> {
    let which = doc! { "_id": format!("{org}:{meeting}"), "kept.key": { "$ne": key } };
    let entry = doc! { "key": key, "by": by, "at": DateTime::now(), "ref": "" };
    let done = store::coll(&records.db, COPIES)
        .update_one(which, doc! { "$push": { "kept": entry } })
        .await?;
    Ok(done.matched_count == 1)
}

async fn settle(records: &Records, org: &str, meeting: &str, key: &str, id: &str) -> ApiResult<()> {
    let which = doc! { "_id": format!("{org}:{meeting}"), "kept.key": key };
    store::coll(&records.db, COPIES)
        .update_one(which, doc! { "$set": { "kept.$.ref": id } })
        .await?;
    Ok(())
}

async fn release(records: &Records, org: &str, meeting: &str, key: &str) -> ApiResult<()> {
    let which = doc! { "_id": format!("{org}:{meeting}") };
    store::coll(&records.db, COPIES)
        .update_one(which, doc! { "$pull": { "kept": { "key": key } } })
        .await?;
    Ok(())
}

/// The due time of a task: what the person gave, else the date the notes name.
fn due_of(task: &Task, said: &str) -> Option<String> {
    let given = task
        .due_at
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty());
    reminders::stored_time(given.unwrap_or(said.trim()), false)
}

/// Keeps what a person chose of a meeting's reviewed notes on its lead: a manual log, and a reminder for each action
/// item picked. Each is kept once: the notes again only after they were reviewed again, an action item only once.
pub async fn keep(
    records: &Records,
    org: &str,
    lead: &str,
    meeting: &str,
    input: &Keep,
    who: &Author,
) -> ApiResult<Value> {
    service::lead(records, org, lead).await?;
    let d = find(records, org, meeting).await?;
    if d.get_str("lead").unwrap_or_default() != lead {
        return Err(ApiError::not_found("That meeting is not on this lead."));
    }
    if !d.get_bool("reviewed").unwrap_or(false) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "The notes are not reviewed yet. Review them in the Note Taker first.",
        ));
    }
    if !input.note && input.tasks.is_empty() {
        return Err(field_error(
            "keep",
            "Pick what to keep: the notes, or at least one action item.",
        ));
    }
    let notes = store::to_json(d.get("notes"));
    let items: Vec<&Value> = notes["actionItems"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let mut errors = BTreeMap::new();
    let mut tasks: Vec<(&Task, &Value, String)> = Vec::new();
    for t in &input.tasks {
        let Some(item) = items
            .iter()
            .copied()
            .find(|i| same_text(i["text"].as_str().unwrap_or_default()) == same_text(&t.text))
        else {
            errors.insert(
                "tasks".to_owned(),
                format!(
                    "\"{}\" is not an action item of these notes.",
                    clip(&t.text, 80)
                ),
            );
            continue;
        };
        let Some(due) = due_of(t, item["due"].as_str().unwrap_or_default()) else {
            errors.insert(
                "tasks".to_owned(),
                format!("Pick a due date for \"{}\".", clip(&t.text, 80)),
            );
            continue;
        };
        if !tasks.iter().any(|(_, i, _)| {
            same_text(i["text"].as_str().unwrap_or_default())
                == same_text(item["text"].as_str().unwrap_or_default())
        }) {
            tasks.push((t, item, due));
        }
    }
    if !errors.is_empty() {
        return Err(service::invalid(errors));
    }
    let title = text(&d, "title");
    let mut out = json!({ "note": null, "tasks": [], "already": [] });
    if input.note {
        let key = format!("note:{}", d.get_i64("notesRev").unwrap_or(0));
        if claim(records, org, meeting, &key, &who.email).await? {
            let body = NoteInput {
                summary: clip(&format!("Meeting notes: {title}"), notes::SUMMARY_MAX),
                body_html: note_html(
                    &title,
                    &text(&d, "scheduledAt"),
                    &text(&d, "reviewedBy"),
                    &notes,
                ),
                body_text: String::new(),
            };
            match notes::create(records, org, lead, &body, who).await {
                Ok(n) => {
                    settle(
                        records,
                        org,
                        meeting,
                        &key,
                        n["id"].as_str().unwrap_or_default(),
                    )
                    .await?;
                    out["note"] = json!({ "id": n["id"] });
                }
                Err(e) => {
                    release(records, org, meeting, &key).await?;
                    return Err(e);
                }
            }
        } else {
            push(&mut out, "already", json!("note"));
        }
    }
    for (task, item, due) in tasks {
        let text_of = item["text"].as_str().unwrap_or_default();
        let key = format!("task:{}", clip(&same_text(text_of), 120));
        if !claim(records, org, meeting, &key, &who.email).await? {
            push(&mut out, "already", json!(text_of));
            continue;
        }
        let said: Vec<String> = [("Owner", "owner"), ("Due", "due")]
            .iter()
            .filter_map(|(l, k)| {
                item[*k]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("{l} said in the meeting: {s}"))
            })
            .collect();
        let reminder = ReminderInput {
            title: Some(clip(text_of, 200)),
            due_at: Some(due),
            notes: Some(clip(
                &format!("From the meeting \"{title}\". {}", said.join(". ")),
                2000,
            )),
            lead: Some(lead.to_owned()),
            assigned_to: task.assigned_to.clone(),
            status: None,
        };
        match reminders::create(records, org, &reminder, &who.email).await {
            Ok(r) => {
                let id = r["id"].as_str().unwrap_or_default().to_owned();
                settle(records, org, meeting, &key, &id).await?;
                push(
                    &mut out,
                    "tasks",
                    json!({ "text": text_of, "reminder": id }),
                );
            }
            Err(e) => {
                release(records, org, meeting, &key).await?;
                return Err(e);
            }
        }
    }
    let nothing = out["note"].is_null() && out["tasks"].as_array().is_some_and(Vec::is_empty);
    if nothing {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This is already saved on the lead.",
        ));
    }
    out["meeting"] = get(records, org, meeting).await?;
    Ok(out)
}
