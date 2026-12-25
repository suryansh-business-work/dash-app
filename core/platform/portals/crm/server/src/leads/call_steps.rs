//! What the AI does while it talks: the voice agent runs a step of a call workflow, and the CRM carries it out at
//! once. An action step moves the lead to the stage the step names, plans a call back or writes a note; any other
//! step is only written down. The agent picks a step, never what it does: the step as the organization saved it
//! decides. Every step that ran is kept on the call, with what came of it.
//!
//! The agent's service (Vapi) posts to an address made for one call; it stops working when that call is over.

use crate::leads::ai_calls::BY;
use crate::leads::call_workflows::{self, Step};
use crate::leads::comms::{self, COMMS, s};
use crate::leads::notes::{self, Author, NoteInput};
use crate::leads::reminders::{self, ReminderInput};
use crate::leads::service;
use crate::rules::text;
use crate::store;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::{self, DateTime, Document, doc};
use portal_engine::clock::Clock;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::mail::escape;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use serde_json::{Value, json};

/// The one thing the agent can do.
const TOOL: &str = "run_workflow_step";
/// What the service may post in all.
const POSTS: Limit = Limit::per_minute(600, 3000);
/// Steps one call may run.
const MAX_RUNS: usize = 100;
const MAX_NOTE: usize = 2000;
/// The address works this long at most, whatever the call's state.
const LIVE_MS: i64 = 3 * 60 * 60 * 1000;

/// The agent's tool, as Integrations passes it on, and what the call's log keeps of its address.
pub fn tool() -> (Value, String) {
    let key = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let tool = json!({
        "url": format!("{}/api/ai-call-steps/{key}", portal_url("crm")),
        "tools": [{
            "name": TOOL,
            "description": "Run a step of a conversation workflow when you reach it. Action steps change the CRM; the answer says what was done.",
            "parameters": {
                "type": "object",
                "properties": {
                    "workflow": { "type": "string", "description": "The workflow's id, from [workflow ...]." },
                    "step": { "type": "string", "description": "The step's id." },
                    "note": { "type": "string", "description": "What the person said that matters here, in one or two sentences." },
                    "day": { "type": "string", "description": "For schedule_callback: the day to call back, YYYY-MM-DD." },
                    "time": { "type": "string", "description": "For schedule_callback: the time to call back, 24-hour HH:MM." },
                },
                "required": ["workflow", "step"],
            },
        }],
    });
    (tool, token_hash(&key))
}

/// Who writes: the AI, in the name of who started the call.
fn author(call: &Document) -> Author {
    let by = s(call, "createdBy");
    Author {
        email: if by.is_empty() { BY.to_owned() } else { by },
        name: "AI call".into(),
        manager: false,
    }
}

/// Moves the lead to the stage the step names, by its key or its name. What was said is the reason of a lost lead.
async fn stage(
    records: &Records,
    org: &str,
    lead: &str,
    step: &Step,
    note: &str,
    by: &str,
) -> ApiResult<String> {
    let now = service::lead(records, org, lead).await?;
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let wanted = step.stage.trim();
    let target = service::stages_for(&pipelines, &now)
        .iter()
        .find(|s| s.key == wanted || s.name.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| {
            ApiError::bad_request(format!("This lead's pipeline has no stage \"{wanted}\"."))
        })?;
    if text(&now.values, "pipelineStage").as_deref() == Some(target.key.as_str()) {
        return Ok("The lead is in this stage already.".into());
    }
    service::set_status(records, org, lead, &target.key, None, Some(note), by).await?;
    Ok(format!("The lead was moved to {}.", target.name))
}

async fn callback(
    records: &Records,
    org: &str,
    call: &Document,
    args: &Value,
    note: &str,
) -> ApiResult<String> {
    let given = |k: &str| args[k].as_str().unwrap_or_default().trim().to_owned();
    let (day, time) = (given("day"), given("time"));
    let at = Clock::of(records, org)
        .await?
        .at(&day, &time)
        .await?
        .filter(|at| *at > store::now_iso());
    let Some(at) = at else {
        return Err(ApiError::bad_request(
            "Ask for the day and the time, and give a moment still to come as day (YYYY-MM-DD) and time (HH:MM).",
        ));
    };
    let who = s(call, "contactName");
    let title: String = format!("Call back {who}").chars().take(200).collect();
    let by = author(call).email;
    let input = ReminderInput {
        title: Some(title),
        due_at: Some(at),
        notes: Some(note.to_owned()),
        lead: Some(s(call, "lead")),
        assigned_to: by.contains('@').then(|| by.clone()).filter(|b| b != BY),
        ..ReminderInput::default()
    };
    reminders::create(records, org, &input, &by).await?;
    Ok(format!("A call back is planned for {day} at {time}."))
}

async fn write(records: &Records, org: &str, call: &Document, note: &str) -> ApiResult<String> {
    if note.is_empty() {
        return Err(ApiError::bad_request("Give the note to write down."));
    }
    let input = NoteInput {
        summary: "From the AI call".into(),
        body_html: format!("<p>{}</p>", escape(note)),
        body_text: note.to_owned(),
    };
    notes::create(records, org, &s(call, "lead"), &input, &author(call)).await?;
    Ok("The note was written on the lead.".into())
}

/// Runs one step and says what came of it.
async fn run(records: &Records, call: &Document, args: &Value) -> ApiResult<String> {
    let org = s(call, "org");
    let (workflow, id) = (
        args["workflow"].as_str().unwrap_or_default(),
        args["step"].as_str().unwrap_or_default(),
    );
    let known = comms::strings(call, "workflows")
        .iter()
        .any(|w| w == workflow);
    let step = if known {
        call_workflows::step(records, &org, workflow, id).await?
    } else {
        None
    };
    let Some((name, step)) = step else {
        return Err(ApiError::bad_request("There is no such step on this call."));
    };
    let note: String = args["note"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_NOTE)
        .collect();
    let lead = s(call, "lead");
    let done = match step.action.as_str() {
        _ if step.kind != "action" => Ok(String::new()),
        "set_lead_stage" => stage(records, &org, &lead, &step, &note, &author(call).email).await,
        "schedule_callback" => callback(records, &org, call, args, &note).await,
        _ => write(records, &org, call, &note).await,
    };
    let (ok, result) = match &done {
        Ok(t) => (true, t.clone()),
        Err(e) => (false, e.message.clone()),
    };
    let ran = doc! {
        "workflow": name, "step": id, "what": call_workflows::step_line(&step), "note": &note, "ok": ok, "result": result, "at": DateTime::now(),
    };
    let log = s(call, "_id");
    store::coll(&records.db, COMMS)
        .update_one(
            doc! { "_id": &log, "org": &org },
            doc! { "$push": { "steps": ran }, "$set": { "updatedAt": DateTime::now() } },
        )
        .await?;
    comms::changed(records, &org, &lead, &log).await;
    done.map(|t| if t.is_empty() { "Go on.".to_owned() } else { t })
}

/// The steps that ran on a call, as the page reads them.
pub fn view(call: &Document) -> Vec<Value> {
    call.get_array("steps")
        .map(|a| a.iter().filter_map(bson::Bson::as_document).collect())
        .unwrap_or_else(|_| Vec::new())
        .into_iter()
        .map(|d| {
            json!({
                "workflow": s(d, "workflow"), "step": s(d, "step"), "what": s(d, "what"), "note": s(d, "note"),
                "ok": d.get_bool("ok").unwrap_or(true), "result": s(d, "result"), "at": comms::iso(d, "at"),
            })
        })
        .collect()
}

/// The tool calls in what Vapi posts: id, name and arguments (an object, or its JSON).
fn asked(body: &Value) -> Vec<(String, String, Value)> {
    let m = &body["message"];
    let list = [&m["toolCallList"], &m["toolCalls"]]
        .into_iter()
        .find_map(Value::as_array);
    list.into_iter()
        .flatten()
        .map(|c| {
            let of = |k: &str| match &c[k] {
                Value::Null => &c["function"][k],
                v => v,
            };
            let args = match of("arguments") {
                Value::String(t) => serde_json::from_str(t).unwrap_or(Value::Null),
                v => v.clone(),
            };
            let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            (word(&c["id"]), word(of("name")), args)
        })
        .collect()
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/ai-call-steps/{key}", post(receive))
}

/// `POST /api/ai-call-steps/{key}`: the agent's service runs steps of the call this address was made for.
async fn receive(
    State(state): State<AppState>,
    Path(key): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    // All calls of the service come from a few addresses; one that is over answers nothing.
    let ip = client_ip(&headers);
    state
        .limiter
        .check("ai-call-steps", ip.as_deref(), "", POSTS)?;
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - LIVE_MS);
    let find = doc! {
        "stepsKey": token_hash(&key), "createdAt": { "$gte": since }, "status": { "$nin": comms::TERMINAL.to_vec() },
    };
    let mut results = Vec::new();
    for (id, name, args) in asked(&body).into_iter().take(10) {
        // Read again for each: a step may have moved the lead or filled the call's list.
        let call = store::coll(&state.records.db, COMMS)
            .find_one(find.clone())
            .await?
            .ok_or_else(|| ApiError::not_found("This call is over."))?;
        let ran = call.get_array("steps").map_or(0, Vec::len);
        let said = if name != TOOL {
            "There is no such tool.".to_owned()
        } else if ran >= MAX_RUNS {
            "This call ran enough steps. Talk on without them.".to_owned()
        } else {
            match run(&state.records, &call, &args).await {
                Ok(t) => t,
                Err(e) => format!("Not done: {}", e.message),
            }
        };
        results.push(json!({ "toolCallId": id, "result": said }));
    }
    Ok(Json(json!({ "results": results })))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn tool_calls_are_read_in_both_shapes() {
        let new = json!({ "message": { "toolCallList": [{ "id": "a", "name": TOOL, "arguments": { "step": "x" } }] } });
        assert_eq!(
            asked(&new),
            [("a".into(), TOOL.into(), json!({ "step": "x" }))]
        );
        let old = json!({ "message": { "toolCalls": [{ "id": "b", "function": { "name": TOOL, "arguments": "{\"step\":\"y\"}" } }] } });
        assert_eq!(
            asked(&old),
            [("b".into(), TOOL.into(), json!({ "step": "y" }))]
        );
        assert!(asked(&json!({})).is_empty());
    }
}
