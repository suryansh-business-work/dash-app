//! What Integrations tells the flows. A WhatsApp message to one of the organization's numbers
//! (`integrations.inbound-messages.created`) goes on a run that waits for the contact's answer, else it starts the
//! flows whose trigger it fits. The portal also keeps what the flow builder offers in its lists: the provider's WhatsApp
//! templates and the organization's numbers (`integrations.templates.*`, `integrations.numbers.*`) and the mailboxes
//! mail was told of.
//!
//! A contact who writes STOP ends their runs and starts nothing; one a person took over (the "Hand over" step) is left
//! alone for a day.

use crate::automation::graph_of;
use crate::flows::keyword_route;
use crate::runs::{Hear, heard_from, start_flows, stop_for, trigger_words};
use crate::util::{instant_ms, now_ms, text_or};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};
use std::time::Duration;

pub const MESSAGE_IN: &str = "integrations.inbound-messages.created";
const TEMPLATES: &str = "_ai_wa_templates";
const NUMBERS: &str = "_ai_wa_numbers";
const MAILBOXES: &str = "_ai_mailboxes";
const TAKEOVERS: &str = "_flow_takeovers";
/// Characters of a message a flow works with.
const TEXT_MAX: usize = 4_000;
/// A person who took a chat over keeps it this long.
const TAKEOVER: Duration = Duration::from_secs(24 * 3600);
const STOP: [&str; 4] = ["stop", "unsubscribe", "cancel", "end"];

pub fn bindings() -> [&'static str; 3] {
    [
        MESSAGE_IN,
        "integrations.templates.*",
        "integrations.numbers.*",
    ]
}

/// The digits of a phone number.
pub fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// The last ten digits of a number: what a number is known by whatever its country code is written like.
pub fn tail(all: &str) -> Option<String> {
    (all.len() >= 7).then(|| all[all.len().saturating_sub(10)..].to_owned())
}

fn coll(records: &Records, name: &str) -> Collection<Document> {
    records.db.collection(name)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let by_org = IndexModel::builder().keys(doc! { "org": 1 }).build();
    for name in [TEMPLATES, NUMBERS, MAILBOXES] {
        coll(records, name).create_indexes([by_org.clone()]).await?;
    }
    let forget = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let ends = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(forget)
        .build();
    coll(records, TAKEOVERS).create_indexes([ends]).await?;
    Ok(())
}

async fn all_of(records: &Records, name: &str, org: &str) -> ApiResult<Vec<Document>> {
    let mut found = coll(records, name).find(doc! { "org": org }).await?;
    let mut all = Vec::new();
    while found.advance().await? {
        all.push(found.deserialize_current()?);
    }
    Ok(all)
}

pub async fn templates(records: &Records, org: &str) -> ApiResult<Vec<Document>> {
    all_of(records, TEMPLATES, org).await
}

/// A person took the chat of this contact over: the flows keep away for a day.
pub async fn take_over(records: &Records, org: &str, key: &str) -> ApiResult<()> {
    let until = DateTime::from_millis(now_ms() + i64::try_from(TAKEOVER.as_millis()).unwrap_or(0));
    let set = doc! { "org": org, "key": key, "expireAt": until };
    let id = doc! { "_id": format!("{org}:{key}") };
    coll(records, TAKEOVERS)
        .update_one(id, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

async fn taken_over(records: &Records, org: &str, key: &str) -> ApiResult<bool> {
    let id = doc! { "_id": format!("{org}:{key}"), "expireAt": { "$gt": DateTime::now() } };
    Ok(coll(records, TAKEOVERS).find_one(id).await?.is_some())
}

/// A mailbox mail was told of, so that a flow can pick it from a list.
pub async fn note_mailbox(records: &Records, org: &str, mailbox: &str) -> ApiResult<()> {
    let mailbox = mailbox.trim().to_lowercase();
    if mailbox.is_empty() {
        return Ok(());
    }
    let id = doc! { "_id": format!("{org}:{mailbox}") };
    let set = doc! { "org": org, "mailbox": mailbox };
    coll(records, MAILBOXES)
        .update_one(id, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

/// What the flow builder offers in its lists, for one organization.
pub async fn options(records: &Records, org: &str) -> ApiResult<Value> {
    let say = |d: &Document, key: &str| d.get_str(key).unwrap_or_default().to_owned();
    let mut templates: Vec<Value> = all_of(records, TEMPLATES, org).await?.iter().map(|t| {
        json!({ "name": say(t, "name"), "language": say(t, "language"), "status": say(t, "status"), "variables": t.get_i64("variables").unwrap_or(0) })
    }).collect();
    templates.sort_by_key(|t| t["name"].as_str().map(str::to_lowercase));
    let mut numbers: Vec<Value> = all_of(records, NUMBERS, org).await?.iter().map(|n| {
        json!({ "id": say(n, "connection"), "label": say(n, "label"), "number": say(n, "number") })
    }).collect();
    numbers.sort_by_key(|n| n["label"].as_str().map(str::to_lowercase));
    let mut mailboxes: Vec<String> = all_of(records, MAILBOXES, org)
        .await?
        .iter()
        .map(|m| say(m, "mailbox"))
        .collect();
    // The mailboxes other flows listen on count too.
    let flows = records.all(org, "flows", &Map::new()).await?;
    let listened = flows
        .iter()
        .filter_map(|f| Some(text_or(&graph_of(f).ok()?.start()?.config, "mailbox")));
    mailboxes.extend(listened.map(|m| m.to_lowercase()).filter(|m| !m.is_empty()));
    mailboxes.sort();
    mailboxes.dedup();
    let mut prompts: Vec<Value> = records
        .all(org, "prompts", &Map::new())
        .await?
        .iter()
        .filter(|p| {
            p.deleted_at.is_none()
                && text_or(&p.values, "kind") == "library"
                && text_or(&p.values, "status") == "approved"
        })
        .map(|p| json!({ "id": p.id, "title": text_or(&p.values, "title") }))
        .collect();
    prompts.sort_by_key(|p| p["title"].as_str().map(str::to_lowercase));
    Ok(
        json!({ "templates": templates, "numbers": numbers, "mailboxes": mailboxes, "prompts": prompts }),
    )
}

/// A template or a number was added, changed or removed.
pub async fn keep(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    let templates = ev.kind.starts_with("integrations.templates.");
    let Some(id) = ev.data["id"].as_str() else {
        return Ok(());
    };
    let key = doc! { "_id": format!("{}:{id}", ev.org_id) };
    let name = if templates { TEMPLATES } else { NUMBERS };
    // Only the numbers that take WhatsApp are offered.
    if ev.kind.ends_with(".deleted") || (!templates && text_or(v, "channel") != "whatsapp") {
        coll(records, name).delete_one(key).await?;
        return Ok(());
    }
    let org = ev.org_id.as_str();
    let set = if templates {
        let variables = v.get("variables").and_then(Value::as_i64).unwrap_or(0);
        doc! { "org": org, "name": text_or(v, "name"), "language": text_or(v, "language"), "status": text_or(v, "status"), "variables": variables }
    } else {
        doc! { "org": org, "connection": id, "label": text_or(v, "label"), "number": text_or(v, "number") }
    };
    coll(records, name)
        .update_one(key, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

/// The flows a message to `connection` with these words starts: the ones with keywords first, and the ones that
/// answer everything only when no keyword fits.
fn chosen<'a>(flows: &'a [RecordView], connection: &str, said: &str) -> Vec<&'a RecordView> {
    let listens = |f: &&RecordView| {
        let v = &f.values;
        let at = || Some(text_or(&graph_of(f).ok()?.start()?.config, "connection"));
        let number = at().unwrap_or_default();
        let words = trigger_words(f);
        text_or(v, "channel") == "whatsapp"
            && text_or(v, "status") == "active"
            && text_or(v, "trigger") == "inbound-message"
            && (number.is_empty() || number == connection)
            && (words.is_empty() || keyword_route(&[words], said).is_some())
    };
    let fits: Vec<&RecordView> = flows.iter().filter(listens).collect();
    let keyworded: Vec<&RecordView> = fits
        .iter()
        .copied()
        .filter(|f| !trigger_words(f).is_empty())
        .collect();
    if keyworded.is_empty() {
        fits
    } else {
        keyworded
    }
}

/// Somebody wrote to a WhatsApp number of the organization.
pub async fn message_in(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    let org = &ev.org_id;
    let all = digits(&text_or(v, "from"));
    let said: String = text_or(v, "text").chars().take(TEXT_MAX).collect();
    let Some(key) = tail(&all).filter(|_| all.len() <= 15 && !said.is_empty()) else {
        return Ok(());
    };
    if STOP.contains(&said.to_lowercase().as_str()) {
        return stop_for(records, org, &key).await;
    }
    let connection = text_or(v, "connection");
    let at = instant_ms(&text_or(v, "at")).unwrap_or_else(now_ms);
    // A message from someone a run waits on is that run's answer, whatever it says.
    if heard_from(records, org, &key, &connection, &said, at).await?
        || taken_over(records, org, &key).await?
    {
        return Ok(());
    }
    let flows = records.all(org, "flows", &Map::new()).await?;
    let phone = format!("+{all}");
    let hear = Hear {
        flows: chosen(&flows, &connection, &said),
        input: crate::flows::TestInput {
            contact_name: text_or(v, "name"),
            contact_phone: phone.clone(),
            text: said,
            ..Default::default()
        },
        field: "contactPhone",
        by: format!("a WhatsApp message from {phone}"),
        contact: phone,
        connection,
        heard: at,
    };
    start_flows(records, ev, hear).await
}
