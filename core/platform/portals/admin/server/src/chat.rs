//! Team chat: the people of one organization talk in channels and in direct messages. A channel is public (anyone of
//! the organization may read and join it) or private (only its members see it); a direct thread is between two people.
//! Messages are replied to, edited (earlier wordings are kept), taken back, reacted to, pinned, searched and exported;
//! read marks give the unread counts. Every change goes at once to the open pages of the people of the thread through
//! the engine's live stream (`admin.chat`). Nothing leaves the portal: no other portal is told.

use crate::chat_emoji;
use crate::chat_files;
use crate::chat_links;
use crate::chat_me;
use crate::live;
use crate::people::{Caller, PROFILES};
use crate::routes::{one, str_of};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub const THREADS: &str = "_chat_threads";
pub const MESSAGES: &str = "_chat_messages";
const READS: &str = "_chat_reads";
/// The live event every change of a thread goes out as (`admin.chat`).
pub const EVENT: &str = "chat";
const PAGE: i64 = 50;
/// The most characters of the name of a place.
const MOST_LABEL: usize = 200;
const MOST_TEXT: usize = 4000;
/// How many messages are forwarded or taken back at once, and to how many places.
const MOST_CHOSEN: usize = 50;
const MOST_PLACES: usize = 10;
/// The different reactions one person gives to one message.
const MOST_REACTIONS: usize = 20;

pub fn coll(db: &Database, name: &str) -> Collection<Document> {
    db.collection(name)
}

/// Every document of a cursor.
pub(crate) trait Gather {
    async fn gather(self) -> mongodb::error::Result<Vec<Document>>;
}

impl Gather for mongodb::Cursor<Document> {
    async fn gather(mut self) -> mongodb::error::Result<Vec<Document>> {
        let mut out = Vec::new();
        while self.advance().await? {
            out.push(self.deserialize_current()?);
        }
        Ok(out)
    }
}

/// A second channel of one name.
fn duplicate(e: &mongodb::error::Error) -> bool {
    e.to_string().contains("E11000")
}

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let db = &records.db;
    chat_files::ensure(records).await?;
    chat_me::ensure(records).await?;
    chat_links::ensure(records).await?;
    coll(db, THREADS)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "members": 1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "key": 1 })
                .options(IndexOptions::builder().unique(true).build())
                .build(),
        ])
        .await?;
    coll(db, MESSAGES)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "thread": 1, "at": -1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "at": -1 })
                .build(),
        ])
        .await?;
    Ok(())
}

// ---- Who ----

/// Someone who may chat: a member of the organization, with the name of their profile.
#[derive(Debug, Clone)]
pub struct Me {
    pub email: String,
    pub manages: bool,
}

/// The signed-in person, when they are a member of the organization (the DashApp team looks in, but does not chat).
pub async fn me(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Me> {
    let who = Caller::signed_in(state, headers, org).await?;
    member(&state.records, org, &who.email, who.rank.manages()).await
}

pub async fn member(records: &Records, org: &str, email: &str, manages: bool) -> ApiResult<Me> {
    let members = tenancy::members(&records.db, org).await?;
    if !members.iter().any(|m| m.email == email) {
        return Err(ApiError::forbidden(
            "Team chat is for the people of the organization.",
        ));
    }
    Ok(Me {
        email: email.to_owned(),
        manages,
    })
}

/// The people of the organization: email, name, and how they show now (`chat_me`).
pub async fn people(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let members = tenancy::members(&records.db, org).await?;
    let profiles = records.all(org, PROFILES, &Map::new()).await?;
    let names: HashMap<&str, &str> = profiles
        .iter()
        .map(|p| (str_of(&p.values, "email"), str_of(&p.values, "name")))
        .collect();
    let here = live::here_now(records, org).await?;
    let own = chat_me::chosen(&records.db, org).await?;
    let mut out: Vec<Value> = members
        .iter()
        .map(|m| {
            let name = names.get(m.email.as_str()).copied().filter(|n| !n.is_empty());
            let name = name.unwrap_or_else(|| m.email.split('@').next().unwrap_or_default());
            let shown = chat_me::shown(here.contains(&m.email), own.get(&m.email));
            json!({ "email": m.email, "name": name, "role": m.role, "online": shown != "offline", "status": shown })
        })
        .collect();
    out.sort_by_key(|p| p["name"].as_str().unwrap_or_default().to_lowercase());
    Ok(out)
}

// ---- Threads ----

pub fn iso(d: Option<DateTime>) -> Value {
    d.and_then(|d| d.try_to_rfc3339_string().ok())
        .map_or(Value::Null, Value::String)
}

pub fn strings(d: &Document, k: &str) -> Vec<String> {
    d.get_array(k)
        .map(|a| {
            a.iter()
                .filter_map(Bson::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// May `me` read this thread? Public channels are open to everyone of the organization.
fn sees(t: &Document, me: &str) -> bool {
    (t.get_str("kind") == Ok("channel") && !t.get_bool("private").unwrap_or(false))
        || strings(t, "members").iter().any(|m| m == me)
}

fn joined(t: &Document, me: &str) -> bool {
    strings(t, "members").iter().any(|m| m == me)
}

/// A thread `me` may read, or 404.
pub async fn thread(db: &Database, org: &str, id: &str, me: &str) -> ApiResult<Document> {
    coll(db, THREADS)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .filter(|t| sees(t, me))
        .ok_or_else(|| ApiError::not_found("This conversation is gone, or it is not yours."))
}

/// Who a change of the thread goes to: its members, or everyone of the organization for a public channel.
async fn audience(records: &Records, org: &str, t: &Document) -> ApiResult<Vec<String>> {
    if t.get_str("kind") == Ok("channel") && !t.get_bool("private").unwrap_or(false) {
        return Ok(tenancy::members(&records.db, org)
            .await?
            .into_iter()
            .map(|m| m.email)
            .collect());
    }
    Ok(strings(t, "members"))
}

/// Tells the open pages of the thread's people what changed.
pub async fn tell(
    records: &Records,
    org: &str,
    t: &Document,
    what: &str,
    data: Value,
) -> ApiResult<()> {
    let to = audience(records, org, t).await?;
    let mut body = json!({ "type": what, "thread": t.get_str("_id").unwrap_or_default() });
    if let (Value::Object(b), Value::Object(d)) = (&mut body, data) {
        b.extend(d);
    }
    records
        .live
        .publish(org, EVENT, body, Audience::people(to))
        .await;
    Ok(())
}

fn thread_json(t: &Document, me: &str, unread: i64) -> Value {
    let text = |k: &str| t.get_str(k).unwrap_or_default();
    let members = strings(t, "members");
    let with = if text("kind") == "direct" {
        members
            .iter()
            .find(|m| *m != me)
            .cloned()
            .unwrap_or_else(|| me.to_owned())
    } else {
        String::new()
    };
    json!({
        "id": text("_id"), "kind": text("kind"), "name": text("name"), "topic": text("topic"),
        "private": t.get_bool("private").unwrap_or(false), "members": members, "with": with,
        "joined": joined(t, me), "createdBy": text("createdBy"), "archived": t.get_bool("archived").unwrap_or(false),
        "lastAt": iso(t.get_datetime("lastAt").ok().copied()), "lastText": text("lastText"), "unread": unread,
    })
}

async fn read_marks(db: &Database, org: &str, me: &str) -> ApiResult<HashMap<String, DateTime>> {
    let rows: Vec<Document> = coll(db, READS)
        .find(doc! { "orgId": org, "email": me })
        .await?
        .gather()
        .await?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            Some((
                r.get_str("thread").ok()?.to_owned(),
                *r.get_datetime("at").ok()?,
            ))
        })
        .collect())
}

/// How far the others of the thread are: until when they read it, and until when it reached them.
async fn marks_of(db: &Database, org: &str, t: &Document, me: &str) -> ApiResult<Vec<Value>> {
    let mut others = strings(t, "members");
    others.retain(|m| m != me);
    let id = t.get_str("_id").unwrap_or_default();
    let rows = coll(db, READS)
        .find(doc! { "orgId": org, "thread": id, "email": { "$in": others } })
        .await?
        .gather()
        .await?;
    Ok(rows.iter().map(mark_json).collect())
}

fn mark_json(r: &Document) -> Value {
    let read = r.get_datetime("at").ok().copied();
    // What was read has arrived.
    let got = r.get_datetime("got").ok().copied().max(read);
    json!({ "email": r.get_str("email").unwrap_or_default(), "readAt": iso(read), "gotAt": iso(got) })
}

/// Everything written to `me` until now has reached a page of theirs; the writers see it.
pub async fn received(records: &Records, org: &str, me: &Me) -> ApiResult<Value> {
    let db = &records.db;
    let mine = doc! { "orgId": org, "members": &me.email };
    let rows = coll(db, READS)
        .find(doc! { "orgId": org, "email": &me.email })
        .await?
        .gather()
        .await?;
    let until = |id: &str| {
        let row = rows.iter().find(|r| r.get_str("thread") == Ok(id))?;
        let time = |k: &str| row.get_datetime(k).ok().copied();
        time("got").max(time("at"))
    };
    let mut new = 0;
    for t in coll(db, THREADS).find(mine).await?.gather().await? {
        let id = t.get_str("_id").unwrap_or_default();
        if t.get_datetime("lastAt").ok().copied() > until(id) {
            stamp(records, org, me, &t, &["got"]).await?;
            new += 1;
        }
    }
    Ok(json!({ "conversations": new }))
}

/// Writes the time into these marks of `me` for the thread and tells its people.
async fn stamp(
    records: &Records,
    org: &str,
    me: &Me,
    t: &Document,
    marks: &[&str],
) -> ApiResult<()> {
    let row = put_marks(
        records,
        org,
        me,
        t.get_str("_id").unwrap_or_default(),
        marks,
    )
    .await?;
    tell(records, org, t, "mark", json!({ "mark": mark_json(&row) })).await
}

async fn put_marks(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    marks: &[&str],
) -> ApiResult<Document> {
    let mut set = doc! { "orgId": org, "email": &me.email, "thread": id };
    let now = DateTime::now();
    set.extend(marks.iter().map(|m| ((*m).to_owned(), Bson::DateTime(now))));
    coll(&records.db, READS)
        .update_one(
            doc! { "_id": format!("{org}|{}|{id}", me.email) },
            doc! { "$set": &set },
        )
        .upsert(true)
        .await?;
    Ok(set)
}

/// The threads `me` reads: their channels, the public ones, their direct messages; newest first, with unread counts.
pub async fn threads(records: &Records, org: &str, me: &Me) -> ApiResult<Value> {
    let db = &records.db;
    let filter = doc! { "orgId": org, "$or": [ { "members": &me.email }, { "kind": "channel", "private": false } ] };
    let mut all: Vec<Document> = coll(db, THREADS).find(filter).await?.gather().await?;
    all.sort_by_key(|t| {
        std::cmp::Reverse(
            t.get_datetime("lastAt")
                .map(|d| d.timestamp_millis())
                .unwrap_or(0),
        )
    });
    let marks = read_marks(db, org, &me.email).await?;
    let mut out = Vec::new();
    for t in &all {
        let id = t.get_str("_id").unwrap_or_default();
        let unread = if joined(t, &me.email) {
            let since = marks.get(id).copied().unwrap_or(DateTime::from_millis(0));
            let f = doc! { "thread": id, "at": { "$gt": since }, "from": { "$ne": &me.email }, "deletedAt": Bson::Null };
            i64::try_from(coll(db, MESSAGES).count_documents(f).await?).unwrap_or(i64::MAX)
        } else {
            0
        };
        out.push(thread_json(t, &me.email, unread));
    }
    let own = chat_me::chosen(db, org).await?;
    let mine = own.get(&me.email);
    Ok(
        json!({ "me": me.email, "manages": me.manages, "status": chat_me::status(mine), "settings": chat_me::settings(mine), "people": people(records, org).await?, "threads": out }),
    )
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChannelInput {
    pub name: String,
    pub topic: String,
    pub private: bool,
    pub members: Vec<String>,
}

fn channel_key(name: &str) -> String {
    name.trim().to_lowercase()
}

fn check_channel(c: &ChannelInput) -> ApiResult<(String, String)> {
    let name = c.name.trim();
    if name.chars().count() < 2 || name.chars().count() > 60 {
        return Err(one("name", "Name the channel in 2 to 60 characters."));
    }
    let topic = c.topic.trim();
    if topic.chars().count() > 250 {
        return Err(one("topic", "Keep the topic to 250 characters."));
    }
    Ok((name.to_owned(), topic.to_owned()))
}

/// A new channel; its maker is in it, with the members they chose (people of the organization only).
pub async fn create_channel(
    records: &Records,
    org: &str,
    me: &Me,
    c: &ChannelInput,
) -> ApiResult<Value> {
    let (name, topic) = check_channel(c)?;
    let known: HashSet<String> = tenancy::members(&records.db, org)
        .await?
        .into_iter()
        .map(|m| m.email)
        .collect();
    let mut members = vec![me.email.clone()];
    for m in &c.members {
        let m = m.trim().to_lowercase();
        if !known.contains(&m) {
            return Err(one("members", &format!("{m} is not in the organization.")));
        }
        if !members.contains(&m) {
            members.push(m);
        }
    }
    let id = format!("c-{}", token(9));
    let now = DateTime::now();
    let t = doc! { "_id": &id, "orgId": org, "kind": "channel", "key": format!("channel:{}", channel_key(&name)), "name": &name,
    "topic": &topic, "private": c.private, "members": &members, "createdBy": &me.email, "createdAt": now, "lastAt": now,
    "archived": false, "lastText": "" };
    coll(&records.db, THREADS)
        .insert_one(&t)
        .await
        .map_err(|e| {
            if duplicate(&e) {
                one("name", "A channel has this name already.")
            } else {
                e.into()
            }
        })?;
    tell(records, org, &t, "thread", json!({ "by": me.email })).await?;
    Ok(thread_json(&t, &me.email, 0))
}

/// The maker of a channel or a manager may rename it, change its topic or archive it.
fn may_change(t: &Document, me: &Me) -> ApiResult<()> {
    if t.get_str("kind") != Ok("channel") {
        return Err(ApiError::bad_request(
            "A direct conversation has no name to change.",
        ));
    }
    if me.manages || t.get_str("createdBy") == Ok(me.email.as_str()) {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "Only who made the channel, an owner or an admin changes it.",
        ))
    }
}

pub async fn update_channel(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    c: &ChannelInput,
) -> ApiResult<Value> {
    let t = thread(&records.db, org, id, &me.email).await?;
    may_change(&t, me)?;
    let (name, topic) = check_channel(c)?;
    let set =
        doc! { "name": &name, "topic": &topic, "key": format!("channel:{}", channel_key(&name)) };
    coll(&records.db, THREADS)
        .update_one(doc! { "_id": id }, doc! { "$set": set })
        .await
        .map_err(|e| {
            if duplicate(&e) {
                one("name", "A channel has this name already.")
            } else {
                e.into()
            }
        })?;
    let t = thread(&records.db, org, id, &me.email).await?;
    tell(records, org, &t, "thread", json!({ "by": me.email })).await?;
    Ok(thread_json(&t, &me.email, 0))
}

pub async fn archive_channel(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    archived: bool,
) -> ApiResult<Value> {
    let t = thread(&records.db, org, id, &me.email).await?;
    may_change(&t, me)?;
    coll(&records.db, THREADS)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "archived": archived } },
        )
        .await?;
    let t = thread(&records.db, org, id, &me.email).await?;
    tell(records, org, &t, "thread", json!({ "by": me.email })).await?;
    Ok(thread_json(&t, &me.email, 0))
}

/// Joins a public channel, leaves one, or adds a person of the organization to a channel one is in.
pub async fn membership(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    change: &Membership,
) -> ApiResult<Value> {
    let t = thread(&records.db, org, id, &me.email).await?;
    if t.get_str("kind") != Ok("channel") {
        return Err(ApiError::bad_request(
            "A direct conversation is between two people.",
        ));
    }
    let who = change.email.trim().to_lowercase();
    let (op, email) = match change.action.as_str() {
        "join" => ("$addToSet", me.email.clone()),
        "leave" => ("$pull", me.email.clone()),
        "add" if joined(&t, &me.email) => {
            member(records, org, &who, false)
                .await
                .map_err(|_| one("email", "This person is not in the organization."))?;
            ("$addToSet", who)
        }
        "remove" if me.manages || t.get_str("createdBy") == Ok(me.email.as_str()) => ("$pull", who),
        "add" | "remove" => {
            return Err(ApiError::forbidden(
                "Only the channel's people add someone; its maker or a manager removes.",
            ));
        }
        _ => return Err(one("action", "Say join, leave, add or remove.")),
    };
    let mut change = Document::new();
    change.insert(op, doc! { "members": &email });
    coll(&records.db, THREADS)
        .update_one(doc! { "_id": id }, change)
        .await?;
    let after = coll(&records.db, THREADS)
        .find_one(doc! { "_id": id })
        .await?
        .unwrap_or(t.clone());
    // The one who left or was removed hears it too.
    let mut told = after.clone();
    told.insert(
        "members",
        strings(&t, "members")
            .into_iter()
            .chain(strings(&after, "members"))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>(),
    );
    tell(records, org, &told, "thread", json!({ "by": me.email })).await?;
    Ok(thread_json(&after, &me.email, 0))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Membership {
    pub action: String,
    pub email: String,
}

/// The direct conversation of `me` with `email`, made the first time.
pub async fn direct(records: &Records, org: &str, me: &Me, email: &str) -> ApiResult<Value> {
    let other = email.trim().to_lowercase();
    member(records, org, &other, false)
        .await
        .map_err(|_| one("email", "This person is not in the organization."))?;
    let mut pair = [me.email.clone(), other];
    pair.sort();
    let key = format!("direct:{}|{}", pair[0], pair[1]);
    let now = DateTime::now();
    let new = doc! { "_id": format!("d-{}", token(9)), "orgId": org, "kind": "direct", "name": "", "topic": "", "private": true,
    "members": pair.to_vec(), "createdBy": &me.email, "createdAt": now, "lastAt": now, "archived": false, "lastText": "" };
    let found = coll(&records.db, THREADS)
        .find_one_and_update(
            doc! { "orgId": org, "key": &key },
            doc! { "$setOnInsert": new },
        )
        .upsert(true)
        .return_document(mongodb::options::ReturnDocument::After)
        .await?
        .ok_or_else(|| ApiError::internal(&"no thread"))?;
    Ok(thread_json(&found, &me.email, 0))
}

// ---- Messages ----

/// One message as the page shows it; a taken-back one keeps its place without its words.
pub fn message_json(m: &Document) -> Value {
    let text = |k: &str| m.get_str(k).unwrap_or_default();
    let deleted = m.get_datetime("deletedAt").is_ok();
    let reactions: Vec<Value> = if deleted {
        Vec::new()
    } else {
        m.get_array("reactions")
            .map(|a| a.iter().filter_map(Bson::as_document).map(|r| json!({ "by": r.get_str("by").unwrap_or_default(), "emoji": r.get_str("emoji").unwrap_or_default() })).collect())
            .unwrap_or_default()
    };
    json!({
        "id": text("_id"), "thread": text("thread"), "from": text("from"), "text": if deleted { "" } else { text("text") },
        "replyTo": m.get_str("replyTo").ok(), "mentions": strings(m, "mentions"), "reactions": reactions,
        "at": iso(m.get_datetime("at").ok().copied()), "editedAt": iso(m.get_datetime("editedAt").ok().copied()),
        "deletedAt": iso(m.get_datetime("deletedAt").ok().copied()), "pinnedAt": iso(m.get_datetime("pinnedAt").ok().copied()),
        "pinnedBy": m.get_str("pinnedBy").ok(), "edits": m.get_array("edits").map(Vec::len).unwrap_or(0),
        "files": if deleted { Vec::new() } else { files_of(m) }, "forwardedFrom": m.get_str("forwardedFrom").ok(),
        "place": if deleted { Value::Null } else { place_json(m) },
    })
}

fn files_of(m: &Document) -> Vec<Value> {
    m.get_array("files")
        .map(|a| {
            a.iter()
                .filter_map(Bson::as_document)
                .map(chat_files::file_json)
                .collect()
        })
        .unwrap_or_default()
}

/// What a message is in one line: its words, or what came with it.
fn in_short(m: &Document) -> String {
    let words = m.get_str("text").unwrap_or_default();
    if !words.is_empty() {
        return words.chars().take(120).collect();
    }
    if let Ok(p) = m.get_document("place") {
        let label = p.get_str("label").unwrap_or_default();
        let named = if label.is_empty() {
            "on the map"
        } else {
            label
        };
        return format!("Place: {named}").chars().take(120).collect();
    }
    let files = files_of(m);
    if files.iter().any(|f| !f["voice"].is_null()) {
        return "Voice note".into();
    }
    let names: Vec<String> = files
        .iter()
        .filter_map(|f| f["name"].as_str().map(str::to_owned))
        .collect();
    format!("File: {}", names.join(", "))
        .chars()
        .take(120)
        .collect()
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Page {
    pub before: Option<String>,
    pub limit: Option<i64>,
}

/// A page of the thread, oldest first, ending before `before`; with its pinned messages.
pub async fn messages(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    p: &Page,
) -> ApiResult<Value> {
    let t = thread(&records.db, org, id, &me.email).await?;
    let mut f = doc! { "thread": id };
    if let Some(b) = p
        .before
        .as_deref()
        .and_then(|b| DateTime::parse_rfc3339_str(b).ok())
    {
        f.insert("at", doc! { "$lt": b });
    }
    let limit = p.limit.unwrap_or(PAGE).clamp(1, 200);
    let mut rows: Vec<Document> = coll(&records.db, MESSAGES)
        .find(f)
        .sort(doc! { "at": -1 })
        .limit(limit + 1)
        .await?
        .gather()
        .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(usize::try_from(limit).unwrap_or(0));
    rows.reverse();
    let pinned: Vec<Document> = coll(&records.db, MESSAGES)
        .find(doc! { "thread": id, "pinnedAt": { "$exists": true }, "deletedAt": Bson::Null })
        .sort(doc! { "pinnedAt": -1 })
        .limit(50)
        .await?
        .gather()
        .await?;
    Ok(
        json!({ "thread": thread_json(&t, &me.email, 0), "messages": rows.iter().map(message_json).collect::<Vec<_>>(),
        "pinned": pinned.iter().map(message_json).collect::<Vec<_>>(), "more": more,
        "marks": marks_of(&records.db, org, &t, &me.email).await? }),
    )
}

/// The people named with `@email` or `@name-before-the-at` in the text who may read the thread.
async fn mentions(
    records: &Records,
    org: &str,
    t: &Document,
    text: &str,
) -> ApiResult<Vec<String>> {
    let readers = audience(records, org, t).await?;
    let words: HashSet<String> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '!' | '?' | '(' | ')'))
        .filter_map(|w| w.strip_prefix('@'))
        .map(|w| w.trim_end_matches('.').to_lowercase())
        .collect();
    Ok(readers
        .into_iter()
        .filter(|e| words.contains(e) || e.split('@').next().is_some_and(|l| words.contains(l)))
        .collect())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct NewMessage {
    pub text: String,
    pub reply_to: Option<String>,
    /// The ids of files added to the conversation (`chat_files`).
    pub files: Vec<String>,
    pub place: Option<Place>,
}

/// A place on the map, sent as a message.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Place {
    pub lat: f64,
    pub lng: f64,
    pub label: String,
}

fn check_place(p: &Place) -> ApiResult<Document> {
    let on_earth =
        p.lat.is_finite() && p.lat.abs() <= 90.0 && p.lng.is_finite() && p.lng.abs() <= 180.0;
    let label = p.label.trim();
    if !on_earth || label.chars().count() > MOST_LABEL {
        let why =
            format!("Choose a place on the map, with at most {MOST_LABEL} characters of name.");
        return Err(one("place", &why));
    }
    Ok(doc! { "lat": p.lat, "lng": p.lng, "label": label })
}

fn place_json(m: &Document) -> Value {
    m.get_document("place").map_or(Value::Null, |p| {
        let at = |k: &str| p.get_f64(k).unwrap_or_default();
        json!({ "lat": at("lat"), "lng": at("lng"), "label": p.get_str("label").unwrap_or_default() })
    })
}

/// Nothing new is written in an archived channel.
pub fn still_open(t: &Document) -> ApiResult<()> {
    if t.get_bool("archived").unwrap_or(false) {
        return Err(ApiError::bad_request(
            "This channel is archived: nothing new is written in it.",
        ));
    }
    Ok(())
}

fn check_text(text: &str) -> ApiResult<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MOST_TEXT {
        return Err(one("text", &format!("Write 1 to {MOST_TEXT} characters.")));
    }
    Ok(text.to_owned())
}

/// Writes in a thread: a member of it, or, in a public channel, someone who joins by writing.
pub async fn send(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    m: &NewMessage,
) -> ApiResult<Value> {
    let db = &records.db;
    let mut t = thread(db, org, id, &me.email).await?;
    still_open(&t)?;
    let files = chat_files::unsent(db, org, me, id, &m.files).await?;
    let place = m.place.as_ref().map(check_place).transpose()?;
    // A file or a place needs no words.
    let text = if files.is_empty() && place.is_none() || !m.text.trim().is_empty() {
        check_text(&m.text)?
    } else {
        String::new()
    };
    if let Some(r) = &m.reply_to
        && coll(db, MESSAGES)
            .find_one(doc! { "_id": r, "thread": id })
            .await?
            .is_none()
    {
        return Err(one(
            "replyTo",
            "The message this answers is not in this conversation.",
        ));
    }
    t = enter(records, org, me, t).await?;
    let mut extra = Document::new();
    if let Some(r) = &m.reply_to {
        extra.insert("replyTo", r);
    }
    if let Some(p) = place {
        extra.insert("place", p);
    }
    keep(records, org, me, &t, &text, &files, extra).await
}

/// `me` is in the thread now: writing in a public channel joins it.
async fn enter(records: &Records, org: &str, me: &Me, t: Document) -> ApiResult<Document> {
    if joined(&t, &me.email) {
        return Ok(t);
    }
    let id = t.get_str("_id").unwrap_or_default();
    coll(&records.db, THREADS)
        .update_one(
            doc! { "_id": id },
            doc! { "$addToSet": { "members": &me.email } },
        )
        .await?;
    thread(&records.db, org, id, &me.email).await
}

/// Keeps a checked message in the thread and tells its people.
async fn keep(
    records: &Records,
    org: &str,
    me: &Me,
    t: &Document,
    text: &str,
    files: &[Document],
    extra: Document,
) -> ApiResult<Value> {
    let db = &records.db;
    let id = t.get_str("_id").unwrap_or_default();
    let named = mentions(records, org, t, text).await?;
    let now = DateTime::now();
    let mid = token(12);
    let mut row = doc! { "_id": &mid, "orgId": org, "thread": id, "from": &me.email, "text": text, "mentions": &named,
    "reactions": [], "edits": [], "files": files, "at": now };
    row.extend(extra);
    chat_files::sent(db, files, &mid).await?;
    coll(db, MESSAGES).insert_one(&row).await?;
    coll(db, THREADS)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "lastAt": now, "lastText": in_short(&row) } },
        )
        .await?;
    put_marks(records, org, me, id, &["at", "got"]).await?;
    let out = message_json(&row);
    tell(records, org, t, "message", json!({ "message": out })).await?;
    Ok(out)
}

/// Which messages go where: to conversations `me` reads, and to people of the organization.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Forward {
    pub messages: Vec<String>,
    pub threads: Vec<String>,
    pub people: Vec<String>,
}

/// The messages a person chose, oldest first, none of them taken back.
async fn chosen(db: &Database, org: &str, me: &Me, ids: &[String]) -> ApiResult<Vec<Document>> {
    let ids: HashSet<&String> = ids.iter().collect();
    if ids.is_empty() || ids.len() > MOST_CHOSEN {
        return Err(one(
            "messages",
            &format!("Choose 1 to {MOST_CHOSEN} messages."),
        ));
    }
    let mut out = Vec::new();
    for id in ids {
        let (_, m) = message(db, org, me, id).await?;
        if m.get_datetime("deletedAt").is_ok() {
            return Err(one("messages", "One of the messages was taken back."));
        }
        out.push(m);
    }
    out.sort_by_key(|m| m.get_datetime("at").map_or(0, |d| d.timestamp_millis()));
    Ok(out)
}

/// Writes the chosen messages again in other conversations, with their files, saying who wrote them first.
pub async fn forward(records: &Records, org: &str, me: &Me, f: &Forward) -> ApiResult<Value> {
    let db = &records.db;
    let messages = chosen(db, org, me, &f.messages).await?;
    if f.threads.is_empty() && f.people.is_empty() || f.threads.len() + f.people.len() > MOST_PLACES
    {
        return Err(one(
            "to",
            &format!("Choose 1 to {MOST_PLACES} conversations or people."),
        ));
    }
    let mut ids = f.threads.clone();
    for email in &f.people {
        let t = direct(records, org, me, email).await?;
        ids.push(t["id"].as_str().unwrap_or_default().to_owned());
    }
    // Every place is checked before anything is written.
    let mut places: Vec<Document> = Vec::new();
    for id in ids {
        let t = thread(db, org, &id, &me.email).await?;
        still_open(&t)?;
        if !places.iter().any(|p| p.get_str("_id") == t.get_str("_id")) {
            places.push(t);
        }
    }
    let mut to = Vec::new();
    for t in places {
        let t = enter(records, org, me, t).await?;
        let id = t.get_str("_id").unwrap_or_default();
        for m in &messages {
            let files = chat_files::again(db, org, me, id, m).await?;
            let first = m.get_str("forwardedFrom").or(m.get_str("from"));
            let mut extra = doc! { "forwardedFrom": first.unwrap_or_default() };
            if let Ok(p) = m.get_document("place") {
                extra.insert("place", p);
            }
            let text = m.get_str("text").unwrap_or_default();
            keep(records, org, me, &t, text, &files, extra).await?;
        }
        to.push(id.to_owned());
    }
    Ok(json!({ "forwarded": messages.len(), "to": to }))
}

/// Takes several messages back at once; when one may not be, none is.
pub async fn delete_many(
    records: &Records,
    org: &str,
    me: &Me,
    ids: &[String],
) -> ApiResult<Value> {
    let messages = chosen(&records.db, org, me, ids).await?;
    for m in &messages {
        may_delete(m, me)?;
    }
    for m in &messages {
        delete(records, org, me, m.get_str("_id").unwrap_or_default()).await?;
    }
    Ok(json!({ "takenBack": messages.len() }))
}

fn may_delete(m: &Document, me: &Me) -> ApiResult<()> {
    if m.get_str("from") == Ok(me.email.as_str()) || me.manages {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "Only the writer, an owner or an admin takes a message back.",
    ))
}

/// A message of a thread `me` reads.
async fn message(db: &Database, org: &str, me: &Me, mid: &str) -> ApiResult<(Document, Document)> {
    let m = coll(db, MESSAGES)
        .find_one(doc! { "_id": mid, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("This message is gone."))?;
    let t = thread(db, org, m.get_str("thread").unwrap_or_default(), &me.email).await?;
    Ok((t, m))
}

async fn changed(records: &Records, org: &str, t: &Document, mid: &str) -> ApiResult<Value> {
    let m = coll(&records.db, MESSAGES)
        .find_one(doc! { "_id": mid })
        .await?
        .ok_or_else(|| ApiError::not_found("This message is gone."))?;
    let out = message_json(&m);
    tell(records, org, t, "changed", json!({ "message": out })).await?;
    Ok(out)
}

/// The writer changes their words; the earlier wording is kept.
pub async fn edit(
    records: &Records,
    org: &str,
    me: &Me,
    mid: &str,
    text: &str,
) -> ApiResult<Value> {
    let (t, m) = message(&records.db, org, me, mid).await?;
    if m.get_str("from") != Ok(me.email.as_str()) || m.get_datetime("deletedAt").is_ok() {
        return Err(ApiError::forbidden(
            "Only the writer changes a message, while it is there.",
        ));
    }
    let text = check_text(text)?;
    let before = doc! { "text": m.get_str("text").unwrap_or_default(), "at": m.get_datetime("editedAt").or(m.get_datetime("at")).copied().unwrap_or(DateTime::now()) };
    let named = mentions(records, org, &t, &text).await?;
    coll(&records.db, MESSAGES)
        .update_one(doc! { "_id": mid }, doc! { "$set": { "text": &text, "mentions": named, "editedAt": DateTime::now() }, "$push": { "edits": before } })
        .await?;
    changed(records, org, &t, mid).await
}

/// The earlier wordings of a message, oldest first.
pub async fn edits(records: &Records, org: &str, me: &Me, mid: &str) -> ApiResult<Value> {
    let (_, m) = message(&records.db, org, me, mid).await?;
    if m.get_datetime("deletedAt").is_ok() {
        return Ok(json!({ "edits": [] }));
    }
    let list: Vec<Value> = m
        .get_array("edits")
        .map(|a| a.iter().filter_map(Bson::as_document).map(|e| json!({ "text": e.get_str("text").unwrap_or_default(), "at": iso(e.get_datetime("at").ok().copied()) })).collect())
        .unwrap_or_default();
    Ok(json!({ "edits": list }))
}

/// The writer or a manager takes a message back: its place stays, its words and earlier wordings go.
pub async fn delete(records: &Records, org: &str, me: &Me, mid: &str) -> ApiResult<Value> {
    let (t, m) = message(&records.db, org, me, mid).await?;
    may_delete(&m, me)?;
    coll(&records.db, MESSAGES)
        .update_one(doc! { "_id": mid }, doc! { "$set": { "text": "", "edits": [], "reactions": [], "files": [], "deletedAt": DateTime::now() }, "$unset": { "pinnedAt": "", "pinnedBy": "", "place": "" } })
        .await?;
    chat_files::taken_back(&records.db, org, mid).await?;
    changed(records, org, &t, mid).await
}

/// Adds the reaction of `me`, or takes it away when it was there.
pub async fn react(
    records: &Records,
    org: &str,
    me: &Me,
    mid: &str,
    emoji: &str,
) -> ApiResult<Value> {
    if !chat_emoji::is_emoji(emoji) {
        return Err(one("emoji", "Choose one emoji."));
    }
    let (t, m) = message(&records.db, org, me, mid).await?;
    if m.get_datetime("deletedAt").is_ok() {
        return Err(ApiError::bad_request("This message was taken back."));
    }
    let mine = doc! { "by": &me.email, "emoji": emoji };
    let given: Vec<&Document> = m
        .get_array("reactions")
        .map(|a| a.iter().filter_map(Bson::as_document).collect())
        .unwrap_or_default();
    let had = given.contains(&&mine);
    let own = given.iter().filter(|r| r.get_str("by") == Ok(&me.email));
    if !had && own.count() >= MOST_REACTIONS {
        let why = format!("Give a message at most {MOST_REACTIONS} different reactions.");
        return Err(one("emoji", &why));
    }
    let change = if had {
        doc! { "$pull": { "reactions": &mine } }
    } else {
        doc! { "$push": { "reactions": &mine } }
    };
    coll(&records.db, MESSAGES)
        .update_one(doc! { "_id": mid }, change)
        .await?;
    changed(records, org, &t, mid).await
}

/// Pins a message to its thread, or unpins it. Anyone of the thread does.
pub async fn pin(records: &Records, org: &str, me: &Me, mid: &str) -> ApiResult<Value> {
    let (t, m) = message(&records.db, org, me, mid).await?;
    if m.get_datetime("deletedAt").is_ok() {
        return Err(ApiError::bad_request("This message was taken back."));
    }
    let change = if m.get_datetime("pinnedAt").is_ok() {
        doc! { "$unset": { "pinnedAt": "", "pinnedBy": "" } }
    } else {
        doc! { "$set": { "pinnedAt": DateTime::now(), "pinnedBy": &me.email } }
    };
    coll(&records.db, MESSAGES)
        .update_one(doc! { "_id": mid }, change)
        .await?;
    changed(records, org, &t, mid).await
}

/// Marks everything of the thread as read by `me`.
pub async fn read(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let t = thread(&records.db, org, id, &me.email).await?;
    let before = read_marks(&records.db, org, &me.email).await?;
    if t.get_datetime("lastAt").ok() > before.get(id) && joined(&t, &me.email) {
        stamp(records, org, me, &t, &["at", "got"]).await?;
    } else {
        put_marks(records, org, me, id, &["at", "got"]).await?;
    }
    Ok(json!({ "read": true }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Search {
    pub q: String,
    pub thread: Option<String>,
    pub from: Option<String>,
}

/// Messages with these words in the threads `me` reads, newest first, at most 100.
pub async fn search(records: &Records, org: &str, me: &Me, s: &Search) -> ApiResult<Value> {
    let q = s.q.trim();
    if q.chars().count() < 2 {
        return Err(one("q", "Search for 2 characters or more."));
    }
    let mine = threads(records, org, me).await?;
    let readable: Vec<String> = mine["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .filter(|id| s.thread.as_deref().is_none_or(|w| w == id.as_str()))
        .collect();
    let pattern = regex_escape(q);
    let mut f = doc! { "orgId": org, "thread": { "$in": &readable }, "deletedAt": Bson::Null,
    "$or": [{ "text": { "$regex": &pattern, "$options": "i" } }, { "files.name": { "$regex": &pattern, "$options": "i" } }] };
    if let Some(from) = s.from.as_deref().filter(|f| !f.is_empty()) {
        f.insert("from", from.to_lowercase());
    }
    let rows: Vec<Document> = coll(&records.db, MESSAGES)
        .find(f)
        .sort(doc! { "at": -1 })
        .limit(100)
        .await?
        .gather()
        .await?;
    Ok(json!({ "items": rows.iter().map(message_json).collect::<Vec<_>>() }))
}

fn regex_escape(s: &str) -> String {
    s.chars().fold(String::new(), |mut out, c| {
        if "\\^$.|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

/// The words of a message with its place and the names of its files.
fn exported_words(m: &Document) -> String {
    let words = m.get_str("text").unwrap_or_default();
    let names = files_of(m);
    let names = names.iter().filter_map(|f| f["name"].as_str());
    let place = m.get_document("place").map_or(String::new(), |p| {
        let at = |k: &str| p.get_f64(k).unwrap_or_default();
        let label = p.get_str("label").unwrap_or_default();
        format!(" [place: {label} {}, {}]", at("lat"), at("lng"))
    });
    names
        .fold(format!("{words}{place}"), |out, n| {
            format!("{out} [file: {n}]")
        })
        .trim()
        .to_owned()
}

/// The whole thread as text, oldest first: who, when, what (taken-back messages say so).
pub async fn export(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let t = thread(&records.db, org, id, &me.email).await?;
    let rows: Vec<Document> = coll(&records.db, MESSAGES)
        .find(doc! { "thread": id })
        .sort(doc! { "at": 1 })
        .limit(20_000)
        .await?
        .gather()
        .await?;
    let title = match t.get_str("kind") {
        Ok("channel") => format!("#{}", t.get_str("name").unwrap_or_default()),
        _ => strings(&t, "members").join(" and "),
    };
    let mut text = format!("{title}\n\n");
    for m in &rows {
        let v = message_json(m);
        let words = if v["deletedAt"].is_null() {
            exported_words(m)
        } else {
            "(taken back)".to_owned()
        };
        let edited = if v["editedAt"].is_null() {
            ""
        } else {
            " (edited)"
        };
        text.push_str(&format!(
            "[{}] {}: {words}{edited}\n",
            v["at"].as_str().unwrap_or_default(),
            v["from"].as_str().unwrap_or_default()
        ));
    }
    Ok(json!({ "name": title, "count": rows.len(), "text": text }))
}

/// Tells the others of the thread that `me` is typing, unless `me` wants to appear offline.
pub async fn typing(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let t = thread(&records.db, org, id, &me.email).await?;
    if chat_me::hides(&records.db, org, &me.email).await? {
        return Ok(json!({ "told": false }));
    }
    tell(records, org, &t, "typing", json!({ "by": me.email })).await?;
    Ok(json!({ "told": true }))
}

// ---- Routes ----

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Emoji {
    emoji: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct With {
    email: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Archive {
    archived: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Chosen {
    messages: Vec<String>,
}

type Org = Path<String>;
type OrgId = Path<(String, String)>;

async fn list(State(s): State<AppState>, h: HeaderMap, Path(org): Org) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(threads(&s.records, &org, &me).await?))
}

async fn new_channel(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Json(c): Json<ChannelInput>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(create_channel(&s.records, &org, &me, &c).await?))
}

async fn change_channel(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(c): Json<ChannelInput>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(update_channel(&s.records, &org, &me, &id, &c).await?))
}

async fn archived(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(a): Json<Archive>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(
        archive_channel(&s.records, &org, &me, &id, a.archived).await?,
    ))
}

async fn members_of(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(m): Json<Membership>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(membership(&s.records, &org, &me, &id, &m).await?))
}

async fn open_direct(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Json(w): Json<With>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(direct(&s.records, &org, &me, &w.email).await?))
}

async fn page(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Query(p): Query<Page>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(messages(&s.records, &org, &me, &id, &p).await?))
}

async fn write(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(m): Json<NewMessage>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(send(&s.records, &org, &me, &id, &m).await?))
}

async fn mark(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(read(&s.records, &org, &me, &id).await?))
}

async fn arrived(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(received(&s.records, &org, &me).await?))
}

async fn types(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(typing(&s.records, &org, &me, &id).await?))
}

async fn exported(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(export(&s.records, &org, &me, &id).await?))
}

async fn edited(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(t): Json<Text>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(edit(&s.records, &org, &me, &id, &t.text).await?))
}

async fn taken_back(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(delete(&s.records, &org, &me, &id).await?))
}

async fn forwarded(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Json(f): Json<Forward>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(forward(&s.records, &org, &me, &f).await?))
}

async fn many_taken_back(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Json(c): Json<Chosen>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(delete_many(&s.records, &org, &me, &c.messages).await?))
}

async fn wordings(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(edits(&s.records, &org, &me, &id).await?))
}

async fn reacted(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(e): Json<Emoji>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(react(&s.records, &org, &me, &id, &e.emoji).await?))
}

async fn pinned(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(pin(&s.records, &org, &me, &id).await?))
}

async fn found(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Org,
    Query(q): Query<Search>,
) -> ApiResult<Json<Value>> {
    let me = me(&s, &h, &org).await?;
    Ok(Json(search(&s.records, &org, &me, &q).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/chat", get(list))
        .route("/o/{org}/admin/chat/search", get(found))
        .route("/o/{org}/admin/chat/received", post(arrived))
        .route("/o/{org}/admin/chat/channels", post(new_channel))
        .route("/o/{org}/admin/chat/channels/{id}", put(change_channel))
        .route("/o/{org}/admin/chat/channels/{id}/archive", put(archived))
        .route(
            "/o/{org}/admin/chat/channels/{id}/members",
            post(members_of),
        )
        .route("/o/{org}/admin/chat/direct", post(open_direct))
        .route(
            "/o/{org}/admin/chat/threads/{id}/messages",
            get(page).post(write),
        )
        .route("/o/{org}/admin/chat/threads/{id}/read", post(mark))
        .route("/o/{org}/admin/chat/threads/{id}/typing", post(types))
        .route("/o/{org}/admin/chat/threads/{id}/export", get(exported))
        .route(
            "/o/{org}/admin/chat/messages/{id}",
            put(edited).delete(taken_back),
        )
        .route("/o/{org}/admin/chat/messages/forward", post(forwarded))
        .route(
            "/o/{org}/admin/chat/messages/take-back",
            post(many_taken_back),
        )
        .route("/o/{org}/admin/chat/messages/{id}/edits", get(wordings))
        .route("/o/{org}/admin/chat/messages/{id}/reactions", post(reacted))
        .route("/o/{org}/admin/chat/messages/{id}/pin", post(pinned))
        .merge(crate::calls::router())
        .merge(crate::call_records::router())
        .merge(chat_files::router())
        .merge(chat_me::router())
        .merge(chat_links::router())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_sees_a_thread() {
        let public = doc! { "kind": "channel", "private": false, "members": ["a@x.com"] };
        let private = doc! { "kind": "channel", "private": true, "members": ["a@x.com"] };
        let direct = doc! { "kind": "direct", "private": true, "members": ["a@x.com", "b@x.com"] };
        assert!(sees(&public, "c@x.com") && !joined(&public, "c@x.com"));
        assert!(sees(&private, "a@x.com") && !sees(&private, "c@x.com"));
        assert!(sees(&direct, "b@x.com") && !sees(&direct, "c@x.com"));
        assert_eq!(thread_json(&direct, "a@x.com", 2)["with"], "b@x.com");
        assert_eq!(thread_json(&direct, "a@x.com", 2)["unread"], 2);
    }

    #[test]
    fn words_are_checked_and_searched_as_written() {
        assert!(check_text("  ").is_err());
        assert!(check_text(&"x".repeat(MOST_TEXT + 1)).is_err());
        assert_eq!(check_text(" hi ").unwrap(), "hi");
        assert_eq!(regex_escape("a.b*(c)"), "a\\.b\\*\\(c\\)");
        assert!(
            check_channel(&ChannelInput {
                name: "x".into(),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            check_channel(&ChannelInput {
                name: "sales".into(),
                topic: "t".repeat(251),
                ..Default::default()
            })
            .is_err()
        );
        assert_eq!(
            check_channel(&ChannelInput {
                name: " Sales ".into(),
                ..Default::default()
            })
            .unwrap()
            .0,
            "Sales"
        );
    }

    #[test]
    fn a_taken_back_message_keeps_its_place_without_its_words() {
        let m = doc! { "_id": "m1", "thread": "t", "from": "a@x.com", "text": "secret", "reactions": [{ "by": "b@x.com", "emoji": "👍" }],
        "edits": [{ "text": "old" }], "at": DateTime::from_millis(0), "deletedAt": DateTime::from_millis(1) };
        let v = message_json(&m);
        assert_eq!(
            (v["text"].as_str(), v["reactions"].as_array().map(Vec::len)),
            (Some(""), Some(0))
        );
        let mut kept = m.clone();
        kept.remove("deletedAt");
        let v = message_json(&kept);
        assert_eq!(
            (
                v["text"].as_str(),
                v["edits"].as_i64(),
                v["reactions"][0]["emoji"].as_str()
            ),
            (Some("secret"), Some(1), Some("👍"))
        );
    }
}
