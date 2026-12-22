//! Outside sources: mail, chat, code and tools of other servers that Intel reads through the organization's own
//! connections in Integrations. Intel holds no key. A reading goes out as `intel.connection-requests.created`;
//! Integrations does it with the connection of that kind and answers with `integrations.connection-answers.created`,
//! whose `source` is `intel.connection-requests:<id>`. What comes back is kept as entries of the index (portal
//! `outside`), found, quoted and checked for orders like every other record.
//!
//! A source has a schedule (every few hours, or by hand), a progress (waiting, reading, done, failed) and the last
//! ten runs. An entry is for owners and admins only unless the source is shared with everyone.

use crate::audit;
use crate::files;
use crate::index::{self, Entry, docs};
use crate::known::{OUTSIDE, OUTSIDE_POLICY};
use crate::reach::{Reach, managers_only, viewer};
use crate::rules;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::seal::token;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

pub const SOURCES: &str = "_outside";
pub const ASKS: &str = "_outside_asks";
/// What Integrations says about a request.
pub const HEARD: &str = "integrations.connection-answers.created";
/// Integrations does not do a request older than 35 seconds, so nobody waits longer.
const WAIT: Duration = Duration::from_secs(32);
const POLL: Duration = Duration::from_millis(100);
/// A reading that took longer than this is given up; another may start.
const STUCK_MS: i64 = 3 * 60_000;
/// Until a source may be read again by hand.
const SOON_MS: i64 = 30_000;
const HOUR_MS: i64 = 3_600_000;
const RUNS: usize = 10;
/// At most this many entries from one reading.
const MOST: usize = 100;
/// Characters of one entry's text.
const TEXT: usize = 8_000;

/// What a source reads, as people choose it.
pub const KINDS: [(&str, &str, &str, &str); 5] = [
    (
        "gmail",
        "Gmail",
        "gmail.search",
        "Mail found by words like label:inbox newer_than:7d.",
    ),
    (
        "slack",
        "Slack channel",
        "slack.history",
        "The newest messages of one public channel.",
    ),
    (
        "github-issues",
        "GitHub issues",
        "github.issues",
        "Open issues and pull requests of one repository, like dashapp-cloud/platform.",
    ),
    (
        "github-readme",
        "GitHub README",
        "github.readme",
        "The README of one repository.",
    ),
    (
        "mcp",
        "MCP server tool",
        "mcp.call",
        "What one reading tool of an outside MCP server answers.",
    ),
];

fn kind_info(
    kind: &str,
) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    KINDS.iter().find(|k| k.0 == kind)
}

/// The module of the index entries: one per family of sources.
fn module_of(kind: &str) -> &'static str {
    match kind {
        "gmail" => "gmail",
        "slack" => "slack",
        "mcp" => "mcp",
        _ => "github",
    }
}

fn table(db: &Database) -> Collection<Document> {
    db.collection(SOURCES)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    table(db)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "createdAt": 1 })
                .build(),
        )
        .await?;
    let keep = mongodb::options::IndexOptions::builder()
        .expire_after(Duration::from_secs(86_400))
        .build();
    db.collection::<Document>(ASKS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(keep)
                .build(),
        )
        .await?;
    Ok(())
}

pub fn now() -> i64 {
    DateTime::now().timestamp_millis()
}

fn text(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

fn number(d: &Document, key: &str) -> i64 {
    d.get_i64(key)
        .or_else(|_| d.get_i32(key).map(i64::from))
        .unwrap_or(0)
}

/* -------------------------------- asking -------------------------------- */

/// Why a request has no answer: what Integrations or the provider said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl From<Refused> for ApiError {
    fn from(Refused(why): Refused) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, why)
    }
}

/// Asks one kind of work (`slack.channels`, `gmail.search` ...) and waits for the answer's `data`. `connection` names
/// one connection of Integrations; without it the default of the kind's slot answers.
pub async fn ask(
    records: &Records,
    org: &str,
    kind: &str,
    connection: &str,
    args: Value,
    by: &str,
) -> Result<Value, Refused> {
    if !records.events {
        return Err(Refused(
            "Integrations is not reachable here: this portal runs without events.".into(),
        ));
    }
    let trouble = |e: mongodb::error::Error| {
        tracing::error!(error = %e, "a connection request could not be stored");
        Refused("Something went wrong. Try again.".into())
    };
    let asks = records.db.collection::<Document>(ASKS);
    let id = token(12);
    let values =
        json!({ "status": "queued", "kind": kind, "connection": connection, "args": args });
    asks.insert_one(
        doc! { "_id": &id, "orgId": org, "kind": kind, "request": values.to_string(),
        "status": "queued", "at": DateTime::now() },
    )
    .await
    .map_err(trouble)?;
    let data = json!({ "id": id, "title": kind, "values": values, "changed": [], "source": null });
    let ev = Envelope::new(
        "intel.connection-requests.created",
        "intel",
        org,
        by,
        0,
        data,
    );
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await
        .map_err(trouble)?;
    records.outbox_ready.notify_one();
    let end = tokio::time::Instant::now() + WAIT;
    loop {
        let row = asks
            .find_one(doc! { "_id": &id })
            .await
            .map_err(trouble)?
            .unwrap_or_default();
        match row.get_str("status").unwrap_or_default() {
            "answered" => {
                return serde_json::from_str(row.get_str("answer").unwrap_or("null"))
                    .map_err(|_| Refused("The answer was unreadable. Try again.".into()));
            }
            "failed" => {
                let why = row.get_str("error").unwrap_or_default();
                return Err(Refused(if why.is_empty() {
                    "The connection could not do this.".into()
                } else {
                    why.to_owned()
                }));
            }
            _ => {}
        }
        if tokio::time::Instant::now() >= end {
            return Err(Refused(
                "Integrations did not answer in time. Check the connection there and try again."
                    .into(),
            ));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Keeps Integrations' answer to one of this portal's requests.
pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != HEARD {
        return Ok(());
    }
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix("intel.connection-requests:"))
    else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let set = if v["status"] == "completed" {
        doc! { "status": "answered", "answer": v["data"].to_string() }
    } else {
        let why = v["error"]
            .as_str()
            .unwrap_or("The connection could not do this.");
        doc! { "status": "failed", "error": why }
    };
    let which = doc! { "_id": id, "orgId": &ev.org_id, "status": "queued" };
    records
        .db
        .collection::<Document>(ASKS)
        .update_one(which, doc! { "$set": set })
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/* ------------------------------- the sources ------------------------------ */

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    /// gmail, slack, github-issues, github-readme or mcp. Fixed once the source is made.
    pub kind: String,
    /// A name people know it by, 2 to 60 characters.
    pub name: String,
    /// The id of a connection in Integrations; empty for the default of its kind.
    #[serde(default)]
    pub connection: String,
    /// Gmail: the words to search for. Slack: the channel id. GitHub: owner/repository. MCP: the tool's name.
    pub target: String,
    /// MCP only: the tool's arguments as JSON text (an object).
    #[serde(default)]
    pub arguments: String,
    /// How often it is read: 0 (only by hand), 1, 6, 24 or 168 hours.
    #[serde(default)]
    pub every_hours: i64,
    /// admins (owners and admins find it) or everyone.
    #[serde(default)]
    pub shared: String,
}

fn wrong(field: &str, why: &str) -> ApiError {
    let mut errors = FieldErrors::new();
    errors.insert(field.into(), why.into());
    ApiError::invalid(errors)
}

fn repo_ok(s: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    s.split_once('/').is_some_and(|(o, r)| part(o) && part(r))
}

fn channel_ok(s: &str) -> bool {
    (8..=16).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The input with clean words, or what is wrong with it.
pub fn checked(input: &Input) -> ApiResult<Input> {
    let mut i = input.clone();
    i.name = rules::title_of(&i.name, 60);
    i.connection = i.connection.trim().to_owned();
    i.target = i.target.trim().to_owned();
    i.arguments = i.arguments.trim().to_owned();
    i.shared = if i.shared.trim().is_empty() {
        "admins".into()
    } else {
        i.shared.trim().to_owned()
    };
    if kind_info(&i.kind).is_none() {
        return Err(wrong("kind", "Choose what to read."));
    }
    if i.name.chars().count() < 2 {
        return Err(wrong("name", "Give it a name of at least 2 characters."));
    }
    if i.connection.len() > 40
        || !i
            .connection
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(wrong("connection", "That is not the id of a connection."));
    }
    let bad = match i.kind.as_str() {
        "gmail" if i.target.is_empty() || i.target.chars().count() > 200 => {
            Some("Write the words to search for, at most 200 characters.")
        }
        "slack" if !channel_ok(&i.target) => Some("Choose the channel."),
        "github-issues" | "github-readme" if !repo_ok(&i.target) => {
            Some("Write the repository like dashapp-cloud/platform.")
        }
        "mcp" if i.target.is_empty() || i.target.chars().count() > 100 => {
            Some("Write the name of the tool.")
        }
        _ => None,
    };
    if let Some(why) = bad {
        return Err(wrong("target", why));
    }
    if i.kind == "mcp" && !i.arguments.is_empty() {
        let ok = serde_json::from_str::<Value>(&i.arguments).is_ok_and(|v| v.is_object());
        if !ok || i.arguments.chars().count() > 2_000 {
            return Err(wrong(
                "arguments",
                "Write the arguments as a JSON object, like {\"limit\": 20}.",
            ));
        }
    } else if i.kind != "mcp" {
        i.arguments.clear();
    }
    if ![0, 1, 6, 24, 168].contains(&i.every_hours) {
        return Err(wrong("everyHours", "Choose how often it is read."));
    }
    if !["admins", "everyone"].contains(&i.shared.as_str()) {
        return Err(wrong("shared", "Choose who finds it."));
    }
    Ok(i)
}

fn shape(d: &Document) -> Value {
    let runs: Vec<Value> = d
        .get_array("runs")
        .map(|a| {
            a.iter()
                .filter_map(Bson::as_document)
                .map(|r| json!({ "at": number(r, "at"), "count": number(r, "count"), "error": text(r, "error"), "seconds": number(r, "seconds") }))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "id": text(d, "_id"), "kind": text(d, "kind"), "name": text(d, "name"), "connection": text(d, "connection"),
        "target": text(d, "target"), "arguments": text(d, "arguments"), "everyHours": number(d, "everyHours"),
        "shared": text(d, "shared"), "on": d.get_bool("on").unwrap_or(true), "status": text(d, "status"),
        "error": text(d, "error"), "startedAt": number(d, "startedAt"), "doneAt": number(d, "doneAt"),
        "count": number(d, "count"), "runs": runs, "createdBy": text(d, "createdBy"),
    })
}

pub async fn list(s: &AppState, reach: &Reach) -> ApiResult<Value> {
    managers_only(reach)?;
    let rows: Vec<Document> = table(&s.records.db)
        .find(doc! { "org": &reach.org })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let kinds: Vec<Value> = KINDS
        .iter()
        .map(|(id, label, _, hint)| json!({ "id": id, "label": label, "hint": hint }))
        .collect();
    Ok(
        json!({ "sources": rows.iter().map(shape).collect::<Vec<_>>(), "kinds": kinds, "events": s.records.events }),
    )
}

async fn one(db: &Database, org: &str, id: &str) -> ApiResult<Document> {
    table(db)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("There is no such source."))
}

pub async fn create(db: &Database, reach: &Reach, input: &Input) -> ApiResult<Value> {
    managers_only(reach)?;
    let i = checked(input)?;
    let total = table(db)
        .count_documents(doc! { "org": &reach.org })
        .await?;
    if total >= 20 {
        return Err(ApiError::conflict(
            json!({ "error": "An organization has at most 20 outside sources." }),
        ));
    }
    let id = token(12);
    let d = doc! {
        "_id": &id, "org": &reach.org, "kind": &i.kind, "name": &i.name, "connection": &i.connection, "target": &i.target,
        "arguments": &i.arguments, "everyHours": i.every_hours, "shared": &i.shared, "on": true, "status": "idle",
        "error": "", "startedAt": 0_i64, "doneAt": 0_i64, "count": 0_i64, "runs": [], "createdBy": &reach.email,
        "createdAt": DateTime::now(),
    };
    table(db).insert_one(&d).await?;
    audit::note(db, reach, "outside-added", &i.name).await;
    Ok(shape(&d))
}

pub async fn update(db: &Database, reach: &Reach, id: &str, input: &Input) -> ApiResult<Value> {
    managers_only(reach)?;
    let old = one(db, &reach.org, id).await?;
    if text(&old, "kind") != input.kind {
        return Err(wrong(
            "kind",
            "What a source reads cannot change. Make another one.",
        ));
    }
    let i = checked(input)?;
    let set = doc! {
        "name": &i.name, "connection": &i.connection, "target": &i.target, "arguments": &i.arguments,
        "everyHours": i.every_hours, "shared": &i.shared,
    };
    table(db)
        .update_one(doc! { "_id": id, "org": &reach.org }, doc! { "$set": set })
        .await?;
    // What was read keeps the old wording of who may find it until the next reading: write it again now.
    if text(&old, "shared") != i.shared {
        let admins = i.shared == "admins";
        let filter = doc! { "org": &reach.org, "portal": OUTSIDE, "record": { "$regex": format!("^{id}:") } };
        docs(db)
            .update_many(filter, doc! { "$set": { "adminsOnly": admins } })
            .await?;
        index::passages(db)
            .update_many(doc! { "org": &reach.org, "portal": OUTSIDE, "doc": { "$regex": format!("\\|{id}:") } }, doc! { "$set": { "adminsOnly": admins } })
            .await?;
    }
    audit::note(db, reach, "outside-changed", &i.name).await;
    Ok(shape(&one(db, &reach.org, id).await?))
}

/// Takes what a source read out of the index for good.
async fn forget_entries(db: &Database, org: &str, id: &str) -> ApiResult<u64> {
    let rows: Vec<Document> = docs(db)
        .find(doc! { "org": org, "portal": OUTSIDE, "record": { "$regex": format!("^{id}:") } })
        .projection(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let ids: Vec<String> = rows.iter().map(|d| text(d, "_id")).collect();
    files::forget(db, &ids).await?;
    Ok(ids.len() as u64)
}

pub async fn remove(db: &Database, reach: &Reach, id: &str) -> ApiResult<Value> {
    managers_only(reach)?;
    let d = one(db, &reach.org, id).await?;
    table(db)
        .delete_one(doc! { "_id": id, "org": &reach.org })
        .await?;
    let gone = forget_entries(db, &reach.org, id).await?;
    audit::note(db, reach, "outside-removed", &text(&d, "name")).await;
    Ok(json!({ "id": id, "removed": gone }))
}

pub async fn switch(db: &Database, reach: &Reach, id: &str, on: bool) -> ApiResult<Value> {
    managers_only(reach)?;
    let d = one(db, &reach.org, id).await?;
    let set = if on {
        doc! { "on": true }
    } else {
        doc! { "on": false, "status": "idle", "count": 0_i64 }
    };
    table(db)
        .update_one(doc! { "_id": id, "org": &reach.org }, doc! { "$set": set })
        .await?;
    if !on {
        forget_entries(db, &reach.org, id).await?;
    }
    let action = if on { "outside-on" } else { "outside-off" };
    audit::note(db, reach, action, &text(&d, "name")).await;
    Ok(shape(&one(db, &reach.org, id).await?))
}

/* ------------------------------- the reading ------------------------------ */

/// One thing a source read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub record: String,
    pub title: String,
    pub fields: Vec<(String, String, String)>,
    pub at: i64,
}

fn s(v: &Value) -> String {
    match v {
        Value::String(t) => t.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn field(key: &str, label: &str, v: &str) -> Option<(String, String, String)> {
    let t = v.trim();
    (!t.is_empty()).then(|| (key.to_owned(), label.to_owned(), t.to_owned()))
}

fn short(t: &str, max: usize) -> String {
    t.chars().take(max).collect()
}

/// What Integrations answered, as entries. `name` is the source's name; `at` the moment it was read.
pub fn items_of(kind: &str, name: &str, target: &str, data: &Value, at: i64) -> Vec<Item> {
    let list = || data["items"].as_array().into_iter().flatten().take(MOST);
    match kind {
        "gmail" => list()
            .filter(|m| m["automated"] != json!(true))
            .map(|m| {
                let subject = s(&m["subject"]);
                let from = format!("{} <{}>", s(&m["name"]), s(&m["from"]));
                let to = m["to"]
                    .as_array()
                    .map(|a| a.iter().map(s).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default();
                Item {
                    record: s(&m["id"]),
                    title: if subject.is_empty() {
                        "Mail without a subject".into()
                    } else {
                        subject
                    },
                    fields: [
                        field("from", "From", &from),
                        field("to", "To", &to),
                        field("body", "Mail", &short(&s(&m["text"]), TEXT)),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                    at: m["at"].as_i64().unwrap_or(at),
                }
            })
            .collect(),
        "slack" => list()
            .filter(|m| m["event"] != json!(true) && !s(&m["text"]).is_empty())
            .map(|m| {
                let body = s(&m["text"]);
                let ts = s(&m["ts"]);
                let secs = ts.split('.').next().and_then(|t| t.parse::<i64>().ok());
                Item {
                    record: ts,
                    title: rules::title_of(&body, 80),
                    fields: [
                        field("who", "From", &s(&m["who"])),
                        field("body", "Message", &short(&body, TEXT)),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                    at: secs.map_or(at, |t| t * 1000),
                }
            })
            .collect(),
        "github-issues" => list()
            .map(|i| {
                let kind = if i["pull"] == json!(true) {
                    "Pull request"
                } else {
                    "Issue"
                };
                Item {
                    record: s(&i["number"]),
                    title: format!("#{} {}", s(&i["number"]), s(&i["title"])),
                    fields: [
                        field("kind", "Kind", kind),
                        field("state", "State", &s(&i["state"])),
                        field("author", "Author", &s(&i["author"])),
                        field("body", "Text", &short(&s(&i["body"]), TEXT)),
                        field("link", "Link", &s(&i["url"])),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                    at,
                }
            })
            .collect(),
        "github-readme" => vec![Item {
            record: "readme".into(),
            title: format!("README of {target}"),
            fields: field("body", "README", &short(&s(&data["text"]), TEXT))
                .into_iter()
                .collect(),
            at,
        }],
        _ => vec![Item {
            record: "result".into(),
            title: format!("{name}: {}", s(&data["tool"])),
            fields: field("body", "Answer", &short(&s(&data["text"]), TEXT))
                .into_iter()
                .collect(),
            at,
        }],
    }
    .into_iter()
    .filter(|i| !i.record.is_empty() && !i.fields.is_empty())
    .collect()
}

fn args_of(d: &Document) -> Value {
    let target = text(d, "target");
    match text(d, "kind").as_str() {
        "gmail" => json!({ "query": target, "limit": 30 }),
        "slack" => json!({ "channel": target }),
        "mcp" => {
            let given = serde_json::from_str::<Value>(&text(d, "arguments")).unwrap_or(json!({}));
            json!({ "tool": target, "arguments": given })
        }
        _ => {
            let (owner, repo) = target.split_once('/').unwrap_or_default();
            json!({ "owner": owner, "repo": repo })
        }
    }
}

/// Puts the items into the index as the source's entries, and takes out those the source no longer shows.
async fn keep(db: &Database, d: &Document, items: &[Item], began: i64) -> Result<u64, String> {
    let (org, id) = (text(d, "org"), text(d, "_id"));
    let kind = text(d, "kind");
    let admins = text(d, "shared") != "everyone";
    for item in items {
        let entry = Entry {
            org: org.clone(),
            portal: OUTSIDE.into(),
            module: module_of(&kind).into(),
            record: format!("{id}:{}", item.record),
            title: rules::scrub(&rules::title_of(&item.title, 120)),
            where_text: text(d, "name"),
            admins_only: admins,
            policy: OUTSIDE_POLICY.into(),
            fields: item
                .fields
                .iter()
                .map(|(k, l, t)| (k.clone(), l.clone(), rules::scrub(&rules::plain(t))))
                .collect(),
            at: item.at.max(began),
            ..Entry::default()
        };
        index::put(db, &entry).await.map_err(|e| e.to_string())?;
    }
    // What this reading did not bring is gone from the source.
    let seen: Vec<String> = items.iter().map(|i| format!("{id}:{}", i.record)).collect();
    let stale: Vec<Document> = docs(db)
        .find(doc! { "org": &org, "portal": OUTSIDE, "deleted": false, "record": { "$regex": format!("^{id}:"), "$nin": &seen } })
        .projection(doc! { "_id": 1 })
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let gone: Vec<String> = stale.iter().map(|d| text(d, "_id")).collect();
    files::forget(db, &gone).await.map_err(|e| e.message)?;
    Ok(items.len() as u64)
}

/// Reads one source now. Returns what it came to; the source keeps its progress.
pub async fn read(records: &Records, org: &str, id: &str, by: &str) -> Result<u64, String> {
    let db = &records.db;
    let began = now();
    // One reading at a time: a claim that nobody finished for a while is given up.
    let claim = table(db)
        .find_one_and_update(
            doc! { "_id": id, "org": org, "on": true, "$or": [
                { "status": { "$ne": "syncing" } }, { "startedAt": { "$lt": began - STUCK_MS } },
            ] },
            doc! { "$set": { "status": "syncing", "startedAt": began, "error": "" } },
        )
        .await
        .map_err(|e| e.to_string())?
        .ok_or("It is being read already, or it is switched off.")?;
    let (kind, name, target) = (
        text(&claim, "kind"),
        text(&claim, "name"),
        text(&claim, "target"),
    );
    let asked = match kind_info(&kind) {
        Some((_, _, work, _)) => ask(
            records,
            org,
            work,
            &text(&claim, "connection"),
            args_of(&claim),
            by,
        )
        .await
        .map_err(|r| r.0),
        None => Err("This kind of source is not read.".to_owned()),
    };
    let outcome = match asked {
        Ok(data) => {
            keep(
                db,
                &claim,
                &items_of(&kind, &name, &target, &data, began),
                began,
            )
            .await
        }
        Err(why) => Err(why),
    };
    let done = now();
    let (count, error) = match &outcome {
        Ok(n) => (i64::try_from(*n).unwrap_or(i64::MAX), String::new()),
        Err(why) => (number(&claim, "count"), short(why, 300)),
    };
    let run =
        doc! { "at": done, "count": count, "error": &error, "seconds": (done - began) / 1000 };
    let set = if error.is_empty() {
        doc! { "status": "done", "error": "", "doneAt": done, "count": count }
    } else {
        doc! { "status": "failed", "error": &error }
    };
    table(db)
        .update_one(
            doc! { "_id": id, "org": org },
            doc! { "$set": set, "$push": { "runs": { "$each": [run], "$position": 0, "$slice": RUNS as i32 } } },
        )
        .await
        .map_err(|e| e.to_string())?;
    outcome
}

/// Starts a reading by hand and gives back the source as it stands. The reading goes on in the background.
pub async fn sync_now(s: &AppState, reach: &Reach, id: &str) -> ApiResult<Value> {
    managers_only(reach)?;
    let d = one(&s.records.db, &reach.org, id).await?;
    if !d.get_bool("on").unwrap_or(true) {
        return Err(ApiError::conflict(
            json!({ "error": "Switch the source on first." }),
        ));
    }
    let busy = ["syncing", "waiting"].contains(&text(&d, "status").as_str())
        && number(&d, "startedAt") > now() - STUCK_MS;
    if busy || now() - number(&d, "doneAt") < SOON_MS && text(&d, "status") == "done" {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "It was read a moment ago. Wait half a minute.",
        ));
    }
    let (records, org, by) = (s.records.clone(), reach.org.clone(), reach.email.clone());
    let sid = id.to_owned();
    // Claimed here, so the answer already says "syncing" and a second click cannot start another reading.
    table(&s.records.db)
        .update_one(
            doc! { "_id": id, "org": &reach.org },
            doc! { "$set": { "status": "waiting", "startedAt": now() } },
        )
        .await?;
    tokio::spawn(async move {
        // `read` claims from "waiting" as well: it is any status but a fresh "syncing".
        if let Err(why) = read(&records, &org, &sid, &by).await {
            tracing::warn!(error = %why, source = %sid, "an outside source could not be read");
        }
    });
    audit::note(&s.records.db, reach, "outside-read", &text(&d, "name")).await;
    Ok(shape(&one(&s.records.db, &reach.org, id).await?))
}

/// The schedule: the sources that are due, the oldest first, a few at a time.
pub async fn due(records: Records) -> Result<(), String> {
    let n = now();
    let rows: Vec<Document> = table(&records.db)
        .find(doc! { "on": true, "everyHours": { "$gt": 0 }, "status": { "$ne": "syncing" } })
        .sort(doc! { "doneAt": 1 })
        .limit(50)
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let mut started = 0;
    for d in rows {
        let every = number(&d, "everyHours") * HOUR_MS;
        let last = number(&d, "doneAt").max(number(&d, "startedAt"));
        // A source that failed is tried again after an hour, not at every turn.
        let wait = if text(&d, "status") == "failed" {
            every.min(HOUR_MS)
        } else {
            every
        };
        if last + wait > n || started >= 5 {
            continue;
        }
        started += 1;
        let _ = read(
            &records,
            &text(&d, "org"),
            &text(&d, "_id"),
            "intel@schedule",
        )
        .await;
    }
    Ok(())
}

pub fn schedules() -> Vec<Schedule> {
    vec![Schedule::every(
        "intel.outside",
        Duration::from_secs(600),
        due,
    )]
}

/// The organization is gone: so are its sources.
pub async fn forget_org(db: &Database, org: &str) -> mongodb::error::Result<()> {
    table(db).delete_many(doc! { "org": org }).await?;
    db.collection::<Document>(ASKS)
        .delete_many(doc! { "orgId": org })
        .await?;
    Ok(())
}

/* --------------------------------- routes --------------------------------- */

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/intel/outside", get(list_route).post(create_route))
        .route("/o/{org}/intel/outside/channels", get(channels_route))
        .route(
            "/o/{org}/intel/outside/{id}",
            put(update_route).delete(remove_route),
        )
        .route("/o/{org}/intel/outside/{id}/switch", put(switch_route))
        .route("/o/{org}/intel/outside/{id}/sync", post(sync_route))
}

async fn list_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(list(&s, &reach).await?))
}

async fn create_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Input>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(create(&s.records.db, &reach, &body).await?),
    ))
}

async fn update_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Input>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(update(&s.records.db, &reach, &id, &body).await?))
}

async fn remove_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(remove(&s.records.db, &reach, &id).await?))
}

#[derive(Debug, Deserialize)]
struct SwitchBody {
    on: bool,
}

async fn switch_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<SwitchBody>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(switch(&s.records.db, &reach, &id, body.on).await?))
}

async fn sync_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(sync_now(&s, &reach, &id).await?))
}

#[derive(Debug, Default, Deserialize)]
struct ChannelQuery {
    #[serde(default)]
    connection: String,
}

/// The channels of the workspace, for choosing one (the lookup `integrations.slack.channels`).
pub async fn channels(s: &AppState, reach: &Reach, connection: &str) -> ApiResult<Value> {
    managers_only(reach)?;
    let data = ask(
        &s.records,
        &reach.org,
        "slack.channels",
        connection.trim(),
        json!({}),
        &reach.email,
    )
    .await?;
    let items: Vec<Value> = data["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["private"] != json!(true))
        .map(|c| json!({ "id": c["id"], "name": c["name"] }))
        .collect();
    Ok(json!({ "channels": items, "team": data["team"] }))
}

async fn channels_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<ChannelQuery>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(channels(&s, &reach, &q.connection).await?))
}
