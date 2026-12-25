//! Meetings a note taker joined for the team: an incident's post-mortem, a release review, a talk about an issue, or a
//! team meeting about nothing in particular. The Note Taker is the AI portal's. This portal keeps its own copy of what
//! that portal says about the meetings linked to Tech (`tech_meetings`) and of the note takers the team asked for
//! (`tech_meeting_requests`); it never reads the AI portal's data, and a link opens the whole meeting there.
//!
//! Every member of the portal reads every one of these meetings: they are the team's. Action items are ticked by any
//! member, and one can become an issue.

use crate::clock::{format, now_ms, parse, text};
use crate::routes::{clash, field_error, live_record};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc, oid::ObjectId};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// What the AI portal says about meetings, and the answer to a question of ours.
pub const HEARD: [&str; 5] = [
    "ai.meetings.created",
    "ai.meetings.updated",
    "ai.meetings.deleted",
    "ai.meeting-notes.created",
    "ai.meeting-requests.answered",
];
const ASKED: &str = "tech.meeting-requests.created";
const MEETINGS: &str = "tech_meetings";
const REQUESTS: &str = "tech_meeting_requests";
/// The records a meeting can be about, with the field that names each.
const ABOUT: [(&str, &str); 3] = [
    ("incidents", "title"),
    ("releases", "release"),
    ("issues", "title"),
];
/// Meetings that are about no record carry this as their module, and the request's id as their id.
const TEAM: &str = "meetings";
const KINDS: [&str; 5] = ["general", "sales", "standup", "interview", "support"];
const SHOWN: i64 = 300;
const TITLE_MAX: usize = 120;
const LATE_MS: i64 = 5 * 60_000;
const MISSING: &str = "Meeting not found";
/// Marks an item whose issue is being made, so that two quick clicks make one.
const MAKING: &str = "making";

/// What a meeting is about: a record of this portal, or itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Link {
    portal: String,
    module: String,
    id: String,
    label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Action {
    text: String,
    owner: String,
    due: String,
    done: bool,
    ticked_by: String,
    ticked_at: String,
    /// The id of the issue made from it.
    issue: String,
}

/// The reviewed notes, as the Note Taker's event words them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Notes {
    summary: String,
    decisions: Vec<String>,
    action_items: Vec<Action>,
    follow_ups: Vec<String>,
    blockers: Vec<String>,
    reviewed_by: String,
    meeting_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Meeting {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    id: String,
    title: String,
    status: String,
    starts: String,
    kind: String,
    owner: String,
    about: Link,
    notes: Option<Notes>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Ask {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    id: String,
    by: String,
    title: String,
    meet_url: String,
    starts: String,
    language: String,
    kind: String,
    about: Link,
    /// sent (no answer yet), booked or refused.
    state: String,
    error: String,
    meeting: String,
    at: i64,
}

fn meetings(records: &Records) -> Collection<Meeting> {
    records.db.collection(MEETINGS)
}

fn asks(records: &Records) -> Collection<Ask> {
    records.db.collection(REQUESTS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let by_about = doc! { "orgId": 1, "about.module": 1, "about.id": 1 };
    let by_time = doc! { "orgId": 1, "starts": -1 };
    let mine = doc! { "orgId": 1, "by": 1, "at": -1 };
    let kept = db.collection::<Document>(MEETINGS);
    for keys in [by_about, by_time] {
        kept.create_index(IndexModel::builder().keys(keys).build())
            .await?;
    }
    let asked = db.collection::<Document>(REQUESTS);
    asked
        .create_index(IndexModel::builder().keys(mine).build())
        .await?;
    Ok(())
}

fn key(org: &str, id: &str) -> String {
    format!("{org}|{id}")
}

fn to_bson<T: Serialize>(one: &T) -> ApiResult<Bson> {
    mongodb::bson::to_bson(one).map_err(|e| ApiError::internal(&e))
}

fn link_in(values: &Map<String, Value>) -> Link {
    let said = values.get("link").cloned().unwrap_or_default();
    serde_json::from_value(said).unwrap_or_default()
}

fn is_ours(l: &Link) -> bool {
    l.portal == "tech" && !l.module.is_empty() && !l.id.is_empty()
}

// ---- what the AI portal tells us -------------------------------------------------------------------------------

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let values = ev.data["values"].as_object().cloned().unwrap_or_default();
    let one = doc! { "_id": key(&ev.org_id, id) };
    match ev.kind.as_str() {
        "ai.meetings.deleted" => {
            meetings(records).delete_one(one).await?;
        }
        "ai.meeting-notes.created" => notes_came(records, ev, one, &values).await?,
        "ai.meeting-requests.answered" => answer_came(records, ev, &values).await?,
        _ => meeting_came(records, ev, one, &values).await?,
    }
    Ok(())
}

async fn meeting_came(
    records: &Records,
    ev: &Envelope,
    one: Document,
    values: &Map<String, Value>,
) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let about = Link {
        portal: text(values, "linkedPortal").unwrap_or_default(),
        module: text(values, "linkedModule").unwrap_or_default(),
        id: text(values, "linkedId").unwrap_or_default(),
        label: text(values, "linkedLabel").unwrap_or_default(),
    };
    if id.is_empty() || !is_ours(&about) {
        meetings(records).delete_one(one).await?;
        return Ok(());
    }
    let mut now = doc! { "about": to_bson(&about)?, "heardAt": now_ms() };
    let names = [
        ("title", "title"),
        ("status", "status"),
        ("starts", "scheduledAt"),
        ("kind", "use"),
    ];
    for (mine, theirs) in names {
        if let Some(t) = text(values, theirs) {
            now.insert(mine, t);
        }
    }
    if let Some(owner) = text(values, "owner") {
        now.insert("owner", owner.to_lowercase());
    }
    let new = doc! { "orgId": &ev.org_id, "id": id, "notes": Bson::Null };
    let change = doc! { "$set": now, "$setOnInsert": new };
    meetings(records)
        .update_one(one, change)
        .upsert(true)
        .await?;
    Ok(())
}

/// A tick or an issue made from an item stays through a new version of the notes: items are the same when they say the same.
fn keep_marks(mut now: Notes, before: &[Action]) -> Notes {
    for item in &mut now.action_items {
        let same = before.iter().find(|b| b.text == item.text);
        if let Some(b) = same.filter(|b| b.done || !b.issue.is_empty()) {
            item.done |= b.done;
            item.ticked_by.clone_from(&b.ticked_by);
            item.ticked_at.clone_from(&b.ticked_at);
            item.issue.clone_from(&b.issue);
        }
    }
    now.action_items.retain(|i| !i.text.trim().is_empty());
    now
}

async fn notes_came(
    records: &Records,
    ev: &Envelope,
    one: Document,
    values: &Map<String, Value>,
) -> ApiResult<()> {
    let about = link_in(values);
    let id = ev.data["id"].as_str().unwrap_or_default();
    if id.is_empty() || !is_ours(&about) {
        return Ok(());
    }
    let said: Notes = serde_json::from_value(Value::Object(values.clone())).unwrap_or_default();
    let before = meetings(records).find_one(one.clone()).await?;
    let old = before.and_then(|m| m.notes).unwrap_or_default();
    let notes = keep_marks(said, &old.action_items);
    let mut now =
        doc! { "notes": to_bson(&notes)?, "about": to_bson(&about)?, "heardAt": now_ms() };
    if let Some(title) = ev.data["title"].as_str().filter(|t| !t.is_empty()) {
        now.insert("title", title);
    }
    let owner = notes.reviewed_by.to_lowercase();
    let new = doc! { "orgId": &ev.org_id, "id": id, "status": "completed", "kind": "general", "owner": owner };
    let change = doc! { "$set": now, "$setOnInsert": new };
    meetings(records)
        .update_one(one, change)
        .upsert(true)
        .await?;
    Ok(())
}

async fn answer_came(
    records: &Records,
    ev: &Envelope,
    values: &Map<String, Value>,
) -> ApiResult<()> {
    let asked = text(values, "requestId").or_else(|| ev.data["id"].as_str().map(str::to_owned));
    let ok = values.get("ok").and_then(Value::as_bool) == Some(true);
    let why = text(values, "error").unwrap_or_else(|| "The note taker could not be booked.".into());
    let now = doc! {
        "state": if ok { "booked" } else { "refused" }, "error": if ok { String::new() } else { why },
        "meeting": text(values, "meetingId").unwrap_or_default(),
    };
    let open = doc! { "_id": key(&ev.org_id, &asked.unwrap_or_default()), "state": "sent" };
    asks(records).update_one(open, doc! { "$set": now }).await?;
    Ok(())
}

// ---- reading -----------------------------------------------------------------------------------------------------

fn whole_meeting(org: &str, id: &str) -> String {
    let section = format!("notetaker?meeting={id}");
    format!("{}/o/{org}/{section}", portal_url("ai"))
}

fn open_items(m: &Meeting) -> usize {
    let items = m.notes.iter().flat_map(|n| &n.action_items);
    items.filter(|i| !i.done).count()
}

fn row(m: &Meeting) -> Value {
    json!({
        "id": m.id, "title": m.title, "status": m.status, "startsAt": m.starts, "use": m.kind, "by": m.owner,
        "about": { "module": m.about.module, "id": m.about.id, "label": m.about.label },
        "hasNotes": m.notes.is_some(), "openItems": open_items(m), "url": whole_meeting(&m.org_id, &m.id),
    })
}

fn ask_row(a: &Ask) -> Value {
    let url = (!a.meeting.is_empty()).then(|| whole_meeting(&a.org_id, &a.meeting));
    json!({
        "id": a.id, "title": a.title, "startsAt": a.starts, "use": a.kind, "state": a.state, "error": a.error,
        "by": a.by, "at": format(a.at), "label": a.about.label, "url": url,
    })
}

fn page_of(m: &Meeting) -> Value {
    let notes = m.notes.as_ref().map(|n| {
        let items: Vec<Value> = n.action_items.iter().enumerate().map(|(index, a)| {
            json!({
                "index": index, "text": a.text, "owner": a.owner, "due": a.due, "done": a.done,
                "tickedBy": a.ticked_by, "issue": (a.issue != MAKING && !a.issue.is_empty()).then_some(&a.issue),
            })
        }).collect();
        json!({
            "summary": n.summary, "decisions": n.decisions, "actionItems": items, "followUps": n.follow_ups,
            "blockers": n.blockers, "reviewedBy": n.reviewed_by,
        })
    });
    json!({ "meeting": row(m), "notes": notes })
}

/// The team's meetings, newest first, and the last note takers anyone asked for. `about` is `module:id`.
pub async fn list(records: &Records, org: &str, about: Option<&str>) -> ApiResult<Value> {
    let mut find = doc! { "orgId": org };
    if let Some((module, id)) = about.and_then(|a| a.split_once(':')) {
        find.insert("about.module", module);
        find.insert("about.id", id);
    }
    let (kept, asked) = (meetings(records), asks(records));
    let shown = kept.find(find).sort(doc! { "starts": -1 });
    let all: Vec<Meeting> = shown.limit(SHOWN).await?.try_collect().await?;
    let recent = asked.find(doc! { "orgId": org }).sort(doc! { "at": -1 });
    let mut sent: Vec<Ask> = recent.limit(40).await?.try_collect().await?;
    if let Some((module, id)) = about.and_then(|a| a.split_once(':')) {
        sent.retain(|a| a.about.module == module && a.about.id == id);
    }
    let open: usize = all.iter().map(open_items).sum();
    Ok(json!({
        "items": all.iter().map(row).collect::<Vec<_>>(), "requests": sent.iter().map(ask_row).collect::<Vec<_>>(),
        "openItems": open,
    }))
}

async fn find(records: &Records, org: &str, id: &str) -> ApiResult<Meeting> {
    let one = doc! { "_id": key(org, id) };
    let found = meetings(records).find_one(one).await?;
    found.ok_or_else(|| ApiError::not_found(MISSING))
}

pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    Ok(page_of(&find(records, org, id).await?))
}

fn item_of(m: &Meeting, index: usize) -> ApiResult<&Action> {
    let found = m.notes.as_ref().and_then(|n| n.action_items.get(index));
    found.ok_or_else(|| ApiError::not_found("Action item not found"))
}

/// Ticks an action item or takes the tick back.
pub async fn tick(
    records: &Records,
    org: &str,
    id: &str,
    index: usize,
    done: bool,
    by: &str,
) -> ApiResult<Value> {
    let m = find(records, org, id).await?;
    let item = item_of(&m, index)?;
    let at = |field: &str| format!("notes.actionItems.{index}.{field}");
    let (who, when) = if done {
        (by.to_lowercase(), format(now_ms()))
    } else {
        Default::default()
    };
    let now = doc! { at("done"): done, at("tickedBy"): who, at("tickedAt"): when };
    let same = doc! { "_id": &m.key, at("text"): &item.text };
    let hit = meetings(records)
        .update_one(same, doc! { "$set": now })
        .await?;
    if hit.matched_count == 0 {
        return Err(clash(
            "The notes changed a moment ago. Reload them and try again.",
        ));
    }
    page(records, org, id).await
}

/// Makes an issue of an action item, once. The issue is the team's: the person who made it reports it.
pub async fn make_issue(
    records: &Records,
    org: &str,
    id: &str,
    index: usize,
    by: &str,
) -> ApiResult<Value> {
    let m = find(records, org, id).await?;
    let item = item_of(&m, index)?.clone();
    let field = format!("notes.actionItems.{index}.issue");
    let claim = doc! { "_id": &m.key, &field: "", "notes.actionItems": { "$elemMatch": { "text": &item.text } } };
    let taken = meetings(records)
        .update_one(claim, doc! { "$set": { &field: MAKING } })
        .await?;
    if taken.matched_count == 0 {
        return Err(clash("An issue was made from this action item already."));
    }
    let given = [("Given to", &item.owner), ("Due", &item.due)];
    let mut words = format!("From the meeting \"{}\".", m.title);
    for (what, who) in given.iter().filter(|(_, v)| !v.is_empty()) {
        words.push_str(&format!("\n{what}: {who}"));
    }
    let values = json!({
        "title": item.text.chars().take(TITLE_MAX).collect::<String>(), "type": "task", "priority": "medium", "status": "to-do",
        "reportedBy": by, "description": words,
    });
    let values = values.as_object().cloned().unwrap_or_default();
    let made = records
        .create(org, "issues", &values, None, &Actor::person(by))
        .await;
    let put = |v: &str| doc! { "$set": { &field: v } };
    let one = doc! { "_id": &m.key };
    match made {
        Ok(issue) => {
            meetings(records).update_one(one, put(&issue.id)).await?;
            let mut out = page(records, org, id).await?;
            out["issue"] = json!(issue.id);
            Ok(out)
        }
        Err(e) => {
            meetings(records).update_one(one, put("")).await?;
            Err(e)
        }
    }
}

// ---- sending a note taker ---------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SendInput {
    pub title: Option<String>,
    pub meet_url: Option<String>,
    pub scheduled_at: Option<String>,
    pub language: Option<String>,
    #[serde(rename = "use")]
    pub kind: Option<String>,
    pub consent: Option<bool>,
    /// An incident, release or issue the meeting is about: `{ module, id }`.
    pub about: Option<AboutInput>,
}

#[derive(Debug, Deserialize)]
pub struct AboutInput {
    pub module: String,
    pub id: String,
}

/// `https://meet.google.com/abc-defg-hij` and nothing else (what follows a `?` is dropped).
fn meet_link(given: &str) -> Option<String> {
    let rest = given.trim().strip_prefix("https://meet.google.com/")?;
    let code = rest.split(['?', '#']).next().unwrap_or_default();
    let lengths: Vec<usize> = code.split('-').map(str::len).collect();
    let letters = code.chars().all(|c| c.is_ascii_lowercase() || c == '-');
    (lengths == [3, 4, 3] && letters).then(|| format!("https://meet.google.com/{code}"))
}

fn say(wrong: &mut FieldErrors, field: &str, message: &str) {
    wrong
        .entry(field.to_owned())
        .or_insert_with(|| message.to_owned());
}

/// The time as RFC 3339 in UTC, or `""` for now; an error when it is not a time or has passed.
fn start_of(given: Option<&String>) -> Result<String, &'static str> {
    let Some(at) = given.map(|g| g.trim()).filter(|g| !g.is_empty()) else {
        return Ok(String::new());
    };
    match parse(at) {
        None => Err("Choose a day and a time"),
        Some(ms) if ms < now_ms() - LATE_MS => Err("Choose a time that has not passed"),
        Some(ms) => Ok(format(ms)),
    }
}

/// Asks the Note Taker to join a meeting. Its answer comes later, as an event.
pub async fn send(records: &Records, org: &str, input: &SendInput, by: &str) -> ApiResult<Value> {
    let mut wrong = FieldErrors::new();
    let title = input.title.as_deref().map(str::trim).unwrap_or_default();
    if title.is_empty() || title.chars().count() > TITLE_MAX {
        say(
            &mut wrong,
            "title",
            "Give the meeting a name of at most 120 characters",
        );
    }
    let meet_url = input.meet_url.as_deref().and_then(meet_link);
    if meet_url.is_none() {
        say(
            &mut wrong,
            "meetUrl",
            "Use a Google Meet link, like https://meet.google.com/abc-defg-hij",
        );
    }
    let starts = start_of(input.scheduled_at.as_ref()).unwrap_or_else(|why| {
        say(&mut wrong, "scheduledAt", why);
        String::new()
    });
    let kind = input.kind.as_deref().unwrap_or("general");
    if !KINDS.contains(&kind) {
        say(&mut wrong, "use", "Choose what kind of meeting it is");
    }
    let language = input.language.as_deref().map(str::trim).unwrap_or_default();
    if language.chars().count() > 10 {
        say(&mut wrong, "language", "Choose a language from the list");
    }
    if input.consent != Some(true) {
        say(
            &mut wrong,
            "consent",
            "Say that everyone in the meeting was told it is recorded",
        );
    }
    let about = match &input.about {
        Some(a) => Some(subject(records, org, a).await.map_err(|e| {
            say(&mut wrong, "about", &e.message);
        })),
        None => None,
    };
    if !wrong.is_empty() {
        return Err(ApiError::invalid(wrong));
    }
    let meet_url = meet_url.unwrap_or_default();
    let duplicate = doc! { "orgId": org, "meetUrl": &meet_url, "starts": &starts, "state": { "$ne": "refused" } };
    if asks(records).find_one(duplicate).await?.is_some() {
        return Err(clash("A note taker was sent to this meeting already."));
    }
    let id = ObjectId::new().to_hex();
    let about = about.and_then(Result::ok).unwrap_or_else(|| Link {
        portal: "tech".into(),
        module: TEAM.into(),
        id: id.clone(),
        label: title.into(),
    });
    let made = Ask {
        key: key(org, &id),
        org_id: org.into(),
        id: id.clone(),
        by: by.to_lowercase(),
        title: title.into(),
        meet_url: meet_url.clone(),
        starts: starts.clone(),
        language: language.into(),
        kind: kind.into(),
        about: about.clone(),
        state: "sent".into(),
        at: now_ms(),
        ..Ask::default()
    };
    asks(records).insert_one(&made).await?;
    let empty = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
    let values = json!({
        "title": title, "meetUrl": meet_url, "scheduledAt": empty(&starts), "language": empty(language), "use": kind,
        "consent": true, "requestedBy": by.to_lowercase(), "link": about,
    });
    let data = json!({ "id": id, "title": title, "values": values, "changed": [], "source": format!("tech.meeting-requests:{id}") });
    if records.events {
        let told = Envelope::new(ASKED, "tech", org, by, 0, data);
        let outbox = records.db.collection::<Document>(OUTBOX);
        outbox.insert_one(told.outbox_doc()).await?;
        records.outbox_ready.notify_one();
    }
    Ok(ask_row(&made))
}

/// The record a meeting is about, named as the portal names it.
async fn subject(records: &Records, org: &str, about: &AboutInput) -> ApiResult<Link> {
    let Some((module, name)) = ABOUT.iter().find(|(m, _)| *m == about.module) else {
        return Err(field_error(
            "about",
            "Choose an incident, a release or an issue",
        ));
    };
    let found = live_record(records, org, module, &about.id, "That record was not found").await?;
    Ok(Link {
        portal: "tech".into(),
        module: (*module).into(),
        id: found.id,
        label: text(&found.values, name).unwrap_or_default(),
    })
}
