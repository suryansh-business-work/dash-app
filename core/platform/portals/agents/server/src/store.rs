//! What the bots keep beside the portal's records: the drawn steps of each bot, the chats and their transcript, the
//! runs, the inbox of messages still to be answered, the event log and each organization's settings. Times are
//! milliseconds; only fields a TTL index reads are dates.

use crate::flow::{Graph, Vars};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc, to_document};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

pub const FLOWS: &str = "bot_flows";
/// Changes of a published bot that customers do not see yet.
pub const DRAFTS: &str = "bot_drafts";
pub const CHATS: &str = "bot_chats";
pub const LINES: &str = "bot_transcript";
pub const RUNS: &str = "bot_runs";
pub const INBOX: &str = "bot_inbox";
pub const LOG: &str = "bot_log";
/// One row for every time a step asked the model.
pub const AI: &str = "bot_ai";
/// Until when each person has seen the chats that wait.
pub const SEEN: &str = "bot_seen";
pub const SETTINGS: &str = "bot_settings";

/// The event log keeps this many days.
pub const LOG_DAYS: i64 = 180;
/// What the model steps took is kept this many days.
pub const AI_DAYS: i64 = 400;
/// A dealt-with message is remembered this many days, so the same one sent again is not answered twice.
pub const INBOX_DAYS: i64 = 30;
/// A quiet time without an end: until a person gives the chat back.
pub const FOREVER: i64 = 4_102_444_800_000;
pub const HOUR_MS: i64 = 3_600_000;

pub fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

/// Milliseconds that never repeat in this process, so what is written in order is read in order.
pub fn tick() -> i64 {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let now = now_ms();
    LAST.fetch_max(now - 1, Ordering::SeqCst);
    LAST.fetch_add(1, Ordering::SeqCst) + 1
}

pub fn iso(ms: i64) -> Option<String> {
    (ms > 0)
        .then(|| DateTime::from_millis(ms).try_to_rfc3339_string().ok())
        .flatten()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// One person on one business number.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Chat {
    #[serde(rename = "_id")]
    pub key: String,
    pub org_id: String,
    /// The id in addresses: the digits of both numbers.
    pub id: String,
    pub number: String,
    pub phone: String,
    pub connection: String,
    pub name: String,
    /// When the person last wrote: free text is allowed for 24 hours from here.
    pub last_in: i64,
    pub last_at: i64,
    pub last_text: String,
    pub last_by: String,
    /// The bot that ran last, for its quiet hours.
    pub bot: String,
    /// Bots stay quiet until then (0: they answer; [`FOREVER`]: until the chat is given back).
    pub quiet_until: i64,
    /// handover, person, paused or limit.
    pub quiet_why: String,
    pub quiet_by: String,
    /// The person wrote or was handed over and no person answered yet.
    pub waiting: bool,
    /// Since when (0: nobody waits).
    pub waiting_since: i64,
    /// Why: handover (a bot gave the chat away), message (they wrote while bots are quiet), failed (the bot stopped on
    /// a fault or on its limit) or lost (it did not understand the answers).
    pub waiting_why: String,
    /// The open `handovers` record.
    pub handover: String,
    pub seq: i64,
    /// Counts every change, so two writers never overwrite each other.
    pub rev: i64,
    pub lock_until: i64,
    pub lock_by: String,
}

impl Chat {
    /// Somebody looked after the chat, or a bot goes on in it: it leaves the queue.
    pub fn served(&mut self) {
        self.waiting = false;
        self.waiting_since = 0;
        self.waiting_why.clear();
    }

    pub fn quiet(&self, now: i64) -> bool {
        self.quiet_until > now
    }

    pub fn json(&self, now: i64) -> Value {
        json!({
            "id": self.id, "number": self.number, "phone": self.phone, "name": self.name,
            "lastInAt": iso(self.last_in), "lastAt": iso(self.last_at), "lastText": self.last_text, "lastBy": self.last_by,
            "quiet": self.quiet(now),
            "quietUntil": (self.quiet(now) && self.quiet_until < FOREVER).then(|| iso(self.quiet_until)).flatten(),
            "quietWhy": if self.quiet(now) { self.quiet_why.as_str() } else { "" },
            "quietBy": if self.quiet(now) { self.quiet_by.as_str() } else { "" },
            "waiting": self.waiting, "waitingSince": iso(self.waiting_since), "waitingWhy": self.waiting_why,
            "freeTextUntil": (self.last_in + crate::flow::WINDOW_MS > now).then(|| iso(self.last_in + crate::flow::WINDOW_MS)).flatten(),
        })
    }
}

/// Kept as JSON text: the names hold dots (`contact.name`).
mod as_text {
    use crate::flow::Vars;
    use serde::{Deserialize, Deserializer, Serializer, ser::Error};

    pub fn serialize<S: Serializer>(vars: &Vars, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&serde_json::to_string(vars).map_err(S::Error::custom)?)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vars, D::Error> {
        Ok(serde_json::from_str(&String::deserialize(d)?).unwrap_or_default())
    }
}

/// One walk of a bot with one person.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub chat: String,
    pub number: String,
    pub phone: String,
    pub name: String,
    pub bot: String,
    pub bot_name: String,
    pub test: bool,
    /// message or person.
    pub started_by: String,
    pub starter: String,
    /// running, waiting-reply, waiting-delay, completed, failed or cancelled.
    pub status: String,
    /// The step it is at.
    pub node: String,
    #[serde(with = "as_text")]
    pub vars: Vars,
    /// The steps as they were when it started (JSON): a later change of the bot does not move it.
    pub graph: String,
    pub steps: i64,
    pub tries: i64,
    /// How often its model step started, to stop one that never comes back.
    pub attempts: i64,
    pub due_at: i64,
    /// It was due while a person had the chat; it goes on when the chat is given back.
    pub held: bool,
    pub started_at: i64,
    pub updated_at: i64,
    pub ended_at: i64,
    /// Why it ended.
    pub result: String,
    pub error: String,
    pub rev: i64,
    /// Every step it was at, once, for the report.
    pub seen: Vec<String>,
    /// The person did not answer its last question in time.
    pub quit: bool,
}

pub const ACTIVE: [&str; 3] = ["running", "waiting-reply", "waiting-delay"];

impl Run {
    pub fn active(&self) -> bool {
        ACTIVE.contains(&self.status.as_str())
    }

    pub fn end(&mut self, status: &str, result: &str, now: i64) {
        status.clone_into(&mut self.status);
        result.clone_into(&mut self.result);
        self.ended_at = now;
        self.due_at = 0;
    }

    /// The answers it saved, without the variables every run has.
    pub fn answers(&self) -> Vec<(String, String)> {
        self.vars
            .iter()
            .filter(|(k, _)| !crate::flow::BUILT_IN.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id, "chat": self.chat.split_once('|').map_or("", |(_, id)| id), "number": self.number, "phone": self.phone,
            "name": self.name, "bot": self.bot, "botName": self.bot_name, "test": self.test, "startedBy": self.started_by,
            "starter": self.starter, "status": self.status, "steps": self.steps, "result": self.result, "error": self.error,
            "startedAt": iso(self.started_at), "updatedAt": iso(self.updated_at), "endedAt": iso(self.ended_at),
            "dueAt": iso(self.due_at),
        })
    }
}

/// One line of a chat: a message in, a message out, or a note of what happened.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Line {
    #[serde(rename = "_id")]
    pub key: String,
    pub org_id: String,
    pub chat: String,
    pub seq: i64,
    pub at: i64,
    /// contact, bot, person, system (an opt-out notice) or note.
    pub by: String,
    pub who: String,
    pub kind: String,
    pub text: String,
    pub choices: Vec<crate::flow::Choice>,
    pub media_url: String,
    pub media_type: String,
    pub run: String,
    /// The `messages` record of something sent.
    pub message: String,
}

/// Something a chat still has to deal with.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    #[serde(rename = "_id")]
    pub key: String,
    pub org_id: String,
    pub chat: String,
    /// message or start.
    pub kind: String,
    /// new, done or failed.
    pub state: String,
    pub order: i64,
    pub tries: i64,
    pub text: String,
    pub reply_id: String,
    pub media_url: String,
    pub media_type: String,
    pub message_kind: String,
    pub at: i64,
    pub name: String,
    pub connection: String,
    /// A start: the bot and who started it.
    pub bot: String,
    pub by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expire_at: Option<DateTime>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LogRow {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub at: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub note: String,
    pub bot: String,
    pub bot_name: String,
    pub number: String,
    pub phone: String,
    pub name: String,
    pub chat: String,
    pub run: String,
    pub by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expire_at: Option<DateTime>,
}

pub fn expiry(days: i64) -> Option<DateTime> {
    Some(DateTime::from_millis(now_ms() + days * 24 * HOUR_MS))
}

pub fn chats(r: &Records) -> Collection<Chat> {
    r.db.collection(CHATS)
}
pub fn runs(r: &Records) -> Collection<Run> {
    r.db.collection(RUNS)
}
pub fn lines(r: &Records) -> Collection<Line> {
    r.db.collection(LINES)
}
pub fn inbox(r: &Records) -> Collection<Item> {
    r.db.collection(INBOX)
}
pub fn log(r: &Records) -> Collection<LogRow> {
    r.db.collection(LOG)
}

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let keys = |d: Document| IndexModel::builder().keys(d).build();
    let expires = || {
        IndexModel::builder()
            .keys(doc! { "expireAt": 1 })
            .options(IndexOptions::builder().expire_after(Duration::ZERO).build())
            .build()
    };
    let db = &records.db;
    let on = |name: &str| db.collection::<Document>(name);
    on(CHATS)
        .create_indexes([
            keys(doc! { "orgId": 1, "lastAt": -1 }),
            keys(doc! { "orgId": 1, "waiting": 1, "lastAt": -1 }),
            keys(doc! { "orgId": 1, "waiting": 1, "waitingSince": 1 }),
        ])
        .await?;
    on(LINES)
        .create_indexes([
            keys(doc! { "chat": 1, "seq": -1 }),
            keys(doc! { "run": 1, "seq": 1 }),
            keys(doc! { "chat": 1, "at": -1 }),
        ])
        .await?;
    on(RUNS)
        .create_indexes([
            keys(doc! { "orgId": 1, "startedAt": -1 }),
            keys(doc! { "orgId": 1, "bot": 1, "startedAt": -1 }),
            keys(doc! { "status": 1, "dueAt": 1 }),
            keys(doc! { "chat": 1, "status": 1 }),
        ])
        .await?;
    on(INBOX)
        .create_indexes([keys(doc! { "state": 1, "chat": 1, "order": 1 }), expires()])
        .await?;
    on(AI)
        .create_indexes([keys(doc! { "orgId": 1, "at": -1 }), expires()])
        .await?;
    on(LOG)
        .create_indexes([keys(doc! { "orgId": 1, "at": -1 }), expires()])
        .await?;
    records
        .coll("contacts")
        .create_index(keys(doc! { "orgId": 1, "values.phone": 1 }))
        .await?;
    records
        .coll("numbers")
        .create_index(keys(doc! { "orgId": 1, "values.number": 1 }))
        .await?;
    Ok(())
}

// ---- Settings ----

/// How an organization's bots treat opt-outs and quiet hours.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// Words that stop every bot for the person, when they are the whole message.
    pub stop_words: Vec<String>,
    /// Words that let bots write to the person again.
    pub start_words: Vec<String>,
    /// The answer to a stop word ("" sends nothing).
    pub stop_text: String,
    /// The answer to a start word ("" sends nothing).
    pub start_text: String,
    /// Hours bots stay quiet after a person answers (0: until the chat is given back).
    pub takeover_hours: f64,
    /// The version read; a save of an older one is refused.
    pub version: i64,
}

impl Default for Settings {
    fn default() -> Self {
        let list = |w: &[&str]| w.iter().map(|w| (*w).to_owned()).collect();
        Self {
            stop_words: list(&["stop", "unsubscribe", "stop all"]),
            start_words: list(&["start", "unstop"]),
            stop_text: "You will get no more messages from us. Send START to get them again."
                .into(),
            start_text: "You will get our messages again.".into(),
            takeover_hours: 4.0,
            version: 0,
        }
    }
}

impl Settings {
    pub fn check(&mut self) -> ApiResult<()> {
        let mut errors = FieldErrors::new();
        for (key, list) in [
            ("stopWords", &mut self.stop_words),
            ("startWords", &mut self.start_words),
        ] {
            let mut seen = std::collections::HashSet::new();
            *list = list
                .iter()
                .map(|w| crate::flow::words(w))
                .filter(|w| !w.is_empty() && seen.insert(w.clone()))
                .collect();
            if list.len() > 20 || list.iter().any(|w| w.chars().count() > 40) {
                errors.insert(
                    key.into(),
                    "Use at most 20 words of at most 40 characters.".into(),
                );
            }
        }
        if self.stop_words.is_empty() {
            errors.insert(
                "stopWords".into(),
                "Keep at least one word people can stop messages with.".into(),
            );
        }
        if self.start_words.iter().any(|w| self.stop_words.contains(w)) {
            errors.insert(
                "startWords".into(),
                "A word cannot both stop and start messages.".into(),
            );
        }
        for (key, text) in [
            ("stopText", &mut self.stop_text),
            ("startText", &mut self.start_text),
        ] {
            *text = text.trim().to_owned();
            if text.chars().count() > 1000 {
                errors.insert(key.into(), "Use at most 1000 characters.".into());
            }
        }
        if !(0.0..=168.0).contains(&self.takeover_hours) {
            errors.insert("takeoverHours".into(), "Use 0 to 168 hours.".into());
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ApiError::invalid(errors))
        }
    }
}

pub async fn settings(records: &Records, org: &str) -> ApiResult<Settings> {
    let row = records
        .db
        .collection::<Document>(SETTINGS)
        .find_one(doc! { "_id": org })
        .await?;
    match row {
        None => Ok(Settings::default()),
        Some(mut d) => {
            d.remove("_id");
            mongodb::bson::from_document(d).map_err(|e| ApiError::internal(&e))
        }
    }
}

pub async fn save_settings(
    records: &Records,
    org: &str,
    mut next: Settings,
) -> ApiResult<Settings> {
    next.check()?;
    let was = settings(records, org).await?;
    let stale = || ApiError::conflict(json!(was));
    if was.version != next.version {
        return Err(stale());
    }
    next.version += 1;
    let mut doc = to_document(&next).map_err(|e| ApiError::internal(&e))?;
    let coll = records.db.collection::<Document>(SETTINGS);
    let saved = if was.version == 0 {
        doc.insert("_id", org);
        match coll.insert_one(doc).await {
            Ok(_) => true,
            Err(e) if duplicate(&e) => false,
            Err(e) => return Err(e.into()),
        }
    } else {
        coll.update_one(
            doc! { "_id": org, "version": was.version },
            doc! { "$set": doc },
        )
        .await?
        .matched_count
            == 1
    };
    if saved { Ok(next) } else { Err(stale()) }
}

pub fn duplicate(e: &mongodb::error::Error) -> bool {
    matches!(*e.kind, mongodb::error::ErrorKind::Write(mongodb::error::WriteFailure::WriteError(ref w)) if w.code == 11000)
}

// ---- Bots, numbers and contacts ----

pub fn text<'a>(values: &'a Map<String, Value>, key: &str) -> &'a str {
    values.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn tags<'a>(values: &'a Map<String, Value>, key: &str) -> impl Iterator<Item = &'a str> {
    values
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
}

pub fn yes(values: &Map<String, Value>, key: &str) -> bool {
    values.get(key) == Some(&Value::Bool(true))
}

pub async fn graph(records: &Records, org: &str, bot: &str) -> ApiResult<Graph> {
    let row = records
        .db
        .collection::<Document>(FLOWS)
        .find_one(doc! { "_id": format!("{org}|{bot}") })
        .await?;
    Ok(row
        .and_then(|d| d.get_str("graph").ok().map(Graph::parse))
        .unwrap_or_default())
}

pub async fn save_graph(records: &Records, org: &str, bot: &str, graph: &Graph) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(FLOWS)
        .update_one(
            doc! { "_id": format!("{org}|{bot}") },
            doc! { "$set": { "orgId": org, "bot": bot, "graph": graph.text(), "updatedAt": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// What a published bot is being changed into: only the settings that differ, and its steps.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    pub values: String,
    pub graph: String,
    pub by: String,
}

impl Changes {
    pub fn new(values: &Map<String, Value>, graph: &Graph, by: &str) -> Self {
        Self {
            values: Value::Object(values.clone()).to_string(),
            graph: graph.text(),
            by: by.to_owned(),
        }
    }

    pub fn values(&self) -> Map<String, Value> {
        serde_json::from_str(&self.values).unwrap_or_default()
    }

    pub fn graph(&self) -> Graph {
        Graph::parse(&self.graph)
    }
}

pub async fn changes(records: &Records, org: &str, bot: &str) -> ApiResult<Option<Changes>> {
    let rows = records.db.collection::<Changes>(DRAFTS);
    let row = rows.find_one(doc! { "_id": format!("{org}|{bot}") });
    Ok(row.await?)
}

pub async fn save_changes(
    records: &Records,
    org: &str,
    bot: &str,
    changes: &Changes,
) -> ApiResult<()> {
    let mut set = to_document(changes).map_err(|e| ApiError::internal(&e))?;
    set.insert("orgId", org);
    let rows = records.db.collection::<Document>(DRAFTS);
    rows.update_one(doc! { "_id": format!("{org}|{bot}") }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

pub async fn drop_changes(records: &Records, org: &str, bot: &str) -> ApiResult<()> {
    let rows = records.db.collection::<Document>(DRAFTS);
    rows.delete_one(doc! { "_id": format!("{org}|{bot}") })
        .await?;
    Ok(())
}

/// The record of `module` whose `field` is `value`.
pub async fn one_by(
    records: &Records,
    org: &str,
    module: &str,
    field: &str,
    value: &str,
) -> ApiResult<Option<RecordView>> {
    let d = records
        .coll(module)
        .find_one(doc! { "orgId": org, format!("values.{field}"): value, "deletedAt": Bson::Null })
        .sort(doc! { "createdAt": 1 })
        .await?;
    Ok(d.as_ref().map(RecordView::from_doc))
}

/// Changes a record from its newest version; `change` answers false when there is nothing to change. `None`: the
/// record is gone.
pub async fn change(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    actor: &Actor,
    change: impl Fn(&mut Map<String, Value>) -> bool,
) -> ApiResult<Option<RecordView>> {
    for _ in 0..5 {
        let Some(current) = records
            .get(org, module, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            return Ok(None);
        };
        let mut values = current.values.clone();
        if !change(&mut values) {
            return Ok(Some(current));
        }
        match records
            .update(org, module, id, &values, current.version, actor)
            .await?
        {
            Outcome::Done(r) => return Ok(Some(r)),
            Outcome::NotFound => return Ok(None),
            Outcome::Conflict(_) => {}
        }
    }
    Err(ApiError::internal(&format!(
        "{module} {id} kept changing under an update"
    )))
}

/// The organization's name, for `{{ business }}`.
pub async fn business(records: &Records, org: &str) -> ApiResult<String> {
    let row = records
        .db
        .collection::<Document>(portal_engine::tenancy::ORGS)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(row
        .and_then(|d| d.get_str("name").ok().map(str::to_owned))
        .unwrap_or_else(|| org.to_owned()))
}

pub async fn live_bots(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let rows: Vec<Document> = records
        .coll("bots")
        .find(doc! { "orgId": org, "values.status": "live", "deletedAt": Bson::Null })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(RecordView::from_doc).collect())
}
