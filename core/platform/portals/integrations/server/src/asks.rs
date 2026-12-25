//! What a person in Communications wants done at a provider right now (`communications.provider-requests.created`):
//! look at the Slack workspace, read or manage a channel, see how the WhatsApp number stands, send a template for
//! approval, connect a mailbox. Each request is done once, however often its event comes,
//! and answered with `integrations.provider-answers.created`. Communications checks who may ask; the keys stay here.
//!
//! Nothing is tried twice: the person waits for the answer and decides.

use crate::store::{self, Conn};
use crate::webhooks::{expires, expiry};
use crate::{Integrations, calls, dispatch, mailbox_work, slack_work, slot_status, whatsapp_work};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::time::Duration;

pub const REQUESTS: &str = "communications.provider-requests.created";
const ANSWER: &str = "integrations.provider-answers.created";
/// The kinds of connection Communications sends through, whose state its dashboard shows.
const CHANNELS: [&str; 5] = ["email", "whatsapp", "sms", "voice", "chat"];
const FROM: &str = "communications";
/// Requests that were taken on; they forget themselves.
const TAKEN: &str = "_provider_asks";
const KEEP: Duration = Duration::from_secs(24 * 3600);
/// The person gave up waiting by then, and may have asked again.
const STALE_MS: i64 = 35_000;

pub async fn init(db: &mongodb::Database) -> mongodb::error::Result<()> {
    expires(db, TAKEN).await
}

/// True for the first event of a request.
async fn taken(records: &Records, org: &str, source: &str) -> Result<bool, String> {
    let row = doc! { "_id": format!("{org}:{source}"), "org": org, "expireAt": expiry(KEEP) };
    let done = records
        .db
        .collection::<Document>(TAKEN)
        .insert_one(row)
        .await;
    match done {
        Ok(_) => Ok(true),
        Err(e) if store::duplicate(&e) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// The connections of an organization that Communications may use.
pub fn shared(org: &str) -> Document {
    let portals = [
        doc! { "portals": { "$exists": false } },
        doc! { "portals": Bson::Null },
        doc! { "portals": { "$size": 0 } },
        doc! { "portals": FROM },
    ];
    doc! { "org": org, "$or": portals.to_vec() }
}

async fn connection(ext: &Integrations, records: &Records, org: &str) -> Result<Conn, String> {
    let found = dispatch::pick(records, org, FROM, "Communications", "chat").await?;
    let conn = store::open(&ext.vault, &found)?;
    if conn.provider.id == "slack" {
        Ok(conn)
    } else {
        Err(format!(
            "This works with Slack, and the organization's chat goes through {}.",
            conn.provider.name
        ))
    }
}

async fn run(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
    values: &serde_json::Map<String, Value>,
) -> Result<Value, String> {
    if dispatch::age_ms(ev) > STALE_MS {
        return Err("The request waited too long and was not done. Try again.".into());
    }
    let kind = values
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let args = values.get("args").unwrap_or(&Value::Null);
    if let Some(what) = kind.strip_prefix("whatsapp.") {
        let _turn = ext.asking.clone().acquire_owned().await;
        return whatsapp_work::run(ext, records, &ev.org_id, what, args).await;
    }
    if let Some(what) = kind.strip_prefix("mailbox.") {
        return mailbox_work::run(ext, records, ev, what, args).await;
    }
    if kind == "connections.status" {
        let mut all = slot_status::overview(&records.db, &ev.org_id).await;
        let items = all.as_mut().map_err(|e| e.message.clone())?;
        items.retain(|s| CHANNELS.iter().any(|c| s["slot"] == *c));
        for item in items.iter_mut() {
            let slot = item["slot"].as_str().unwrap_or_default().to_owned();
            let choices = slot_status::choices(&records.db, &ev.org_id, &slot, FROM).await;
            item["choices"] = json!(choices.map_err(|e| e.message)?);
        }
        return Ok(json!({ "items": items }));
    }
    let Some(what) = kind.strip_prefix("slack.") else {
        return Err("Integrations does not know this request.".into());
    };
    let conn = connection(ext, records, &ev.org_id).await?;
    let _turn = ext.asking.clone().acquire_owned().await;
    calls::logged(
        records,
        &conn,
        &format!("Slack {what}"),
        slack_work::run(&ext.ctx, &conn, what, args),
    )
    .await
}

pub async fn on_request(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
) -> Result<(), String> {
    if ev.source != FROM {
        return Ok(());
    }
    let Some(values) = dispatch::queued(ev) else {
        return Ok(());
    };
    let source = source_ref(ev).ok_or("the event has no record id")?;
    if !taken(records, &ev.org_id, &source).await? {
        return Ok(());
    }
    // `secret`: what was said in a channel is for the one who asked, not for every portal that hears events.
    let back = match run(ext, records, ev, &values).await {
        Ok(data) => json!({ "status": "completed", "data": data, "secret": true }),
        Err(e) => {
            json!({ "status": "failed", "error": crate::http::truncate(&e, 300), "secret": true })
        }
    };
    dispatch::reply(records, ev, ANSWER, &source, "Provider answer", back).await
}
