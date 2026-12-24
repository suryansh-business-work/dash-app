//! Meetings a note taker joined for a person: sending one, the notes that come back, and the action items a person
//! ticks. The Note Taker lives in the AI portal; this portal keeps its own copy of what that portal says about the
//! meetings that are about an employee here (`_meetings`), and of what a person asked for (`_meeting_requests`). Nothing
//! is read from the AI portal: its events tell us, and a link opens the whole meeting there.
//!
//! Who sees a meeting: the person who sent the note taker, the employee it is about, and that employee's manager.
//! Nobody else, whatever their role.

use crate::notices;
use crate::rules::{self, Problems, same_email, text};
use crate::store::{self, Me, clash, set};
use crate::team;
use futures::TryStreamExt;
use mongodb::bson::{self, DateTime, Document, doc, oid::ObjectId};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// What the AI portal says about meetings and what we asked it.
pub const EVENTS: [&str; 5] = [
    "ai.meetings.created",
    "ai.meetings.updated",
    "ai.meetings.deleted",
    "ai.meeting-notes.created",
    "ai.meeting-requests.answered",
];
/// The question to the Note Taker.
pub const ASKED: &str = "employee.meeting-requests.created";
/// The kinds of meeting the Note Taker writes notes for.
const KINDS: [&str; 5] = ["general", "sales", "standup", "interview", "support"];
const MEETINGS: &str = "_meetings";
const REQUESTS: &str = "_meeting_requests";
const TITLE_MAX: usize = 120;
/// How many meetings and requests a page shows.
const SHOWN: i64 = 200;
const REQUESTS_SHOWN: i64 = 20;
const NO_MEETING: &str = "Meeting not found";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Link {
    portal: String,
    module: String,
    id: String,
    label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Item {
    text: String,
    owner: String,
    due: String,
    done: bool,
    done_by: String,
    done_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Notes {
    summary: String,
    decisions: Vec<String>,
    items: Vec<Item>,
    follow_ups: Vec<String>,
    blockers: Vec<String>,
    completed: Vec<String>,
    reviewed_by: String,
    meeting_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Meeting {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    id: String,
    title: String,
    status: String,
    scheduled_at: String,
    kind: String,
    owner: String,
    link: Link,
    notes: Option<Notes>,
    updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Request {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    id: String,
    requested_by: String,
    title: String,
    meet_url: String,
    scheduled_at: String,
    language: String,
    kind: String,
    link: Link,
    /// sent (waiting for an answer), booked or refused.
    status: String,
    error: String,
    meeting_id: String,
    created_at: String,
}

fn meetings(records: &Records) -> Collection<Meeting> {
    records.db.collection(MEETINGS)
}

fn requests(records: &Records) -> Collection<Request> {
    records.db.collection(REQUESTS)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let by_owner = IndexModel::builder()
        .keys(doc! { "orgId": 1, "owner": 1, "scheduledAt": -1 })
        .build();
    let by_link = IndexModel::builder()
        .keys(doc! { "orgId": 1, "link.id": 1 })
        .build();
    let asked = IndexModel::builder()
        .keys(doc! { "orgId": 1, "requestedBy": 1, "createdAt": -1 })
        .build();
    meetings(records)
        .create_indexes([by_owner, by_link])
        .await?;
    requests(records).create_index(asked).await.map(|_| ())
}

fn bson_of<T: Serialize>(one: &T) -> ApiResult<bson::Bson> {
    bson::to_bson(one).map_err(|e| ApiError::internal(&e))
}

fn key(org: &str, id: &str) -> String {
    format!("{org}|{id}")
}

fn strs(v: Option<&Value>) -> Vec<String> {
    let all = v.and_then(Value::as_array).into_iter().flatten();
    all.filter_map(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

fn link_of(v: Option<&Value>) -> Link {
    let one = |k: &str| {
        let said = v.and_then(|l| l.get(k)).and_then(Value::as_str);
        said.unwrap_or_default().trim().to_owned()
    };
    Link {
        portal: one("portal"),
        module: one("module"),
        id: one("id"),
        label: one("label"),
    }
}

fn is_ours(link: &Link) -> bool {
    link.portal == "employee" && link.module == "profiles" && !link.id.is_empty()
}

// ---- what the AI portal tells us -------------------------------------------------------------------------------

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    match ev.kind.as_str() {
        "ai.meetings.deleted" => {
            let gone = doc! { "_id": key(&ev.org_id, id_of(ev)) };
            meetings(records).delete_one(gone).await?;
            Ok(())
        }
        "ai.meeting-notes.created" => noted(records, ev).await,
        "ai.meeting-requests.answered" => answered(records, ev).await,
        _ => copy(records, ev).await,
    }
}

fn id_of(ev: &Envelope) -> &str {
    ev.data["id"].as_str().unwrap_or_default()
}

fn values_of(ev: &Envelope) -> Map<String, Value> {
    let values = ev.data.get("values").and_then(Value::as_object);
    values.cloned().unwrap_or_default()
}

/// The meeting as the Note Taker says it is now, when it is about an employee here.
async fn copy(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = values_of(ev);
    let id = id_of(ev);
    let one = doc! { "_id": key(&ev.org_id, id) };
    let link = Link {
        portal: text(&v, "linkedPortal").unwrap_or_default(),
        module: text(&v, "linkedModule").unwrap_or_default(),
        id: text(&v, "linkedId").unwrap_or_default(),
        label: text(&v, "linkedLabel").unwrap_or_default(),
    };
    if id.is_empty() || !is_ours(&link) {
        // Moved to another record, or never ours.
        meetings(records).delete_one(one).await?;
        return Ok(());
    }
    let mut now = doc! { "updatedAt": rules::moment(), "link": bson_of(&link)? };
    for (field, name) in [
        ("title", "title"),
        ("status", "status"),
        ("scheduledAt", "scheduledAt"),
        ("kind", "use"),
    ] {
        if let Some(t) = text(&v, name) {
            now.insert(field, t);
        }
    }
    if let Some(owner) = text(&v, "owner") {
        now.insert("owner", owner.to_lowercase());
    }
    let first = doc! { "orgId": &ev.org_id, "id": id, "notes": bson::Bson::Null };
    let change = doc! { "$set": now, "$setOnInsert": first };
    meetings(records)
        .update_one(one, change)
        .upsert(true)
        .await?;
    Ok(())
}

fn items_of(v: Option<&Value>, before: &[Item]) -> Vec<Item> {
    let said = v.and_then(Value::as_array).into_iter().flatten();
    let known = |text: &str| before.iter().find(|i| i.done && i.text == text);
    said.filter_map(|raw| {
        let one = |k: &str| raw.get(k).and_then(Value::as_str).unwrap_or_default();
        let text = one("text").trim().to_owned();
        if text.is_empty() {
            return None;
        }
        // A tick a person made stays through a new version of the notes.
        let kept = known(&text);
        let done = raw.get("done").and_then(Value::as_bool) == Some(true);
        Some(Item {
            owner: one("owner").trim().to_owned(),
            due: one("due").trim().to_owned(),
            done: done || kept.is_some(),
            done_by: kept.map(|k| k.done_by.clone()).unwrap_or_default(),
            done_at: kept.map(|k| k.done_at.clone()).unwrap_or_default(),
            text,
        })
    })
    .collect()
}

/// The reviewed notes of a meeting about an employee here.
async fn noted(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = values_of(ev);
    let link = link_of(v.get("link"));
    let id = id_of(ev);
    if id.is_empty() || !is_ours(&link) {
        return Ok(());
    }
    let one = doc! { "_id": key(&ev.org_id, id) };
    let before = meetings(records).find_one(one.clone()).await?;
    let had = before.and_then(|m| m.notes).map(|n| n.items);
    let reviewed_by = text(&v, "reviewedBy").unwrap_or_default();
    let notes = Notes {
        summary: text(&v, "summary").unwrap_or_default(),
        decisions: strs(v.get("decisions")),
        items: items_of(v.get("actionItems"), &had.unwrap_or_default()),
        follow_ups: strs(v.get("followUps")),
        blockers: strs(v.get("blockers")),
        completed: strs(v.get("completedWork")),
        reviewed_by: reviewed_by.clone(),
        meeting_at: text(&v, "meetingAt").unwrap_or_default(),
    };
    let mut now =
        doc! { "notes": bson_of(&notes)?, "link": bson_of(&link)?, "updatedAt": rules::moment() };
    if let Some(title) = ev.data["title"].as_str().filter(|t| !t.is_empty()) {
        now.insert("title", title);
    }
    let first = doc! {
        "orgId": &ev.org_id, "id": id, "status": "completed", "kind": "general", "owner": reviewed_by.to_lowercase(),
    };
    let change = doc! { "$set": now, "$setOnInsert": first };
    meetings(records)
        .update_one(one, change)
        .upsert(true)
        .await?;
    Ok(())
}

/// The Note Taker's answer to a question: booked, or why not.
async fn answered(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = values_of(ev);
    let id = text(&v, "requestId").unwrap_or_else(|| id_of(ev).to_owned());
    let ok = v.get("ok").and_then(Value::as_bool) == Some(true);
    let now = doc! {
        "status": if ok { "booked" } else { "refused" },
        "error": if ok { String::new() } else { text(&v, "error").unwrap_or_else(|| "The note taker could not be booked.".into()) },
        "meetingId": text(&v, "meetingId").unwrap_or_default(),
    };
    let one = doc! { "_id": key(&ev.org_id, &id), "status": "sent" };
    requests(records)
        .update_one(one, doc! { "$set": now })
        .await?;
    Ok(())
}

// ---- who sees what ----------------------------------------------------------------------------------------------

struct Who {
    email: String,
    name: String,
    /// Their own record, and those of the people who report to them.
    people: Vec<String>,
    /// Who reports to them: a meeting may be about any of them.
    reports: Vec<Value>,
}

async fn who(me: &Me<'_>) -> ApiResult<Who> {
    let profile = me.profile().await?;
    let reports = team::own_reports(me).await?;
    let name = profile.as_ref().and_then(|p| text(&p.values, "name"));
    let own = profile.map(|p| p.id);
    let names = |r: &RecordView| json!({ "email": text(&r.values, "email"), "name": text(&r.values, "name").unwrap_or_default() });
    Ok(Who {
        email: me.email.to_lowercase(),
        name: name.unwrap_or_default(),
        reports: reports.iter().map(names).collect(),
        people: own
            .into_iter()
            .chain(reports.into_iter().map(|r| r.id))
            .collect(),
    })
}

/// Meetings of this organization that this person may open.
fn visible(org: &str, who: &Who) -> Document {
    let about = doc! { "link.module": "profiles", "link.id": { "$in": &who.people } };
    doc! { "orgId": org, "$or": [doc! { "owner": &who.email }, about] }
}

/// Was this action item given to the person, as the meeting said it ("Asha", "asha", "Asha Rao", an email)?
fn is_for(owner: &str, who: &Who) -> bool {
    let said = owner.trim().to_lowercase();
    if said.is_empty() {
        return false;
    }
    let name = who.name.to_lowercase();
    let first = name.split_whitespace().next().unwrap_or_default();
    let local = who.email.split('@').next().unwrap_or_default();
    [who.email.as_str(), local, name.as_str(), first].contains(&said.as_str())
}

fn open_for(m: &Meeting, who: &Who) -> usize {
    let items = m.notes.iter().flat_map(|n| &n.items);
    items.filter(|i| !i.done && is_for(&i.owner, who)).count()
}

fn url(org: &str, id: &str) -> String {
    notices::link("ai", org, &format!("notetaker?meeting={id}"))
}

fn row(m: &Meeting, who: &Who) -> Value {
    let about_me = who.people.first().is_some_and(|p| *p == m.link.id);
    json!({
        "id": m.id, "title": m.title, "status": m.status, "scheduledAt": m.scheduled_at, "use": m.kind,
        "mine": m.owner == who.email, "about": m.link.label, "aboutMe": about_me,
        "hasNotes": m.notes.is_some(), "openItems": open_for(m, who), "url": url(&m.org_id, &m.id),
    })
}

fn request_row(r: &Request) -> Value {
    json!({
        "id": r.id, "title": r.title, "scheduledAt": r.scheduled_at, "use": r.kind, "status": r.status, "error": r.error,
        "meetingId": r.meeting_id, "about": r.link.label, "createdAt": r.created_at,
        "url": (!r.meeting_id.is_empty()).then(|| url(&r.org_id, &r.meeting_id)),
    })
}

/// What a standup says: what was done, what each one does next, and what stands in the way.
fn standup(m: &Meeting, who: &Who) -> Option<Value> {
    let notes = m.notes.as_ref().filter(|_| m.kind == "standup")?;
    let mut yesterday = notes.completed.clone();
    if yesterday.is_empty() {
        let done = notes.items.iter().filter(|i| i.done);
        yesterday = done.map(|i| i.text.clone()).collect();
    }
    if yesterday.is_empty() && !notes.summary.is_empty() {
        yesterday = vec![notes.summary.clone()];
    }
    let open = || notes.items.iter().filter(|i| !i.done);
    let mut today: Vec<String> = open()
        .filter(|i| is_for(&i.owner, who))
        .map(|i| i.text.clone())
        .collect();
    if today.is_empty() {
        today = open().map(|i| i.text.clone()).collect();
    }
    Some(json!({ "yesterday": yesterday, "today": today, "blockers": notes.blockers }))
}

fn detail(m: &Meeting, who: &Who) -> Value {
    let notes = m.notes.as_ref().map(|n| {
        let items: Vec<Value> = n.items.iter().enumerate().map(|(index, i)| {
            let mine = is_for(&i.owner, who);
            json!({
                "index": index, "text": i.text, "owner": i.owner, "due": i.due, "done": i.done, "mine": mine,
                "canTick": mine || m.owner == who.email, "doneBy": i.done_by, "doneAt": i.done_at,
            })
        }).collect();
        json!({
            "summary": n.summary, "decisions": n.decisions, "items": items, "followUps": n.follow_ups,
            "blockers": n.blockers, "reviewedBy": n.reviewed_by, "meetingAt": n.meeting_at,
        })
    });
    json!({ "meeting": row(m, who), "notes": notes, "standup": standup(m, who) })
}

// ---- reading -----------------------------------------------------------------------------------------------------

/// The person's meetings, newest first, and the note takers they sent. `kind` keeps one kind of meeting; a standup
/// comes with what was done, what comes next and what blocks.
pub async fn list(me: &Me<'_>, kind: Option<&str>) -> ApiResult<Value> {
    let who = who(me).await?;
    let mut find = visible(me.org, &who);
    if let Some(k) = kind.filter(|k| !k.is_empty()) {
        find.insert("kind", k);
    }
    let (kept, asked) = (meetings(me.records), requests(me.records));
    let found = kept
        .find(find)
        .sort(doc! { "scheduledAt": -1, "updatedAt": -1 });
    let all: Vec<Meeting> = found.limit(SHOWN).await?.try_collect().await?;
    let mine = doc! { "orgId": me.org, "requestedBy": &who.email };
    let sent = asked.find(mine).sort(doc! { "createdAt": -1 });
    let sent: Vec<Request> = sent.limit(REQUESTS_SHOWN).await?.try_collect().await?;
    let items: Vec<Value> = all
        .iter()
        .map(|m| {
            let mut one = row(m, &who);
            one["standup"] = standup(m, &who).unwrap_or(Value::Null);
            one
        })
        .collect();
    let waiting: usize = all.iter().map(|m| open_for(m, &who)).sum();
    Ok(
        json!({ "items": items, "requests": sent.iter().map(request_row).collect::<Vec<_>>(), "openItems": waiting, "people": who.reports }),
    )
}

async fn find(me: &Me<'_>, who: &Who, id: &str) -> ApiResult<Meeting> {
    let mut find = visible(me.org, who);
    find.insert("id", id);
    meetings(me.records)
        .find_one(find)
        .await?
        .ok_or_else(|| ApiError::not_found(NO_MEETING))
}

pub async fn page(me: &Me<'_>, id: &str) -> ApiResult<Value> {
    let who = who(me).await?;
    Ok(detail(&find(me, &who, id).await?, &who))
}

/// Ticks an action item, or takes the tick back. Only whoever it was given to and whoever sent the note taker may.
pub async fn tick(me: &Me<'_>, id: &str, index: usize, done: bool) -> ApiResult<Value> {
    let who = who(me).await?;
    let m = find(me, &who, id).await?;
    let item = m
        .notes
        .as_ref()
        .and_then(|n| n.items.get(index))
        .ok_or_else(|| ApiError::not_found("Action item not found"))?;
    if !is_for(&item.owner, &who) && m.owner != who.email {
        return Err(ApiError::forbidden(
            "Only the person this was given to, or who sent the note taker, can tick it.",
        ));
    }
    let at = |field: &str| format!("notes.items.{index}.{field}");
    let (by, when) = if done {
        (me.email.to_lowercase(), rules::now_rfc3339())
    } else {
        (String::new(), String::new())
    };
    let now = doc! { at("done"): done, at("doneBy"): by, at("doneAt"): when };
    // The item must still be the one the person saw.
    let same = doc! { "_id": &m.key, at("text"): &item.text };
    let hit = meetings(me.records)
        .update_one(same, doc! { "$set": now })
        .await?;
    if hit.matched_count == 0 {
        return Err(clash(
            "The notes changed a moment ago. Reload them and try again.",
        ));
    }
    page(me, id).await
}

// ---- sending a note taker ---------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SendInput {
    pub title: Option<String>,
    pub meet_url: Option<String>,
    /// When it starts; left out: the note taker joins now.
    pub scheduled_at: Option<String>,
    pub language: Option<String>,
    #[serde(rename = "use")]
    pub kind: Option<String>,
    /// The person said that everyone in the meeting was told it is recorded.
    pub consent: Option<bool>,
    /// The email of one of their own reports, when the meeting is about them; left out: about themselves.
    pub about: Option<String>,
}

/// A Google Meet link of the form `https://meet.google.com/abc-defg-hij`, without what follows `?`.
fn meet_link(given: &str) -> Option<String> {
    let code = given.trim().strip_prefix("https://meet.google.com/")?;
    let code = code.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = code.split('-').collect();
    let shape = [3, 4, 3];
    let right = parts.len() == 3
        && parts
            .iter()
            .zip(shape)
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_lowercase()));
    right.then(|| format!("https://meet.google.com/{code}"))
}

struct Asked {
    title: String,
    meet_url: String,
    scheduled_at: String,
    language: String,
    kind: String,
}

fn check(input: &SendInput) -> ApiResult<Asked> {
    let mut p = Problems::default();
    let title = p.longest("title", input.title.as_ref(), TITLE_MAX);
    if title.is_none() {
        p.fail("title", "Give the meeting a name");
    }
    let meet_url = rules::blank(input.meet_url.as_ref()).and_then(|u| meet_link(&u));
    if meet_url.is_none() {
        p.fail(
            "meetUrl",
            "Use a Google Meet link, like https://meet.google.com/abc-defg-hij",
        );
    }
    let scheduled_at = match rules::blank(input.scheduled_at.as_ref()) {
        None => String::new(),
        Some(at) => match DateTime::parse_rfc3339_str(&at) {
            Ok(t) if t.timestamp_millis() >= DateTime::now().timestamp_millis() - 300_000 => {
                t.try_to_rfc3339_string().unwrap_or(at)
            }
            Ok(_) => {
                p.fail("scheduledAt", "Choose a time that has not passed");
                String::new()
            }
            Err(_) => {
                p.fail("scheduledAt", "Choose a day and a time");
                String::new()
            }
        },
    };
    let kind = rules::blank(input.kind.as_ref()).unwrap_or_else(|| "general".into());
    if !KINDS.contains(&kind.as_str()) {
        p.fail("use", "Choose what kind of meeting it is");
    }
    let language = p.longest("language", input.language.as_ref(), 10);
    if input.consent != Some(true) {
        p.fail(
            "consent",
            "Say that everyone in the meeting was told it is recorded",
        );
    }
    p.done()?;
    Ok(Asked {
        title: title.unwrap_or_default(),
        meet_url: meet_url.unwrap_or_default(),
        scheduled_at,
        language: language.unwrap_or_default(),
        kind,
    })
}

/// Who the meeting is about: the person, or one of their reports.
async fn subject(me: &Me<'_>, about: Option<&String>) -> ApiResult<Link> {
    let own = me
        .working("You have left, so a note taker cannot be sent for you.")
        .await?;
    let mut chosen = own.clone();
    if let Some(email) = rules::blank(about).filter(|e| !same_email(e, me.email)) {
        let reports = team::own_reports(me).await?;
        let mine =
            |r: &RecordView| text(&r.values, "email").is_some_and(|e| same_email(&e, &email));
        let wrong = || {
            let said = "Choose one of the people who report to you";
            ApiError::invalid([("about".to_owned(), said.to_owned())].into())
        };
        chosen = reports.into_iter().find(mine).ok_or_else(wrong)?;
    }
    Ok(Link {
        portal: "employee".into(),
        module: "profiles".into(),
        id: chosen.id,
        label: text(&chosen.values, "name").unwrap_or_default(),
    })
}

/// Asks the Note Taker to join a meeting. The answer comes later as an event, and shows in the list of requests.
pub async fn send(me: &Me<'_>, input: &SendInput) -> ApiResult<Value> {
    let asked = check(input)?;
    let link = subject(me, input.about.as_ref()).await?;
    let email = me.email.to_lowercase();
    let twin = doc! {
        "orgId": me.org, "requestedBy": &email, "meetUrl": &asked.meet_url, "scheduledAt": &asked.scheduled_at,
        "status": { "$ne": "refused" },
    };
    if requests(me.records).find_one(twin).await?.is_some() {
        return Err(clash("You sent a note taker to this meeting already."));
    }
    let id = ObjectId::new().to_hex();
    let made = Request {
        key: key(me.org, &id),
        org_id: me.org.into(),
        id: id.clone(),
        requested_by: email.clone(),
        title: asked.title.clone(),
        meet_url: asked.meet_url.clone(),
        scheduled_at: asked.scheduled_at.clone(),
        language: asked.language.clone(),
        kind: asked.kind.clone(),
        link: link.clone(),
        status: "sent".into(),
        created_at: rules::moment(),
        ..Request::default()
    };
    requests(me.records).insert_one(&made).await?;
    let values = set([
        ("title", json!(asked.title)),
        ("meetUrl", json!(asked.meet_url)),
        ("scheduledAt", json!(text_or_null(&asked.scheduled_at))),
        ("language", json!(text_or_null(&asked.language))),
        ("use", json!(asked.kind)),
        ("consent", json!(true)),
        ("requestedBy", json!(email)),
        ("link", json!(link)),
    ]);
    let data = json!({
        "id": id, "title": asked.title, "values": values, "changed": [],
        "source": format!("employee.meeting-requests:{id}"),
    });
    store::announce(me, ASKED, data).await?;
    Ok(request_row(&made))
}

fn text_or_null(s: &str) -> Value {
    if s.is_empty() { Value::Null } else { json!(s) }
}
