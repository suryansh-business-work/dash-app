//! The organization's Slack workspace: its channels as records, kept like Slack has them, what is said in a channel,
//! and what the bot may do there. Owners and admins make and manage channels; who posted a message may change it or
//! take it back. Everything at Slack itself is done by Integrations ([`crate::asks`]), which has the bot's token.

use crate::asks::ask;
use crate::logs;
use crate::routes::now_ms;
use crate::rules::{self, flag, text};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const CHANNELS: &str = "slack-channels";
const MESSAGES: &str = "slack-messages";
/// What each organization's workspace said last: its name, what the bot may do, when it was read.
pub const STATE: &str = "_slack_state";
/// A workspace that was read once is read again after this long.
const EVERY_MS: i64 = 3_600_000;
const NAME_MAX: usize = 80;
const TOPIC_MAX: usize = 250;
const TEXT_MAX: usize = 4000;
/// People invited at once.
const INVITED: usize = 20;

/// What a person gives along with an action on a channel; each action reads its own part.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    /// The channel's name, without the # (create, rename).
    pub name: String,
    /// What the channel is about, shown at its top (create, topic). Empty clears it.
    pub topic: String,
    /// Only people who are invited see it (create).
    pub private: bool,
    /// Who to add, by the email address they use in Slack (invite).
    pub emails: Vec<String>,
}

fn invalid(field: &str, why: impl Into<String>) -> ApiError {
    ApiError::invalid(FieldErrors::from([(field.to_owned(), why.into())]))
}

/* -------------------------------- the workspace ------------------------------- */

async fn state(records: &Records, org: &str) -> ApiResult<Option<Document>> {
    Ok(records
        .db
        .collection::<Document>(STATE)
        .find_one(doc! { "_id": org })
        .await?)
}

/// What is known of the workspace, without asking Slack.
pub async fn workspace(records: &Records, org: &str) -> ApiResult<Value> {
    let row = state(records, org).await?.unwrap_or_default();
    let s = |key: &str| row.get_str(key).unwrap_or_default();
    let permissions: Value = serde_json::from_str(s("permissions")).unwrap_or_else(|_| json!([]));
    let at = row
        .get_datetime("readAt")
        .ok()
        .map(|d| rules::iso(d.timestamp_millis()));
    Ok(json!({
        "team": s("team"), "bot": s("bot"), "permissions": permissions, "readAt": at, "error": s("error"),
        "more": row.get_bool("more").unwrap_or(false),
    }))
}

async fn remember(records: &Records, org: &str, set: Document) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(STATE)
        .update_one(doc! { "_id": org }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

async fn channels(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    records.all(org, CHANNELS, &Map::new()).await
}

/// The record's values with what Slack says of the channel. What the organization decided (purpose, alerts, whether
/// it is in use) stays.
fn merged(was: &Map<String, Value>, c: &Value) -> Map<String, Value> {
    let mut now = was.clone();
    for (key, from) in [
        ("name", "name"),
        ("channelId", "id"),
        ("private", "private"),
        ("topic", "topic"),
        ("joined", "joined"),
        ("people", "people"),
    ] {
        if !c[from].is_null() {
            now.insert(key.into(), c[from].clone());
        }
    }
    if flag(&now, "private") {
        // Everybody who may open this portal sees the list; what a private channel is about is for its people.
        now.insert("topic".into(), Value::Null);
    }
    now.insert("archived".into(), json!(false));
    now
}

/// The same in every way that matters: an empty topic and none, "no" and not said.
fn same(a: &Map<String, Value>, b: &Map<String, Value>) -> bool {
    ["name", "channelId", "topic"]
        .iter()
        .all(|k| text(a, k) == text(b, k))
        && ["private", "joined", "archived"]
            .iter()
            .all(|k| flag(a, k) == flag(b, k))
        && rules::number(a, "people") == rules::number(b, "people")
}

/// Writes one channel as Slack has it: the record with its id, else one of that name nobody gave an id, else a new
/// one. None when another record holds the name.
async fn apply(
    records: &Records,
    org: &str,
    known: &[RecordView],
    c: &Value,
    actor: &Actor,
) -> ApiResult<Option<RecordView>> {
    let (id, name) = (
        c["id"].as_str().unwrap_or_default(),
        c["name"].as_str().unwrap_or_default(),
    );
    let found = known
        .iter()
        .find(|r| text(&r.values, "channelId") == id)
        .or_else(|| {
            known.iter().find(|r| {
                text(&r.values, "channelId").is_empty() && text(&r.values, "name") == name
            })
        });
    let wrote = match found {
        Some(r) => {
            let now = merged(&r.values, c);
            if same(&r.values, &now) {
                return Ok(Some(r.clone()));
            }
            records
                .update(org, CHANNELS, &r.id, &now, r.version, actor)
                .await
                .map(|o| match o {
                    Outcome::Done(r) | Outcome::Conflict(r) => Some(r),
                    Outcome::NotFound => None,
                })
        }
        None => {
            let empty = json!({ "active": true });
            let values = merged(empty.as_object().expect("object"), c);
            records
                .create(org, CHANNELS, &values, None, actor)
                .await
                .map(Some)
        }
    };
    match wrote {
        // The name is taken by another record, or is one this portal does not know how to write.
        Err(e) if e.status == StatusCode::UNPROCESSABLE_ENTITY => Ok(None),
        other => other,
    }
}

/// Reads the workspace and brings the list in line with it. A channel that is gone from Slack's list is marked
/// archived, but only when that list was whole and the bot may see channels of its kind.
pub async fn sync(records: &Records, org: &str, actor: &Actor) -> ApiResult<Value> {
    let seen = match ask(records, org, "slack.workspace", json!({}), actor).await {
        Ok(seen) => seen,
        Err(e) => {
            let set = doc! { "error": &e.message, "readAt": DateTime::now() };
            remember(records, org, set).await?;
            return Err(e);
        }
    };
    let s = |key: &str| seen[key].as_str().unwrap_or_default().to_owned();
    let more = seen["more"] == json!(true);
    let empty = Vec::new();
    let list = seen["channels"].as_array().unwrap_or(&empty);
    let known = channels(records, org).await?;
    let mut skipped = Vec::new();
    for c in list {
        if apply(records, org, &known, c, actor).await?.is_none() {
            skipped.push(c["name"].clone());
        }
    }
    let may = |scope: &str| {
        let all = seen["permissions"].as_array();
        all.into_iter()
            .flatten()
            .any(|p| p["scope"] == scope && p["granted"] == true)
    };
    let there: HashSet<&str> = list.iter().filter_map(|c| c["id"].as_str()).collect();
    for r in &known {
        let (id, scope) = (
            text(&r.values, "channelId"),
            if flag(&r.values, "private") {
                "groups:read"
            } else {
                "channels:read"
            },
        );
        let gone = !more && !id.is_empty() && !there.contains(id.as_str()) && may(scope);
        if gone && !flag(&r.values, "archived") {
            archived(records, org, &r.id, actor).await?;
        }
    }
    let set = doc! {
        "team": s("team"), "bot": s("bot"), "permissions": seen["permissions"].to_string(), "more": more, "error": "",
        "readAt": DateTime::now(),
    };
    remember(records, org, set).await?;
    let mut out = workspace(records, org).await?;
    out["channels"] = json!(list.len());
    out["skipped"] = json!(skipped);
    Ok(out)
}

/// Writes what Slack already did into a record, also when somebody else writes it at that moment. None when the
/// record is gone.
async fn note(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    set: &Value,
    actor: &Actor,
) -> ApiResult<Option<RecordView>> {
    let mut found = records.get(org, module, id).await?;
    for _ in 0..5 {
        let Some(r) = found.filter(|r| r.deleted_at.is_none()) else {
            break;
        };
        let mut now = r.values.clone();
        now.extend(set.as_object().cloned().unwrap_or_default());
        match records
            .update(org, module, id, &now, r.version, actor)
            .await?
        {
            Outcome::Done(r) => return Ok(Some(r)),
            Outcome::Conflict(r) => found = Some(r),
            Outcome::NotFound => break,
        }
    }
    Ok(None)
}

async fn archived(
    records: &Records,
    org: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<Option<RecordView>> {
    let set = json!({ "archived": true, "joined": false });
    note(records, org, CHANNELS, id, &set, actor).await
}

/// Reads the workspaces again that somebody read before, an hour later. One that does not answer ends the round: the
/// others would wait as long.
pub async fn sweep(records: &Records) -> ApiResult<()> {
    let due = DateTime::from_millis(now_ms() - EVERY_MS);
    let rows = records
        .db
        .collection::<Document>(STATE)
        .find(doc! { "readAt": { "$lt": due } })
        .sort(doc! { "readAt": 1 })
        .limit(50)
        .await?;
    let rows = logs::collect(rows).await?;
    let actor = Actor::person("slack@communications");
    for row in rows {
        let org = row.get_str("_id").unwrap_or_default();
        if let Err(e) = sync(records, org, &actor).await
            && e.status == StatusCode::GATEWAY_TIMEOUT
        {
            break;
        }
    }
    Ok(())
}

/* ----------------------------------- channels ---------------------------------- */

/// A channel of the organization, with its id at Slack.
async fn channel(records: &Records, org: &str, id: &str) -> ApiResult<(RecordView, String)> {
    let r = records
        .get(org, CHANNELS, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("This channel is no longer in the list."))?;
    let at = text(&r.values, "channelId");
    if at.is_empty() {
        return Err(ApiError::bad_request(
            "This channel was not found in Slack yet. Press Refresh from Slack first.",
        ));
    }
    Ok((r, at))
}

fn name_of(change: &Change) -> ApiResult<String> {
    let name = change
        .name
        .trim()
        .trim_start_matches('#')
        .trim()
        .to_lowercase();
    let fits = name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    if name.is_empty() || !fits || name.chars().count() > NAME_MAX {
        return Err(invalid(
            "name",
            "Lowercase letters, digits, - and _ (at most 80)",
        ));
    }
    Ok(name)
}

fn topic_of(change: &Change) -> ApiResult<String> {
    let topic = change.topic.trim();
    if topic.chars().count() > TOPIC_MAX {
        return Err(invalid("topic", format!("At most {TOPIC_MAX} characters")));
    }
    Ok(topic.to_owned())
}

fn emails_of(change: &Change) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for raw in change
        .emails
        .iter()
        .map(|e| e.trim())
        .filter(|e| !e.is_empty())
    {
        let Some(email) = rules::single_email(raw) else {
            return Err(invalid("emails", format!("{raw} is not an email address")));
        };
        let email = email.to_lowercase();
        if !out.contains(&email) {
            out.push(email);
        }
    }
    if out.is_empty() || out.len() > INVITED {
        return Err(invalid(
            "emails",
            format!("Enter 1 to {INVITED} email addresses"),
        ));
    }
    Ok(out)
}

/// Makes a channel in Slack and lists it here.
pub async fn create(
    records: &Records,
    org: &str,
    change: &Change,
    actor: &Actor,
) -> ApiResult<Value> {
    let args =
        json!({ "name": name_of(change)?, "topic": topic_of(change)?, "private": change.private });
    let done = ask(records, org, "slack.create", args, actor).await?;
    let known = channels(records, org).await?;
    let record = apply(records, org, &known, &done["channel"], actor).await?;
    Ok(json!({ "record": record, "note": done["note"] }))
}

/// Does one thing to a channel: join, rename, topic, invite or archive.
pub async fn act(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    change: &Change,
    actor: &Actor,
) -> ApiResult<Value> {
    let (was, at) = channel(records, org, id).await?;
    let mut args = json!({ "channel": at });
    match action {
        "join" | "archive" => {}
        "rename" => args["name"] = json!(name_of(change)?),
        "topic" => args["topic"] = json!(topic_of(change)?),
        "invite" => args["emails"] = json!(emails_of(change)?),
        _ => return Err(ApiError::not_found("There is nothing like that to do.")),
    }
    let done = ask(records, org, &format!("slack.{action}"), args, actor).await?;
    // Somebody may have written the record while Slack answered.
    let record = match action {
        "invite" => Some(was),
        "archive" => archived(records, org, id, actor).await?,
        _ => {
            let known = channels(records, org).await?;
            apply(records, org, &known, &done["channel"], actor).await?
        }
    };
    Ok(json!({ "record": record, "invited": done["invited"] }))
}

/* ----------------------------------- messages ---------------------------------- */

/// Who looks, and whether they manage the organization.
#[derive(Debug, Clone)]
pub struct Who {
    pub actor: Actor,
    pub manages: bool,
}

/// What was said in a channel, newest first, or in one thread. `mine` marks what this person may change.
pub async fn history(
    records: &Records,
    org: &str,
    id: &str,
    before: &str,
    thread: &str,
    who: &Who,
) -> ApiResult<Value> {
    let (r, at) = channel(records, org, id).await?;
    if flag(&r.values, "private") && !who.manages {
        return Err(ApiError::forbidden(
            "Only an owner or admin of the organization reads a private channel here.",
        ));
    }
    let args = json!({ "channel": at, "before": before, "thread": thread, "private": who.manages });
    let mut said = ask(records, org, "slack.history", args, &who.actor).await?;
    let empty = Vec::new();
    let refs: Vec<String> = said["items"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .filter(|m| m["ours"] == true)
        .map(|m| format!("{at}/{}", m["ts"].as_str().unwrap_or_default()))
        .collect();
    let posted = by_reference(records, org, &refs, who).await?;
    for m in said["items"].as_array_mut().into_iter().flatten() {
        let reference = format!("{at}/{}", m["ts"].as_str().unwrap_or_default());
        m["mine"] = json!(m["ours"] == true && (who.manages || posted.contains(&reference)));
    }
    Ok(json!({ "items": said["items"], "next": said["next"] }))
}

/// Those of the messages that this person posted.
async fn by_reference(
    records: &Records,
    org: &str,
    refs: &[String],
    who: &Who,
) -> ApiResult<HashSet<String>> {
    if refs.is_empty() || who.manages {
        return Ok(HashSet::new());
    }
    let filter =
        doc! { "orgId": org, "values.reference": { "$in": refs }, "createdBy": &who.actor.email };
    let found = records
        .coll(MESSAGES)
        .distinct("values.reference", filter)
        .await?;
    Ok(found
        .iter()
        .filter_map(|b| b.as_str().map(str::to_owned))
        .collect())
}

/// Changes a message the bot posted, or takes it back (`None`). Who posted it may, and owners and admins.
pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    ts: &str,
    new: Option<&str>,
    who: &Who,
) -> ApiResult<Value> {
    let (_, at) = channel(records, org, id).await?;
    let new = new.map(str::trim);
    if let Some(t) = new
        && (t.is_empty() || t.chars().count() > TEXT_MAX)
    {
        return Err(invalid(
            "text",
            format!("Write a message of at most {TEXT_MAX} characters"),
        ));
    }
    let reference = format!("{at}/{ts}");
    let row = records
        .coll(MESSAGES)
        .find_one(doc! { "orgId": org, "values.reference": &reference, "deletedAt": null })
        .await?
        .map(|d| RecordView::from_doc(&d));
    let posted = row
        .as_ref()
        .is_some_and(|r| r.created_by == who.actor.email);
    if !who.manages && !posted {
        return Err(ApiError::forbidden(
            "Only the person who posted it, an owner or an admin can change this message.",
        ));
    }
    let (kind, args) = match new {
        Some(t) => ("slack.edit", json!({ "channel": at, "ts": ts, "text": t })),
        None => ("slack.delete", json!({ "channel": at, "ts": ts })),
    };
    ask(records, org, kind, args, &who.actor).await?;
    let set = match new {
        Some(t) => json!({ "text": t, "editedAt": rules::iso(now_ms()) }),
        None => json!({ "status": "deleted", "permalink": null }),
    };
    let record = match row {
        Some(r) => note(records, org, MESSAGES, &r.id, &set, &who.actor).await?,
        None => None,
    };
    Ok(json!({ "record": record }))
}

/// A message that was taken back stays so, whatever is reported about its sending later.
pub fn is_gone(values: &Map<String, Value>) -> bool {
    text(values, "status") == "deleted"
}
