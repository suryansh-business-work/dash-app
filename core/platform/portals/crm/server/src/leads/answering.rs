//! The AI agent that picks up the organization's incoming calls: never, when nobody takes one, or every one. An owner
//! or admin chooses it and what the agent says; Integrations puts those words on the number of the organization's AI
//! voice agent (`voice-agent.answer`) and calls are sent on to that number after (or instead of) the people's phones
//! (`call_routing.rs`). Every minute the calls the agent took are fetched (`voice-agent.answered`): each lands on the
//! caller's lead with its recording, transcript and summary, and a caller the CRM does not know becomes a lead.

use crate::data::call_prompts;
use crate::leads::ai_calls::{self, BY};
use crate::leads::calling::LINE;
use crate::leads::chats::leads_with_phone;
use crate::leads::comms::{self, COMMS, NewLog, s};
use crate::leads::inbound::{Person, open_lead};
use crate::leads::service;
use crate::leads::social::phone_tail;
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::tenancy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

const KIND: &str = "ai-answering";
/// Calls sent on to the agent's number: who really called, which the provider cannot know.
const SENT: &str = "crm_ai_answered";
/// How long back the agent's calls are looked for, and what was sent on is kept.
const BACK_MS: i64 = 3 * 60 * 60 * 1000;
/// A call the agent took ended within this much of when the carrier said so.
const NEAR_MS: i64 = 3 * 60 * 1000;
const MAX_WORDS: usize = 4000;
const MAX_FIRST: usize = 300;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum When {
    /// The agent takes no calls.
    #[default]
    Never,
    /// Only the calls nobody took.
    Unanswered,
    /// Every call; no phone of a person rings.
    Always,
}

/// What an owner or admin chooses.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    /// never, unanswered (only calls nobody took) or always (no person's phone rings).
    pub when: When,
    /// The call prompt (static content) the agent speaks from; empty: only the instructions.
    pub prompt: String,
    /// What the agent should do and know, in plain words.
    pub instructions: String,
    /// The first sentence a caller hears.
    pub first_message: String,
    /// Whether a caller the CRM does not know becomes a lead.
    pub new_leads: bool,
    /// The revision the settings were read with.
    #[serde(skip_serializing)]
    pub revision: i64,
}

struct Kept {
    choice: Choice,
    assistant: String,
    /// The number that rings the agent.
    number: String,
    revision: i64,
}

async fn kept(records: &Records, org: &str) -> ApiResult<Kept> {
    let (data, revision) = store::setting(&records.db, org, KIND).await?;
    let data = data.unwrap_or_else(|| json!({ "newLeads": true }));
    let of = |k: &str| data[k].as_str().unwrap_or_default().to_owned();
    Ok(Kept {
        assistant: of("assistant"),
        number: of("number"),
        choice: serde_json::from_value(data).unwrap_or_default(),
        revision,
    })
}

pub async fn view(records: &Records, org: &str) -> ApiResult<Value> {
    let k = kept(records, org).await?;
    let mut out = json!(k.choice);
    out["number"] = json!(k.number);
    out["revision"] = json!(k.revision);
    Ok(out)
}

/// Whether calls go on to the agent, and at which number.
pub async fn agent(records: &Records, org: &str) -> ApiResult<Option<(When, String)>> {
    let k = kept(records, org).await?;
    Ok((k.choice.when != When::Never && !k.number.is_empty()).then_some((k.choice.when, k.number)))
}

/// The agent's instructions for whoever calls.
fn words(org: &str, own: &str, script: &str) -> String {
    let mut parts = vec![format!(
        "You are a polite phone agent answering the calls of {org}. Say that you are an AI assistant, keep answers short, and never invent prices, dates or promises. Ask for the caller's name and what they need, and say that somebody will call them back when you cannot help."
    )];
    if !own.is_empty() {
        parts.push(format!("WHAT TO DO AND KNOW\n{own}"));
    }
    if !script.is_empty() {
        parts.push(format!("SCRIPT\n{script}"));
    }
    parts.join("\n\n")
}

/// Saves the choice once the provider took it, so the page never says the agent answers when it does not.
pub async fn save(records: &Records, org: &str, c: &Choice, by: &str) -> ApiResult<Value> {
    let before = kept(records, org).await?;
    let mut c = c.clone();
    for part in [&mut c.instructions, &mut c.first_message, &mut c.prompt] {
        *part = part.trim().to_owned();
    }
    let mut wrong = BTreeMap::new();
    for (field, value, most) in [
        ("instructions", &c.instructions, MAX_WORDS),
        ("firstMessage", &c.first_message, MAX_FIRST),
    ] {
        if value.chars().count() > most {
            wrong.insert(field.to_owned(), format!("Keep it to {most} characters"));
        }
    }
    let on = c.when != When::Never;
    if on && c.instructions.is_empty() && c.prompt.is_empty() {
        let why = "Write what the agent should do, or pick a call prompt";
        wrong.insert("instructions".into(), why.into());
    }
    if !wrong.is_empty() {
        return Err(service::invalid(wrong));
    }
    if c.revision != before.revision {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "Someone else saved these settings a moment ago. Reload them and try again.",
        ));
    }
    let mut data = json!(c);
    data["assistant"] = json!(before.assistant);
    data["number"] = json!("");
    if on {
        let (script, language) = if c.prompt.is_empty() {
            (String::new(), "auto".to_owned())
        } else {
            let p = call_prompts::context(records, org, &c.prompt).await?;
            let of = |k: &str| p[k].as_str().unwrap_or_default().to_owned();
            (of("context"), of("language"))
        };
        let name = tenancy::org_name(&records.db, org).await?;
        let args = json!({
            "on": true, "assistant": before.assistant, "instructions": words(&name, &c.instructions, &script),
            "firstMessage": c.first_message, "language": language,
        });
        let v = LINE
            .ask(records, org, "voice-agent.answer", "", args, by)
            .await?;
        data["assistant"] = v["assistant"].clone();
        data["number"] = v["number"].clone();
    } else if before.choice.when != When::Never {
        LINE.ask(
            records,
            org,
            "voice-agent.answer",
            "",
            json!({ "on": false }),
            by,
        )
        .await?;
    }
    store::save_setting(&records.db, org, KIND, &data, c.revision, by).await?;
    view(records, org).await
}

/// A call that was sent on to the agent's number ended; true when `phone` is that number. What was said comes later.
pub async fn took(records: &Records, org: &str, phone: &str, v: &Value) -> ApiResult<bool> {
    let number = kept(records, org).await?.number;
    if number.is_empty() || phone_tail(phone) != phone_tail(&number) {
        return Ok(false);
    }
    let of = |k: &str| v[k].as_str().unwrap_or_default();
    let set = doc! {
        "org": org, "ring": of("reference"), "from": of("from"), "to": of("to"), "via": of("callerId"),
        "at": DateTime::now(),
    };
    store::coll(&records.db, SENT)
        .update_one(
            doc! { "_id": format!("{org}:{}", of("reference")) },
            doc! { "$setOnInsert": set },
        )
        .upsert(true)
        .await?;
    Ok(true)
}

fn ms(v: &Value) -> Option<i64> {
    let at = v.as_str()?;
    DateTime::parse_rfc3339_str(at)
        .ok()
        .map(DateTime::timestamp_millis)
}

/// The call that was sent on nearest to when this one ended, when there is one.
fn sent_as<'a>(call: &Value, sent: &'a [Document]) -> Option<&'a Document> {
    let ended = ms(&call["endedAt"])?;
    let far = |d: &Document| {
        d.get_datetime("at")
            .map_or(i64::MAX, |at| (at.timestamp_millis() - ended).abs())
    };
    let near = sent.iter().filter(|d| s(d, "call").is_empty());
    near.min_by_key(|d| far(d)).filter(|d| far(d) <= NEAR_MS)
}

/// Writes one call the agent took on the lead of whoever called.
async fn write(
    records: &Records,
    org: &str,
    call: &Value,
    sent: Option<&Document>,
    new_leads: bool,
) -> ApiResult<()> {
    let id = call["id"].as_str().unwrap_or_default();
    let ring = sent.map(|d| s(d, "ring")).unwrap_or_default();
    let mut log = String::new();
    if !ring.is_empty() {
        let by = doc! { "org": org, "type": "CALL", "ring": &ring };
        let on = store::coll(&records.db, COMMS).find_one(by).await?;
        log = on.map(|d| s(&d, "_id")).unwrap_or_default();
    }
    if log.is_empty() {
        let from = sent.map_or_else(
            || call["from"].as_str().unwrap_or_default().to_owned(),
            |d| s(d, "from"),
        );
        let Some(tail) = phone_tail(&from) else {
            return Ok(());
        };
        let lead = match leads_with_phone(records, org, &tail)
            .await?
            .into_iter()
            .next()
        {
            Some(l) => l,
            None if new_leads => {
                let who = Person {
                    phone: from.clone(),
                    sources: vec!["phone".into(), "call".into(), "other".into()],
                    notes: "Called, and the AI agent answered.".into(),
                    ..Person::default()
                };
                open_lead(records, org, &who, BY).await?
            }
            None => return Ok(()),
        };
        let n = NewLog {
            kind: "CALL".into(),
            lead: lead.id.clone(),
            contact_name: text(&lead.values, "name").unwrap_or_default(),
            contact_value: from,
            status: "RINGING".into(),
            provider: "AI voice agent".into(),
            call_provider: "INBOUND".into(),
            direction: "INBOUND".into(),
            by: BY.into(),
            ..NewLog::default()
        };
        let (made, _) = comms::create_once(records, org, n, &format!("agent:{id}")).await?;
        log = made["id"].as_str().unwrap_or_default().to_owned();
    }
    let set = doc! { "mode": "AI", "aiCall": id };
    comms::set_flags(records, org, &log, set).await?;
    ai_calls::ended(records, org, &log, call, BY).await?;
    Ok(())
}

/// Fetches the calls the agent took and writes those that are new. One that cannot be written does not stop the rest.
pub async fn collect(records: &Records, org: &str) -> ApiResult<()> {
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - BACK_MS);
    let args = json!({ "since": since.try_to_rfc3339_string().unwrap_or_default() });
    let v = LINE
        .ask(records, org, "voice-agent.answered", "", args, BY)
        .await?;
    let calls = v["calls"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = calls.iter().filter_map(|c| c["id"].as_str()).collect();
    let known: Vec<Document> = store::coll(&records.db, COMMS)
        .find(doc! { "org": org, "aiCall": { "$in": ids } })
        .await?
        .try_collect()
        .await?;
    let mut sent: Vec<Document> = store::coll(&records.db, SENT)
        .find(doc! { "org": org, "at": { "$gte": since } })
        .await?
        .try_collect()
        .await?;
    // Calls sent on show the organization's own number: those wait for the carrier to say who it was.
    let own: Vec<_> = sent
        .iter()
        .flat_map(|d| [s(d, "to"), s(d, "via")])
        .filter_map(|n| phone_tail(&n))
        .collect();
    let new_leads = kept(records, org).await?.choice.new_leads;
    let mut wrong = Vec::new();
    for call in &calls {
        let id = call["id"].as_str().unwrap_or_default();
        if id.is_empty() || known.iter().any(|d| s(d, "aiCall") == id) {
            continue;
        }
        let at = sent_as(call, &sent).map(|d| s(d, "_id"));
        let from = phone_tail(call["from"].as_str().unwrap_or_default());
        let forwarded = from.as_ref().is_none_or(|f| own.contains(f));
        let as_sent = sent.iter().find(|d| forwarded && Some(s(d, "_id")) == at);
        if forwarded && as_sent.is_none() {
            continue;
        }
        if let Err(e) = write(records, org, call, as_sent, new_leads).await {
            wrong.push(format!("{org}/{id}: {}", e.message));
        } else if let Some(key) = as_sent.map(|d| s(d, "_id")) {
            store::coll(&records.db, SENT)
                .update_one(doc! { "_id": &key }, doc! { "$set": { "call": id } })
                .await?;
            sent.retain(|d| s(d, "_id") != key);
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(ApiError::internal(&wrong.join("; ")))
    }
}

/// The same for every organization whose agent answers.
pub(super) async fn sweep(records: &Records) -> ApiResult<()> {
    let old = DateTime::from_millis(DateTime::now().timestamp_millis() - 2 * BACK_MS);
    store::coll(&records.db, SENT)
        .delete_many(doc! { "at": { "$lt": old } })
        .await?;
    let on: Vec<Document> = store::coll(&records.db, store::SETTINGS)
        .find(doc! { "kind": KIND, "data.when": { "$ne": "never" } })
        .await?
        .try_collect()
        .await?;
    let mut wrong = Vec::new();
    for d in on {
        if let Err(e) = collect(records, &s(&d, "org")).await {
            wrong.push(e.message);
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(ApiError::internal(&wrong.join("; ")))
    }
}

pub fn schedules() -> Vec<Schedule> {
    vec![Schedule::every(
        "crm.ai-answering",
        Duration::from_secs(60),
        |records| async move { sweep(&records).await.map_err(|e| e.message) },
    )]
}
