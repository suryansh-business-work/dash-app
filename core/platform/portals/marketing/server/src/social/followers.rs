//! The people of each social account and messages to them, one by one or many at once.
//!
//! - The networks do not give a business the list of its followers (Instagram's and Facebook's APIs have none), so the
//!   list is made of what is known: everybody who wrote a direct message (`chat`) and the follower list the business
//!   downloads from the network and brings here (`file`). A newer file of an account can say who left.
//! - A person can be written to now only inside the network's window after their last message (24 hours, or seven
//!   days when the organization allows late answers): everybody else is written to by hand in the network's app,
//!   and that is noted here too, so nobody is written to twice too soon.
//! - Messages to many go out one by one, with a pause between them, a pause per person and a limit per account and
//!   day; each one says why it was left out. Every message is one document of the log.

use super::accounts::{self, Account};
use super::chats::{self, Chat, Send};
use super::{DAY, SYSTEM, automation, cut, plain};
use crate::common::{Viewer, conflict, fields, keep_settings, manager, refuse, settings, viewer};
use crate::store::{self, Kept, Row, key};
use crate::util::{instant, now_ms, parse_instant};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const FOLLOWERS: &str = "_social_followers";
pub const NOTES: &str = "_social_follower_messages";
pub const READS: &str = "_social_follower_reads";
const SETTINGS: &str = "followers";
pub const PAGE: usize = 50;
/// The most people one file brings.
pub const FILE_MOST: usize = 20_000;
/// Messages a minute sends at most.
const AT_ONCE: i64 = 20;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Follower {
    pub connection: String,
    pub network: String,
    /// The person's id at the network, known once they wrote.
    pub person: String,
    pub handle: String,
    pub name: String,
    pub picture: String,
    pub url: String,
    /// chat and/or file.
    pub sources: Vec<String>,
    /// following or left.
    pub state: String,
    pub followed_at: Option<i64>,
    pub left_at: Option<i64>,
    pub do_not_message: bool,
    pub last_messaged: i64,
    pub messages_sent: i64,
    pub chat: Option<String>,
}

impl Kept for Follower {
    const COLL: &'static str = FOLLOWERS;
    const GONE: &'static str = "This person is not on the list any more.";
}

/// One message to one follower.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Note {
    pub follower: String,
    pub connection: String,
    pub network: String,
    pub handle: String,
    pub name: String,
    pub text: String,
    /// direct, bulk or by_hand.
    pub way: String,
    /// queued, sent, failed, skipped or cancelled.
    pub status: String,
    pub reason: String,
    pub error: String,
    pub batch: Option<String>,
    pub due: i64,
    pub finished: i64,
    /// The message of the chat's queue it became.
    pub action: Option<String>,
    pub sender: String,
}

impl Kept for Note {
    const COLL: &'static str = NOTES;
    const GONE: &'static str = "This message is not in the log.";
}

/// One file of followers brought in.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Read {
    pub connection: String,
    pub network: String,
    pub file_name: String,
    pub found: i64,
    pub added: i64,
    pub returned: i64,
    pub left: i64,
    pub skipped: i64,
}

impl Kept for Read {
    const COLL: &'static str = READS;
    const GONE: &'static str = "This file is not in the log.";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Settings {
    /// Messages to many people may be sent.
    pub bulk_enabled: bool,
    /// The most people one message to many goes to, 1 to 500.
    pub bulk_max: i64,
    /// Seconds between two messages of one send, 5 to 3600.
    pub bulk_gap_seconds: i64,
    /// Days before the same person gets another message, 0 to 365.
    pub person_gap_days: i64,
    /// Messages one account sends to followers in a day, 1 to 1000.
    pub account_daily_limit: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bulk_enabled: false,
            bulk_max: 50,
            bulk_gap_seconds: 30,
            person_gap_days: 7,
            account_daily_limit: 100,
        }
    }
}

pub fn indexes() -> Vec<(&'static str, Vec<Document>)> {
    vec![
        (
            FOLLOWERS,
            vec![
                doc! { "orgId": 1, "data.connection": 1, "data.state": 1 },
                doc! { "orgId": 1, "data.chat": 1 },
            ],
        ),
        (
            NOTES,
            vec![
                doc! { "orgId": 1, "data.status": 1, "data.due": 1 },
                doc! { "orgId": 1, "data.follower": 1, "at": -1 },
                doc! { "orgId": 1, "at": -1 },
            ],
        ),
        (READS, vec![doc! { "orgId": 1, "at": -1 }]),
    ]
}

fn id_of(org: &str, connection: &str, handle: &str, person: &str) -> String {
    let who = plain(handle);
    if who.is_empty() {
        key(org, &format!("{connection}:id:{person}"))
    } else {
        key(org, &format!("{connection}:{who}"))
    }
}

// ---- Who is on the list ----

/// Everybody who wrote to an account is on its list.
pub async fn gather(records: &Records, org: &str) -> ApiResult<()> {
    let chats = store::find::<Chat>(records, org, doc! {}).await?;
    let coll = records.db.collection::<Document>(FOLLOWERS);
    let now = now_ms();
    for c in chats {
        let d = &c.data;
        if d.handle.is_empty() && d.person.is_empty() {
            continue;
        }
        let first = if d.last_in > 0 { d.last_in } else { c.at };
        let insert = doc! {
            "by": SYSTEM, "at": now, "data.connection": &d.connection, "data.network": &d.network,
            "data.handle": &d.handle, "data.state": "following", "data.followedAt": first,
            "data.doNotMessage": false, "data.lastMessaged": 0_i64, "data.messagesSent": 0_i64,
            "data.url": "", "data.leftAt": null,
        };
        let set = doc! {
            "data.chat": &c.id, "data.person": &d.person, "data.name": &d.name, "data.picture": &d.picture,
            "updated": now,
        };
        let update = doc! {
            "$setOnInsert": insert, "$set": set, "$addToSet": { "data.sources": "chat" }, "$inc": { "rev": 1 },
        };
        let id = id_of(org, &d.connection, &d.handle, &d.person);
        // Only when the chat is not on the row yet: a minute's work stays small.
        let filter = doc! { "_id": &id, "orgId": org, "data.chat": { "$ne": &c.id } };
        let done = coll.update_one(filter, update).upsert(true).await;
        match done {
            Err(e) if e.to_string().contains("E11000") => {}
            r => {
                r?;
            }
        }
    }
    Ok(())
}

/// Whether a person can be written to now, by hand, or not at all, and why.
pub fn reach(
    f: &Follower,
    chat: Option<&Chat>,
    ready: bool,
    late: bool,
    now: i64,
) -> (&'static str, &'static str) {
    if f.state == "left" {
        return ("none", "left");
    }
    if f.do_not_message {
        return ("none", "do_not_message");
    }
    if !ready {
        return ("none", "account_not_ready");
    }
    let Some(c) = chat else {
        return ("by_hand", "never_wrote");
    };
    match chats::window(c.last_in, now, late) {
        "closed" => ("by_hand", "window_closed"),
        _ => ("now", "ready"),
    }
}

struct Seen {
    chats: HashMap<String, Chat>,
    accounts: HashMap<String, Account>,
    late: bool,
}

async fn seen(records: &Records, org: &str, rows: &[Row<Follower>]) -> ApiResult<Seen> {
    let ids: Vec<&str> = rows.iter().filter_map(|r| r.data.chat.as_deref()).collect();
    let chats = store::find::<Chat>(records, org, doc! { "_id": { "$in": ids } }).await?;
    let accounts = accounts::all(records, org).await?;
    Ok(Seen {
        chats: chats.into_iter().map(|c| (c.id, c.data)).collect(),
        accounts: accounts
            .into_iter()
            .map(|a| (a.data.connection.clone(), a.data))
            .collect(),
        late: automation::load(records, org).await?.late,
    })
}

impl Seen {
    fn chat(&self, f: &Follower) -> Option<&Chat> {
        f.chat.as_ref().and_then(|c| self.chats.get(c))
    }

    fn reach(&self, f: &Follower, now: i64) -> (&'static str, &'static str) {
        let ready = self
            .accounts
            .get(&f.connection)
            .is_some_and(|a| a.ready("message"));
        reach(f, self.chat(f), ready, self.late, now)
    }

    fn json(&self, r: &Row<Follower>, now: i64) -> Value {
        let (reach, reason) = self.reach(&r.data, now);
        let mut v = r.json();
        v["reach"] = json!(reach);
        v["reason"] = json!(reason);
        let closes = self
            .chat(&r.data)
            .map(|c| c.last_in + if self.late { 7 * DAY } else { DAY })
            .filter(|at| *at > now);
        v["windowClosesAt"] = json!(closes.map(instant));
        v["account"] = json!(self.accounts.get(&r.data.connection).map(Account::title));
        v["limit"] = json!(chats::limit(&r.data.network));
        v
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Ask {
    /// One account's `connection`; empty for all.
    pub account: String,
    /// Part of a name or handle.
    pub search: String,
    /// now, by_hand or none.
    pub reach: String,
    /// following or left.
    pub state: String,
    /// chat or file.
    pub source: String,
    pub page: Option<usize>,
}

/// One page of the list (50), with each account's figures and how many can be written to now.
pub async fn list(records: &Records, org: &str, q: &Ask) -> ApiResult<Value> {
    gather(records, org).await?;
    let mut filter = doc! {};
    for (k, v) in [
        ("data.connection", &q.account),
        ("data.state", &q.state),
        ("data.sources", &q.source),
    ] {
        if !v.is_empty() {
            filter.insert(k, v);
        }
    }
    let all = store::find::<Follower>(records, org, filter).await?;
    let search = q.search.trim().to_lowercase();
    let now = now_ms();
    let s = seen(records, org, &all).await?;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut shown = Vec::new();
    for r in &all {
        let (reach, _) = s.reach(&r.data, now);
        let found = search.is_empty()
            || r.data.name.to_lowercase().contains(&search)
            || r.data.handle.to_lowercase().contains(&search);
        if !found {
            continue;
        }
        *counts.entry(reach).or_default() += 1;
        if q.reach.is_empty() || q.reach == reach {
            shown.push(r);
        }
    }
    let page = q.page.unwrap_or(1).max(1);
    let rows: Vec<Value> = shown
        .iter()
        .skip((page - 1) * PAGE)
        .take(PAGE)
        .map(|r| s.json(r, now))
        .collect();
    Ok(json!({
        "followers": rows, "total": shown.len(), "pageSize": PAGE, "counts": counts,
        "accounts": figures(records, org, &s, now).await?,
    }))
}

/// Each account that can send direct messages or has people on its list.
async fn figures(records: &Records, org: &str, s: &Seen, now: i64) -> ApiResult<Vec<Value>> {
    let all = store::find::<Follower>(records, org, doc! {}).await?;
    let mut by: BTreeMap<&str, Vec<&Follower>> = BTreeMap::new();
    for r in &all {
        by.entry(&r.data.connection).or_default().push(&r.data);
    }
    let reads = store::some::<Read>(records, org, doc! {}, doc! { "at": -1 }, 0, 200).await?;
    let mut out = Vec::new();
    for a in accounts::all(records, org).await? {
        let a = &a.data;
        let mine = by.get(a.connection.as_str()).map_or(&[][..], Vec::as_slice);
        if !a.can.message && mine.is_empty() {
            continue;
        }
        let here = |f: &&&Follower| f.state == "following";
        let reachable = mine.iter().filter(|f| s.reach(f, now).0 == "now").count();
        let left = mine
            .iter()
            .filter(|f| f.left_at.is_some_and(|l| l > now - 30 * DAY))
            .count();
        let last = reads.iter().find(|r| r.data.connection == a.connection);
        out.push(json!({
            "connection": a.connection, "network": a.network, "name": a.title(), "picture": a.picture,
            "followers": a.followers, "listed": mine.iter().filter(here).count(), "reachable": reachable,
            "left30Days": left, "canMessage": a.ready("message"),
            "lastFile": last.map(Row::json),
        }));
    }
    Ok(out)
}

// ---- A file of followers ----

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Person {
    /// The @username.
    pub handle: String,
    pub name: String,
    /// The profile's address.
    pub url: String,
    /// When they started following (ISO 8601), if the file says.
    pub followed_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Import {
    /// The account's `connection`.
    pub account: String,
    pub file_name: String,
    /// Up to 20,000 people.
    pub people: Vec<Person>,
    /// The file is the whole list now: people of an earlier file who are not in it left.
    pub replace: bool,
}

pub async fn import(records: &Records, org: &str, i: &Import, by: &str) -> ApiResult<Value> {
    let account = accounts::of(records, org, &i.account).await?.data;
    if i.people.is_empty() || i.people.len() > FILE_MOST {
        return Err(fields(&[(
            "people",
            "The file has to name 1 to 20,000 people",
        )]));
    }
    let mut known: HashMap<String, String> = HashMap::new();
    let mine = doc! { "data.connection": &account.connection };
    for r in store::find::<Follower>(records, org, mine).await? {
        known.insert(r.id, r.data.state);
    }
    let coll = records.db.collection::<Document>(FOLLOWERS);
    let now = now_ms();
    let (mut added, mut returned, mut skipped) = (0, 0, 0);
    let mut listed = HashSet::new();
    for p in &i.people {
        let handle = plain(if p.handle.trim().is_empty() {
            &p.url
        } else {
            &p.handle
        });
        let fine = !handle.is_empty()
            && handle.chars().count() <= 100
            && handle
                .chars()
                .all(|c| c.is_alphanumeric() || "._-".contains(c));
        if !fine || !listed.insert(handle.clone()) {
            skipped += 1;
            continue;
        }
        let id = id_of(org, &account.connection, &handle, "");
        match known.get(&id).map(String::as_str) {
            None => added += 1,
            Some("left") => returned += 1,
            Some(_) => {}
        }
        let url = super::web(&json!(p.url.trim())).unwrap_or_default();
        let followed = parse_instant(p.followed_at.trim());
        let insert = doc! {
            "by": by, "at": now, "data.connection": &account.connection, "data.network": &account.network,
            "data.handle": &handle, "data.person": "", "data.picture": "", "data.doNotMessage": false,
            "data.lastMessaged": 0_i64, "data.messagesSent": 0_i64, "data.chat": null, "data.name": cut(&p.name, 100),
            "data.url": &url, "data.followedAt": followed,
        };
        let set = doc! { "data.state": "following", "data.leftAt": null, "updated": now };
        let update = doc! {
            "$setOnInsert": insert, "$set": set, "$addToSet": { "data.sources": "file" }, "$inc": { "rev": 1 },
        };
        coll.update_one(doc! { "_id": &id, "orgId": org }, update)
            .upsert(true)
            .await?;
    }
    let mut left = 0;
    if i.replace {
        let named: HashSet<String> = listed
            .iter()
            .map(|h| id_of(org, &account.connection, h, ""))
            .collect();
        let gone: Vec<&String> = known
            .iter()
            .filter(|(id, state)| *state == "following" && !named.contains(*id))
            .map(|(id, _)| id)
            .collect();
        let filter = doc! { "_id": { "$in": &gone }, "orgId": org, "data.sources": "file", "data.state": "following" };
        let set = doc! { "$set": { "data.state": "left", "data.leftAt": now, "updated": now }, "$inc": { "rev": 1 } };
        left = coll.update_many(filter, set).await?.modified_count;
    }
    let read = Read {
        connection: account.connection.clone(),
        network: account.network.clone(),
        file_name: cut(&i.file_name, 200),
        found: i64::try_from(i.people.len()).unwrap_or(0),
        added,
        returned,
        left: i64::try_from(left).unwrap_or(0),
        skipped,
    };
    Ok(store::add(records, org, read, by).await?.json())
}

pub async fn reads(records: &Records, org: &str) -> ApiResult<Value> {
    let rows = store::some::<Read>(records, org, doc! {}, doc! { "at": -1 }, 0, 50).await?;
    Ok(json!({ "reads": rows.iter().map(Row::json).collect::<Vec<_>>() }))
}

// ---- One person ----

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Change {
    /// Never message this person from here.
    pub do_not_message: bool,
}

pub async fn change(records: &Records, org: &str, id: &str, c: &Change) -> ApiResult<Value> {
    let no = c.do_not_message;
    let row = store::change::<Follower>(records, org, id, |f| f.do_not_message = no).await?;
    Ok(row.json())
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Message {
    /// {name}, {first_name}, {handle} and {business} are filled in.
    pub text: String,
}

fn check_text(network: &str, text: &str) -> ApiResult<()> {
    chats::check_text(network, text, "").map_err(|why| fields(&[("text", why)]))
}

fn note(f: &Row<Follower>, text: &str, way: &str, who: &str) -> Note {
    Note {
        follower: f.id.clone(),
        connection: f.data.connection.clone(),
        network: f.data.network.clone(),
        handle: f.data.handle.clone(),
        name: f.data.name.clone(),
        text: text.to_owned(),
        way: way.into(),
        sender: who.to_owned(),
        ..Note::default()
    }
}

async fn sent_to(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let now = now_ms();
    store::change::<Follower>(records, org, id, |f| {
        f.last_messaged = now;
        f.messages_sent += 1;
    })
    .await?;
    Ok(())
}

/// Writes to one person now, through their chat.
pub async fn message(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    m: &Message,
    who: &Viewer,
) -> ApiResult<Value> {
    let f = store::get::<Follower>(records, org, id).await?;
    check_text(&f.data.network, &m.text)?;
    let s = seen(records, org, std::slice::from_ref(&f)).await?;
    let (reach, reason) = s.reach(&f.data, now_ms());
    let Some(chat) = f.data.chat.as_deref().filter(|_| reach == "now") else {
        return Err(conflict(why(reason)));
    };
    let send = Send {
        text: m.text.clone(),
        ..Send::default()
    };
    let action = chats::send(records, org, origin, chat, &send, who).await?;
    let mut n = note(
        &f,
        action["text"].as_str().unwrap_or(&m.text),
        "direct",
        &who.email,
    );
    n.status = "sent".into();
    n.finished = now_ms();
    n.action = action["id"].as_str().map(str::to_owned);
    let n = store::add(records, org, n, &who.email).await?;
    sent_to(records, org, id).await?;
    Ok(json!({ "message": n.json(), "action": action }))
}

/// Notes a message somebody wrote in the network's own app.
pub async fn by_hand(
    records: &Records,
    org: &str,
    id: &str,
    m: &Message,
    by: &str,
) -> ApiResult<Value> {
    let f = store::get::<Follower>(records, org, id).await?;
    check_text(&f.data.network, &m.text)?;
    if f.data.do_not_message {
        return Err(conflict(why("do_not_message")));
    }
    let mut n = note(&f, &m.text, "by_hand", by);
    n.status = "sent".into();
    n.finished = now_ms();
    let n = store::add(records, org, n, by).await?;
    sent_to(records, org, id).await?;
    Ok(json!({ "message": n.json(), "profile": f.data.url }))
}

/// What a reason means, for a person.
pub fn why(reason: &str) -> &'static str {
    match reason {
        "never_wrote" => {
            "This person never wrote to the account: write to them in the network's app."
        }
        "window_closed" => {
            "The network takes no message this long after the person's last one: write in its app."
        }
        "account_not_ready" => {
            "The account cannot send direct messages: look at its connection in Integrations."
        }
        "opted_out" => "This person wants no automatic messages.",
        "do_not_message" => "This person is marked not to be messaged.",
        "left" => "This person does not follow the account any more.",
        "too_soon" => "This person got a message a short while ago.",
        "already_queued" => "A message to this person is waiting already.",
        "daily_limit" => "The account sent as many messages today as it may.",
        "switched_off" => "Messages to many are switched off in the settings.",
        _ => "This person cannot be written to now.",
    }
}

// ---- Many at once ----

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Bulk {
    /// Followers from list_followers.
    pub ids: Vec<String>,
    /// {name}, {first_name}, {handle} and {business} are filled in for each person.
    pub text: String,
    /// Only says who would get it and who not.
    pub dry_run: bool,
}

async fn sent_today(records: &Records, org: &str, connection: &str, now: i64) -> ApiResult<i64> {
    let filter = doc! { "data.connection": connection, "data.way": { "$ne": "by_hand" }, "$or": [
        { "data.status": "sent", "data.finished": { "$gt": now - DAY } }, { "data.status": "queued" },
    ] };
    store::count::<Note>(records, org, filter).await
}

/// Queues one message to each person who can get it now; says how many were left out and why.
pub async fn bulk(records: &Records, org: &str, b: &Bulk, by: &str) -> ApiResult<Value> {
    let s: Settings = settings(records, org, SETTINGS).await?;
    if !s.bulk_enabled {
        return Err(refuse(why("switched_off")));
    }
    let most = usize::try_from(s.bulk_max).unwrap_or(0);
    if b.ids.is_empty() || b.ids.len() > most {
        return Err(fields(&[("ids", format!("Pick 1 to {most} people"))]));
    }
    if b.text.trim().is_empty() || b.text.trim().chars().count() > 1000 {
        return Err(fields(&[(
            "text",
            "Write the message, at most 1000 characters",
        )]));
    }
    let rows = store::find::<Follower>(records, org, doc! { "_id": { "$in": &b.ids } }).await?;
    let ctx = seen(records, org, &rows).await?;
    let now = now_ms();
    let waiting: HashSet<String> =
        store::find::<Note>(records, org, doc! { "data.status": "queued" })
            .await?
            .into_iter()
            .map(|n| n.data.follower)
            .collect();
    let mut used: HashMap<String, i64> = HashMap::new();
    let mut left_out: BTreeMap<&str, usize> = BTreeMap::new();
    let mut picked = Vec::new();
    for f in &rows {
        let (reach, mut reason) = ctx.reach(&f.data, now);
        if reach == "now" {
            let today = match used.get(&f.data.connection) {
                Some(n) => *n,
                None => sent_today(records, org, &f.data.connection, now).await?,
            };
            reason = if ctx.chat(&f.data).is_some_and(|c| c.stopped) {
                "opted_out"
            } else if f.data.last_messaged > now - s.person_gap_days * DAY {
                "too_soon"
            } else if waiting.contains(&f.id) {
                "already_queued"
            } else if today >= s.account_daily_limit {
                "daily_limit"
            } else {
                used.insert(f.data.connection.clone(), today + 1);
                picked.push(f);
                continue;
            };
        }
        *left_out.entry(reason).or_default() += 1;
    }
    let missing = b.ids.len() - rows.len();
    if missing > 0 {
        *left_out.entry("gone").or_default() += missing;
    }
    let batch = uuid::Uuid::new_v4().simple().to_string();
    if !b.dry_run {
        for (n, f) in picked.iter().enumerate() {
            let mut m = note(f, b.text.trim(), "bulk", by);
            m.status = "queued".into();
            m.batch = Some(batch.clone());
            m.due = now + i64::try_from(n).unwrap_or(0) * s.bulk_gap_seconds * 1000;
            store::add(records, org, m, by).await?;
        }
    }
    let left: Vec<Value> = left_out
        .into_iter()
        .map(|(reason, count)| json!({ "reason": reason, "count": count, "text": why(reason) }))
        .collect();
    Ok(json!({
        "batch": (!b.dry_run).then_some(batch), "queued": picked.len(), "leftOut": left, "dryRun": b.dry_run,
        "minutes": (i64::try_from(picked.len()).unwrap_or(0) * s.bulk_gap_seconds + 59) / 60,
    }))
}

/// Stops what of one send has not gone out yet.
pub async fn cancel(records: &Records, org: &str, batch: &str) -> ApiResult<Value> {
    let filter = doc! { "orgId": org, "data.batch": batch, "data.status": "queued" };
    let set = doc! { "$set": { "data.status": "cancelled", "data.finished": now_ms(), "updated": now_ms() }, "$inc": { "rev": 1 } };
    let done = records
        .db
        .collection::<Document>(NOTES)
        .update_many(filter, set)
        .await?;
    Ok(json!({ "cancelled": done.modified_count }))
}

async fn finish(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    reason: &str,
    error: &str,
    action: Option<String>,
) -> ApiResult<()> {
    let now = now_ms();
    store::change::<Note>(records, org, id, |n| {
        n.status = status.into();
        n.reason = reason.into();
        n.error = error.into();
        n.finished = now;
        n.action.clone_from(&action);
    })
    .await?;
    Ok(())
}

/// Every minute: the queued messages that are due go out, if the person can still get one.
pub async fn send_due(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let due = doc! { "data.status": "queued", "data.due": { "$lte": now } };
    let notes = store::some::<Note>(records, org, due, doc! { "data.due": 1 }, 0, AT_ONCE).await?;
    if notes.is_empty() {
        return Ok(());
    }
    let s: Settings = settings(records, org, SETTINGS).await?;
    for n in notes {
        let Some(f) = store::seek::<Follower>(records, org, &n.data.follower).await? else {
            finish(records, org, &n.id, "skipped", "gone", "", None).await?;
            continue;
        };
        let ctx = seen(records, org, std::slice::from_ref(&f)).await?;
        let (reach, reason) = ctx.reach(&f.data, now);
        let reason = if !s.bulk_enabled {
            "switched_off"
        } else if reach != "now" {
            reason
        } else if ctx.chat(&f.data).is_some_and(|c| c.stopped) {
            "opted_out"
        } else {
            ""
        };
        if !reason.is_empty() {
            finish(records, org, &n.id, "skipped", reason, "", None).await?;
            continue;
        }
        let who = Viewer {
            email: n.data.sender.clone(),
            manager: true,
        };
        let send = Send {
            text: n.data.text.clone(),
            ..Send::default()
        };
        let chat = f.data.chat.clone().unwrap_or_default();
        match chats::send(records, org, "", &chat, &send, &who).await {
            Ok(a) => {
                let action = a["id"].as_str().map(str::to_owned);
                finish(records, org, &n.id, "sent", "", "", action).await?;
                sent_to(records, org, &f.id).await?;
            }
            Err(e) => finish(records, org, &n.id, "failed", "refused", &e.message, None).await?,
        }
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct LogAsk {
    /// queued, sent, failed, skipped or cancelled.
    pub status: String,
    /// direct, bulk or by_hand.
    pub way: String,
    /// One send's `batch`.
    pub batch: String,
    pub account: String,
    pub page: Option<u64>,
}

/// The log of messages to followers, newest first, 50 a page.
pub async fn log(records: &Records, org: &str, q: &LogAsk) -> ApiResult<Value> {
    let mut filter = doc! {};
    for (k, v) in [
        ("data.status", &q.status),
        ("data.way", &q.way),
        ("data.batch", &q.batch),
        ("data.connection", &q.account),
    ] {
        if !v.is_empty() {
            filter.insert(k, v);
        }
    }
    let total = store::count::<Note>(records, org, filter.clone()).await?;
    let skip = (q.page.unwrap_or(1).max(1) - 1) * PAGE as u64;
    let rows =
        store::some::<Note>(records, org, filter, doc! { "at": -1 }, skip, PAGE as i64).await?;
    let mut out = Vec::new();
    for r in &rows {
        let mut v = r.json();
        v["dueAt"] = json!((r.data.due > 0).then(|| instant(r.data.due)));
        v["finishedAt"] = json!((r.data.finished > 0).then(|| instant(r.data.finished)));
        v["reasonText"] = json!((!r.data.reason.is_empty()).then(|| why(&r.data.reason)));
        out.push(v);
    }
    Ok(json!({ "messages": out, "total": total, "pageSize": PAGE }))
}

pub fn check_settings(s: &Settings) -> ApiResult<()> {
    let mut problems = Vec::new();
    let out = |v: i64, lo: i64, hi: i64| v < lo || v > hi;
    if out(s.bulk_max, 1, 500) {
        problems.push(("bulkMax", "From 1 to 500"));
    }
    if out(s.bulk_gap_seconds, 5, 3600) {
        problems.push(("bulkGapSeconds", "From 5 to 3600 seconds"));
    }
    if out(s.person_gap_days, 0, 365) {
        problems.push(("personGapDays", "From 0 to 365 days"));
    }
    if out(s.account_daily_limit, 1, 1000) {
        problems.push(("accountDailyLimit", "From 1 to 1000"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(fields(&problems))
    }
}

pub async fn save_settings(
    records: &Records,
    org: &str,
    s: &Settings,
    by: &str,
) -> ApiResult<Value> {
    check_settings(s)?;
    keep_settings(records, org, SETTINGS, s, by).await?;
    Ok(json!(s))
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;
type At = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/social/followers", get(list_route))
        .route("/o/{org}/social/followers/import", post(import_route))
        .route("/o/{org}/social/followers/imports", get(reads_route))
        .route("/o/{org}/social/followers/bulk", post(bulk_route))
        .route("/o/{org}/social/followers/messages", get(log_route))
        .route(
            "/o/{org}/social/followers/settings",
            get(settings_route).put(save_settings_route),
        )
        .route(
            "/o/{org}/social/followers/batches/{batch}/cancel",
            post(cancel_route),
        )
        .route("/o/{org}/social/followers/{id}", post(change_route))
        .route(
            "/o/{org}/social/followers/{id}/message",
            post(message_route),
        )
        .route(
            "/o/{org}/social/followers/{id}/by-hand",
            post(by_hand_route),
        )
}

async fn list_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Ask>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(list(&st.records, &org, &q).await?))
}

async fn import_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Import>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(import(&st.records, &org, &i, &who.email).await?))
}

async fn reads_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(reads(&st.records, &org).await?))
}

async fn bulk_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Bulk>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(bulk(&st.records, &org, &b, &who.email).await?))
}

async fn log_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<LogAsk>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(log(&st.records, &org, &q).await?))
}

async fn settings_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    let s: Settings = settings(&st.records, &org, SETTINGS).await?;
    Ok(Json(json!(s)))
}

async fn save_settings_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Settings>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        save_settings(&st.records, &org, &s, &who.email).await?,
    ))
}

async fn cancel_route(State(st): State<AppState>, h: HeaderMap, Path((org, batch)): At) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(cancel(&st.records, &org, &batch).await?))
}

async fn change_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(c): Json<Change>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(change(&st.records, &org, &id, &c).await?))
}

async fn message_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(m): Json<Message>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let origin = st.cfg.public_origin.trim_end_matches('/');
    Ok(Json(
        message(&st.records, &org, origin, &id, &m, &who).await?,
    ))
}

async fn by_hand_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(m): Json<Message>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(by_hand(&st.records, &org, &id, &m, &who.email).await?))
}

// ---- MCP tools ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct OneArgs {
    /// A follower from list_followers.
    id: String,
    message: Message,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ChangeArgs {
    id: String,
    change: Change,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct BatchArgs {
    /// The `batch` a message to many answered with.
    batch: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

fn as_person(c: &ToolCall) -> Viewer {
    Viewer {
        email: c.actor.email.clone(),
        manager: true,
    }
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_followers",
            "People of the social accounts (from their direct messages and follower files), 50 a page, with who can be written to now, by hand or not at all and why, and each account's figures.",
            |c: ToolCall, q: Ask| async move { list(&c.state.records, &c.org, &q).await },
        ),
        McpTool::write(
            "import_followers",
            "Brings a follower list of one account (handles, names, profile addresses) that the business downloaded from the network; with replace, people not in it are marked as left.",
            |c: ToolCall, i: Import| async move { import(&c.state.records, &c.org, &i, &c.actor.email).await },
        ),
        McpTool::read(
            "list_follower_imports",
            "The follower files brought in: how many were found, added, came back, left and were skipped.",
            |c: ToolCall, _: Nothing| async move { reads(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "set_follower_do_not_message",
            "Marks a follower never to be messaged from here, or takes the mark away.",
            |c: ToolCall, a: ChangeArgs| async move { change(&c.state.records, &c.org, &a.id, &a.change).await },
        ),
        McpTool::write(
            "message_follower",
            "Sends one direct message to a follower who can be written to now.",
            |c: ToolCall, a: OneArgs| async move {
                let who = as_person(&c);
                message(&c.state.records, &c.org, "", &a.id, &a.message, &who).await
            },
        )
        .confirmed(),
        McpTool::write(
            "note_follower_message_by_hand",
            "Notes a message somebody wrote to a follower in the network's own app.",
            |c: ToolCall, a: OneArgs| async move {
                by_hand(&c.state.records, &c.org, &a.id, &a.message, &c.actor.email).await
            },
        ),
        McpTool::write(
            "message_followers",
            "One message to many followers, sent one by one with the pauses and limits of the settings; dry_run says who would get it.",
            |c: ToolCall, b: Bulk| async move { bulk(&c.state.records, &c.org, &b, &c.actor.email).await },
        )
        .confirmed(),
        McpTool::write(
            "cancel_follower_messages",
            "Stops what of one message to many has not gone out yet.",
            |c: ToolCall, a: BatchArgs| async move { cancel(&c.state.records, &c.org, &a.batch).await },
        ),
        McpTool::read(
            "list_follower_messages",
            "The log of messages to followers: sent, waiting, failed and left out with the reason.",
            |c: ToolCall, q: LogAsk| async move { log(&c.state.records, &c.org, &q).await },
        ),
        McpTool::read(
            "get_follower_settings",
            "Whether messages to many may be sent, how many at once, the pauses and the daily limit per account.",
            |c: ToolCall, _: Nothing| async move {
                let s: Settings = settings(&c.state.records, &c.org, SETTINGS).await?;
                Ok(json!(s))
            },
        ),
        McpTool::write(
            "save_follower_settings",
            "Changes the settings of messages to followers.",
            |c: ToolCall, s: Settings| async move {
                save_settings(&c.state.records, &c.org, &s, &c.actor.email).await
            },
        ),
    ]
}
