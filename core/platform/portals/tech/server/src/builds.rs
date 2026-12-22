//! Build and release notifications: a Slack channel the team picks from the list of its workspace (Integrations reads
//! the list through the Slack connection) and which events of builds, store releases and deploys are told there.
//! Tech holds no Slack key. A message goes out as `tech.slack-messages.created`; Integrations posts it through the
//! connection, tries again when Slack does not answer, and says how it went (`integrations.deliveries.*`). Every
//! message keeps a row in `tech_build_posts` for 90 days: what, where, and whether it arrived.

use crate::clock::{format, list, text};
use crate::connect;
use crate::desk::Answer;
use crate::monitors::{kept_for, whole};
use crate::routes::{field_error, manager};
use crate::{settings, store};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde_json::{Map, Value, json};

pub const POSTS: &str = "tech_build_posts";
/// What Integrations says about a message it was asked to send.
pub const HEARD: [&str; 2] = [
    "integrations.deliveries.created",
    "integrations.deliveries.updated",
];
/// The module of the organization's own versions: a deploy or a roll-back is told from its events.
pub const RELEASES: [&str; 2] = ["tech.releases.created", "tech.releases.updated"];
const SOURCE: &str = "tech.slack-messages:";
const DAYS: u64 = 90;
const SHOWN: i64 = 50;
/// The events that can be told, with the words the settings page shows.
pub const EVENTS: [(&str, &str); 8] = [
    ("build-built", "A build of an app is ready"),
    ("build-failed", "A build of an app failed"),
    ("store-sent", "A release is sent to a store"),
    ("store-rollout", "A release rolls out to more people"),
    ("store-live", "A release is live in a store"),
    (
        "store-stopped",
        "A release is rejected, halted or cancelled",
    ),
    ("deployed", "A version is deployed"),
    ("rolled-back", "A version is rolled back"),
];
/// What goes to the second channel, when there is one: the events somebody must act on.
const PROBLEMS: [&str; 3] = ["build-failed", "store-stopped", "rolled-back"];
/// What is told when nobody chose.
pub const USUAL: [&str; 5] = [
    "build-failed",
    "store-live",
    "store-stopped",
    "deployed",
    "rolled-back",
];

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(POSTS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let by_org = IndexModel::builder()
        .keys(doc! { "orgId": 1, "at": -1 })
        .build();
    db.collection::<Document>(POSTS)
        .create_indexes([kept_for(doc! { "at": 1 }, DAYS), by_org])
        .await?;
    Ok(())
}

/// Slack's id of a channel the team can post to (C…, or G… for an old private one).
pub fn channel_ok(id: &str) -> bool {
    (3..=30).contains(&id.len())
        && id.starts_with(['C', 'G'])
        && id
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

pub fn event_ok(key: &str) -> bool {
    EVENTS.iter().any(|(k, _)| *k == key)
}

/// The channels of the workspace, as Integrations lists them: `{ team, channels: [{ id, name, private, member }] }`.
pub async fn channels(records: &Records, org: &str, by: &str) -> Result<Value, ApiError> {
    Ok(connect::LINE
        .ask(records, org, "slack.channels", "", json!({}), by)
        .await?)
}

/// The two channel fields of a checked section, against the workspace: each must be in the list, and gets the name
/// Slack gives it today. Nothing is asked when notifications are off or the channels did not change.
pub async fn verify(
    records: &Records,
    org: &str,
    by: &str,
    value: &mut Value,
    old: &Value,
) -> ApiResult<()> {
    let pairs = [
        ("channelId", "channelName"),
        ("problemChannelId", "problemChannelName"),
    ];
    let changed = pairs.iter().any(|(id, _)| value[*id] != old[*id]);
    if value["enabled"] != json!(true) || !changed {
        return Ok(());
    }
    let found = channels(records, org, by).await?;
    let all = found["channels"].as_array().cloned().unwrap_or_default();
    for (id_key, name_key) in pairs {
        let id = value[id_key].as_str().unwrap_or_default().to_owned();
        if id.is_empty() {
            continue;
        }
        let Some(one) = all.iter().find(|c| c["id"] == json!(id)) else {
            return Err(field_error(
                id_key,
                "Pick a channel from the list of your Slack workspace.",
            ));
        };
        value[name_key] = json!(one["name"].as_str().unwrap_or_default());
    }
    Ok(())
}

/// The section as the organization saved it, over the defaults.
pub async fn section(records: &Records, org: &str) -> ApiResult<Value> {
    let all = settings::merged(store::settings(&records.db, org).await?.as_ref());
    Ok(all.get("builds").cloned().unwrap_or(Value::Null))
}

/// Tells the channel what happened, when notifications are on, the event is switched on and a channel is chosen.
/// Failing to ask never fails the work that happened.
pub async fn tell(records: &Records, org: &str, event: &str, title: &str, text: &str, by: &str) {
    if let Err(e) = tell_now(records, org, event, title, text, by, false).await {
        tracing::warn!(org, event, error = %e.message, "a build notification could not be queued");
    }
}

async fn tell_now(
    records: &Records,
    org: &str,
    event: &str,
    title: &str,
    text: &str,
    by: &str,
    always: bool,
) -> ApiResult<bool> {
    let s = section(records, org).await?;
    let on = s["enabled"] == json!(true)
        && s["events"]
            .as_array()
            .is_some_and(|e| e.iter().any(|k| k == event));
    let (mut id, mut name) = (word(&s, "channelId"), word(&s, "channelName"));
    if PROBLEMS.contains(&event) && !word(&s, "problemChannelId").is_empty() {
        (id, name) = (word(&s, "problemChannelId"), word(&s, "problemChannelName"));
    }
    if (!on && !always) || id.is_empty() {
        return Ok(false);
    }
    let post = token(12);
    let title: String = title.chars().take(200).collect();
    let text: String = text.chars().take(2000).collect();
    table(records)
        .insert_one(doc! {
            "_id": &post, "orgId": org, "event": event, "channel": &id, "channelName": &name, "title": &title,
            "status": "queued", "error": Bson::Null, "by": by, "at": DateTime::now(),
        })
        .await?;
    let values = json!({ "status": "queued", "channel": id, "title": title, "text": text });
    let data =
        json!({ "id": post, "title": title, "values": values, "changed": [], "source": null });
    let ev = Envelope::new("tech.slack-messages.created", "tech", org, by, 0, data);
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(true)
}

fn word(s: &Value, key: &str) -> String {
    s[key].as_str().unwrap_or_default().to_owned()
}

/// A build or a store release of an app, as `apps` says it: `kind` is `app-builds` or `app-releases`.
pub async fn about_app(records: &Records, org: &str, kind: &str, title: &str, v: &Value, by: &str) {
    let state = v["state"].as_str().unwrap_or_default();
    let event = match (kind, state) {
        ("app-builds", _) if v["status"] == "failed" => "build-failed",
        ("app-builds", _) => "build-built",
        (_, "submitted") => "store-sent",
        (_, "rolling-out") => "store-rollout",
        (_, "live") => "store-live",
        (_, "rejected" | "halted" | "cancelled") => "store-stopped",
        _ => return,
    };
    let mut lines = Vec::new();
    for (key, label) in [
        ("environment", "Environment"),
        ("track", "Track"),
        ("commit", "Commit"),
        ("why", "Why"),
        ("notes", "Notes"),
    ] {
        if let Some(t) = v[key].as_str().filter(|t| !t.is_empty()) {
            lines.push(format!(
                "{label}: {}",
                t.chars().take(300).collect::<String>()
            ));
        }
    }
    tell(records, org, event, title, &lines.join("\n"), by).await;
}

/// A version of the organization's own software, as the `releases` module says it (created or changed).
pub async fn about_release(records: &Records, ev: &Envelope) {
    let Some(v) = ev.data["values"].as_object() else {
        return;
    };
    let moved = ev.kind.ends_with(".created")
        || ev.data["changed"]
            .as_array()
            .is_some_and(|c| c.iter().any(|k| k == "status"));
    let event = match (moved, text(v, "status").as_deref()) {
        (true, Some("released")) => "deployed",
        (true, Some("rolled-back")) => "rolled-back",
        _ => return,
    };
    let release = text(v, "release").unwrap_or_default();
    let place = text(v, "environment").unwrap_or_else(|| "production".into());
    let what = if event == "deployed" {
        "deployed to"
    } else {
        "rolled back on"
    };
    let title = format!("Version {release} was {what} {place}");
    let body = [("Name", "name"), ("Notes", "notes")]
        .iter()
        .filter_map(|(label, key)| {
            Some(format!(
                "{label}: {}",
                text(v, key)?.chars().take(300).collect::<String>()
            ))
        })
        .collect::<Vec<_>>()
        .join("\n");
    tell(records, &ev.org_id, event, &title, &body, &ev.actor).await;
}

/// What Integrations says became of a message: sent, waiting for its next try, or failed.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix(SOURCE))
    else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let status = match v["status"].as_str().unwrap_or_default() {
        "sent" | "delivered" | "read" => "sent",
        "retrying" => "retrying",
        "failed" | "skipped" => "failed",
        _ => return Ok(()),
    };
    let error = v["error"].as_str().filter(|e| !e.is_empty());
    let set = doc! { "$set": { "status": status, "error": error } };
    table(records)
        .update_one(doc! { "_id": id, "orgId": &ev.org_id }, set)
        .await?;
    Ok(())
}

/// The messages told, newest first.
pub async fn posts(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = table(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "at": -1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    let word = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let items: Vec<Value> = rows
        .iter()
        .map(|d| {
            json!({ "id": word(d, "_id"), "event": word(d, "event"), "title": word(d, "title"), "channel": word(d, "channelName"),
                "status": word(d, "status"), "error": d.get_str("error").ok(), "by": word(d, "by"), "at": format(whole(d, "at")) })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// The settings page's view: the section, the events that can be told and what waits in the queue.
pub async fn overview(records: &Records, org: &str) -> ApiResult<Value> {
    let events: Vec<Value> = EVENTS
        .iter()
        .map(|(k, label)| json!({ "key": k, "label": label, "problem": PROBLEMS.contains(k) }))
        .collect();
    Ok(
        json!({ "settings": section(records, org).await?, "events": events, "posts": posts(records, org).await?["items"] }),
    )
}

/// A test message to the chosen channel, whether or not notifications are on.
pub async fn test(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    let s = section(records, org).await?;
    if word(&s, "channelId").is_empty() {
        return Err(field_error("channelId", "Pick a channel first."));
    }
    let name = portal_engine::tenancy::org_name(&records.db, org).await?;
    let text = format!(
        "{name}: this is a test of the build and release notifications. Nothing needs doing."
    );
    tell_now(
        records,
        org,
        "test",
        "Test of build notifications",
        &text,
        by,
        true,
    )
    .await?;
    Ok(json!({ "sent": true }))
}

/// Saves the section as the form would: checked, verified against the workspace, kept.
pub async fn save(records: &Records, org: &str, by: &str, input: &Value) -> ApiResult<Value> {
    let mut value = settings::check("builds", input).map_err(ApiError::invalid)?;
    let old = section(records, org).await?;
    verify(records, org, by, &mut value, &old).await?;
    store::save_section(&records.db, org, "builds", &value, by).await?;
    Ok(value)
}

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/builds";
    Router::new()
        .route(t, get(show))
        .route(&format!("{t}/channels"), get(slack_channels))
        .route(&format!("{t}/test"), post(send_test))
}

async fn show(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    manager(&s, &h, &org).await?;
    overview(&s.records, &org).await.map(Json)
}

async fn slack_channels(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let user = manager(&s, &h, &org).await?;
    channels(&s.records, &org, &user.email).await.map(Json)
}

async fn send_test(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let user = manager(&s, &h, &org).await?;
    test(&s.records, &org, &user.email).await.map(Json)
}

/// The `events` of an input as the section keeps them: known keys, each once, in the order of the list above.
pub fn chosen(o: &Map<String, Value>) -> Vec<String> {
    let given = list(o, "events");
    EVENTS
        .iter()
        .map(|(k, _)| (*k).to_owned())
        .filter(|k| given.contains(k))
        .collect()
}
