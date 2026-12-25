//! A visitor of Support's live chat whom an agent passed on as a customer (`support.chats.updated` that sets
//! `customerAt`): they become a contact, unless a contact already has their email or phone number.

use super::inbound::matching;
use super::social::{phone_tail, vs};
use crate::rules::email_key;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

pub const EVENT: &str = "support.chats.updated";
const CONTACTS: &str = "contacts";

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let passed_on = ev.kind == EVENT
        && ev.data["changed"]
            .as_array()
            .is_some_and(|c| c.iter().any(|k| k == "customerAt"));
    match ev.data["values"].as_object().filter(|_| passed_on) {
        Some(v) if !vs(v, "customerAt").is_empty() => {
            keep(records, ev, v).await.map_err(|e| e.message)
        }
        _ => Ok(()),
    }
}

async fn keep(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let email = email_key(&vs(v, "email"));
    let tail = phone_tail(&vs(v, "phone"));
    let mut known = Vec::new();
    if let Some(e) = &email {
        let same = doc! { "$regex": format!("^{}$", regex::escape(e)), "$options": "i" };
        known.push(doc! { "values.email": same });
    }
    if let Some(t) = &tail {
        let digits: Vec<String> = t.chars().map(String::from).collect();
        let same = doc! { "$regex": format!("{}[^0-9]*$", digits.join("[^0-9]*")) };
        known.push(doc! { "values.phone": same });
    }
    if known.is_empty()
        || !matching(records, org, CONTACTS, doc! { "$or": known })
            .await?
            .is_empty()
    {
        return Ok(());
    }
    let values = json!({
        "name": vs(v, "visitor"), "email": email, "phone": tail.map(|_| vs(v, "phone")), "type": "customer", "origin": "Website chat",
        "notes": format!("From live chat {}", vs(v, "chatNo")).trim(),
    });
    let values = values.as_object().cloned().unwrap_or_default();
    let by = Actor::person(&ev.actor);
    records.create(org, CONTACTS, &values, None, &by).await?;
    Ok(())
}
