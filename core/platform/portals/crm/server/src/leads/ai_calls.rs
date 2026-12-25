//! AI voice calls: an AI agent calls a lead and talks with them. The CRM writes what the agent should do (the goal,
//! the chosen call prompt and the conversation workflows, with the lead's live data), logs the call on the lead and
//! asks Integrations to place it through the organization's AI voice agent connection (`voice-agent.call`). With a
//! workflow, the agent may run its steps while it talks ([`call_steps`]). Every
//! minute it asks how the running calls are going (`voice-agent.result`); when one ends, its recording link, length
//! and cost land on the log and its transcript is saved, which runs the AI summary (through the AI portal) like any
//! other call.

use crate::data::call_prompts;
use crate::leads::calling::LINE;
use crate::leads::comms::{self, COMMS, NewLog};
use crate::leads::model::valid_phone;
use crate::leads::service;
use crate::leads::{call_steps, call_workflows};
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// Who checks the running calls.
pub const BY: &str = "crm@events";
/// Running AI calls checked in one sweep.
const SWEEP: i64 = 50;
/// A call still running after this long is not followed any more.
const FOLLOW_MS: i64 = 3 * 60 * 60 * 1000;
const MAX_GOAL: usize = 2000;

/// Starting an AI call.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct StartAiCall {
    /// The lead's id.
    pub lead: String,
    /// The number to call (one of the lead's contacts).
    pub to: String,
    /// Who is called.
    pub contact_name: String,
    /// The call prompt (static content) the agent speaks from.
    pub prompt: Option<String>,
    /// One workflow to follow; empty: every active workflow.
    pub workflow: Option<String>,
    /// What the call should achieve, in plain words.
    pub goal: String,
    /// The first sentence the agent says.
    pub first_message: String,
    /// The voice for this one call, by its id at the voice provider; empty: the connection's.
    pub voice: String,
}

fn field(k: &str, m: &str) -> ApiError {
    service::invalid(BTreeMap::from([(k.to_owned(), m.to_owned())]))
}

/// The agent's instructions: who it calls, the goal, the call prompt and the workflows.
fn instructions(lead_name: &str, goal: &str, script: &str, workflows: &str) -> String {
    let mut parts = vec![format!(
        "You are a polite phone agent calling {lead_name} for the organization. Introduce yourself as an AI assistant, keep answers short, and never invent prices, dates or promises. If they ask not to be called again, apologise and end the call."
    )];
    if !goal.is_empty() {
        parts.push(format!("GOAL OF THE CALL\n{goal}"));
    }
    if !script.is_empty() {
        parts.push(format!("SCRIPT\n{script}"));
    }
    if !workflows.is_empty() {
        parts.push(workflows.to_owned());
    }
    parts.join("\n\n")
}

/// Places an AI call: refused for a lead marked "do not contact", without a number, or with nothing to say.
pub async fn start(
    records: &Records,
    org: &str,
    input: &StartAiCall,
    by: &str,
) -> ApiResult<Value> {
    let l = service::lead(records, org, &input.lead).await?;
    if l.values.get("doNotContact").and_then(Value::as_bool) == Some(true) {
        return Err(ApiError::bad_request(
            "This lead asked not to be contacted.",
        ));
    }
    let to = input.to.trim();
    if !valid_phone(to) {
        return Err(field("to", "Enter a valid number"));
    }
    let voice = input.voice.trim();
    if voice.chars().count() > 80 || voice.contains(char::is_whitespace) {
        return Err(field("voice", "Give the voice's id at the voice provider"));
    }
    let goal = input.goal.trim();
    if goal.chars().count() > MAX_GOAL {
        return Err(field("goal", "Keep the goal under 2000 characters"));
    }
    let prompt = input
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty());
    if goal.is_empty() && prompt.is_none() {
        return Err(field(
            "goal",
            "Pick a call prompt or write the goal of the call",
        ));
    }
    let (script, language) = match prompt {
        Some(id) => {
            let c = call_prompts::context(records, org, id).await?;
            (
                c["context"].as_str().unwrap_or_default().to_owned(),
                c["language"].as_str().unwrap_or("auto").to_owned(),
            )
        }
        None => (String::new(), "auto".to_owned()),
    };
    let (workflows, ids) =
        call_workflows::instructions(records, org, &l.id, input.workflow.as_deref(), by).await?;
    let lead_name = text(&l.values, "name").unwrap_or_default();
    let name = if input.contact_name.trim().is_empty() {
        lead_name.clone()
    } else {
        input.contact_name.trim().to_owned()
    };
    let log = comms::create(
        records,
        org,
        NewLog {
            kind: "CALL".into(),
            lead: l.id.clone(),
            contact_name: name.clone(),
            contact_value: to.to_owned(),
            body: goal.to_owned(),
            status: "QUEUED".into(),
            provider: "AI voice agent".into(),
            call_provider: "AI".into(),
            by: by.to_owned(),
            mode: "AI".into(),
            ..NewLog::default()
        },
    )
    .await?;
    let id = log["id"].as_str().unwrap_or_default().to_owned();
    let mut args = json!({
        "to": to, "instructions": instructions(&name, goal, &script, &workflows), "firstMessage": input.first_message.trim(),
        "language": language, "reference": id, "voice": voice,
    });
    if !ids.is_empty() {
        let (tool, key) = call_steps::tool();
        args["steps"] = tool;
        comms::set_flags(
            records,
            org,
            &id,
            doc! { "workflows": ids, "stepsKey": key },
        )
        .await?;
    }
    let set = match LINE
        .ask(records, org, "voice-agent.call", "", args, by)
        .await
    {
        Ok(v) => doc! {
            "aiCall": v["id"].as_str().unwrap_or_default(),
            "status": comms::status_of("CALL", v["status"].as_str().unwrap_or("queued")),
        },
        Err(why) => doc! { "status": "FAILED", "error": why.0 },
    };
    comms::set_flags(records, org, &id, set).await?;
    comms::changed(records, org, &l.id, &id).await;
    comms::get(records, org, &id).await
}

/// Asks how an AI call is going and writes what is new on its log; a finished call gets its transcript (and so its
/// summary), recording link, length and cost.
pub async fn refresh(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let d = comms::get_doc(records, org, id).await?;
    if comms::s(&d, "mode") != "AI" {
        return Err(ApiError::bad_request("Only AI calls are followed here."));
    }
    let call = comms::s(&d, "aiCall");
    if call.is_empty() || !comms::is_live(&comms::s(&d, "status")) {
        return comms::get(records, org, id).await;
    }
    let v = LINE
        .ask(
            records,
            org,
            "voice-agent.result",
            "",
            json!({ "id": call }),
            by,
        )
        .await?;
    ended(records, org, id, &v, by).await
}

/// Writes on a call's log what the provider says of it; an ended call gets its transcript, which runs the summary.
pub(super) async fn ended(
    records: &Records,
    org: &str,
    id: &str,
    v: &Value,
    by: &str,
) -> ApiResult<Value> {
    let d = comms::get_doc(records, org, id).await?;
    let status = comms::status_of("CALL", v["status"].as_str().unwrap_or("queued"));
    let mut set = doc! { "status": status, "error": v["error"].as_str().unwrap_or_default() };
    if let Some(sec) = v["seconds"].as_i64().filter(|s| *s > 0) {
        set.insert("talkSeconds", sec);
    }
    let url = v["recordingUrl"].as_str().unwrap_or_default();
    if url.starts_with("https://") && url.len() <= 2000 {
        set.insert("recordingUrl", url);
    }
    if let Some(amount) = v["cost"].as_f64() {
        set.insert("cost", doc! { "amount": amount, "currency": v["currency"].as_str().map_or(Bson::Null, |c| Bson::String(c.to_owned())) });
    }
    comms::set_flags(records, org, id, set).await?;
    let transcript = v["transcript"].as_str().unwrap_or_default().trim();
    if !comms::is_live(status)
        && !transcript.is_empty()
        && comms::s(&d, "transcriptStatus") != "READY"
    {
        comms::save_transcript(records, org, id, transcript, &[]).await?;
        // The summary is asked of the AI portal like for any call; a failure stays on the log to try again.
        let who = (by != BY).then_some(by);
        return comms::summarize(records, org, id, false, who).await;
    }
    comms::changed(records, org, &comms::s(&d, "lead"), id).await;
    comms::get(records, org, id).await
}

/// The running AI calls of every organization, followed every minute.
async fn sweep(records: &Records) -> ApiResult<()> {
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - FOLLOW_MS);
    let running: Vec<Document> = store::coll(&records.db, COMMS)
        .find(doc! {
            "type": "CALL", "mode": "AI", "aiCall": { "$nin": ["", Bson::Null] },
            "status": { "$nin": comms::TERMINAL.to_vec() }, "createdAt": { "$gte": since },
        })
        .limit(SWEEP)
        .await?
        .try_collect()
        .await?;
    // One call that cannot be followed does not stop the others; the schedule logs what went wrong.
    let mut wrong = Vec::new();
    for d in running {
        let (org, id) = (comms::s(&d, "org"), comms::s(&d, "_id"));
        if let Err(e) = refresh(records, &org, &id, BY).await {
            wrong.push(format!("{org}/{id}: {}", e.message));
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
        "crm.ai-calls",
        Duration::from_secs(60),
        |records| async move { sweep(&records).await.map_err(|e| e.message) },
    )]
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn the_agent_reads_only_what_it_was_given() {
        let all = instructions("Asha", "Book a demo", "Pitch", "WORKFLOWS");
        assert!(all.contains("calling Asha"));
        assert!(all.contains("GOAL OF THE CALL\nBook a demo"));
        assert!(all.contains("SCRIPT\nPitch"));
        assert!(all.ends_with("WORKFLOWS"));
        let bare = instructions("Asha", "", "", "");
        assert!(!bare.contains("GOAL") && !bare.contains("SCRIPT"));
    }
}
