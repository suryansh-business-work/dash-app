//! Calls from a lead page: the call window's setup, starting a
//! call, its controls and reconciling its state. A call is a `calls` record set to Queued; Integrations rings the
//! agent's phone first and then the contact through the organization's default call connection, and writes the
//! status back. Every call writes a communication log; the lead page follows it live.

use crate::leads::comms::{self, NewLog};
use crate::leads::model::valid_phone;
use crate::leads::service;
use crate::rules::text;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::live::Audience;
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The carrier every CRM call goes through: the organization's default call connection in Integrations.
pub const DEFAULT_CARRIER: &str = "DEFAULT";

fn field_error(field: &str, message: &str) -> ApiError {
    let mut f = BTreeMap::new();
    f.insert(field.to_owned(), message.to_owned());
    service::invalid(f)
}

/// The phone that last rang for this person (their own calls, newest first).
async fn last_agent_phone(records: &Records, org: &str, by: &str) -> ApiResult<Option<String>> {
    let d: Vec<Document> = records
        .coll("calls")
        .find(doc! { "orgId": org, "createdBy": by, "deletedAt": mongodb::bson::Bson::Null })
        .sort(doc! { "createdAt": -1 })
        .limit(1)
        .await?
        .try_collect()
        .await?;
    Ok(d.first()
        .and_then(|d| d.get_document("values").ok())
        .and_then(|v| v.get_str("agentPhone").ok())
        .map(str::to_owned)
        .filter(|p| !p.is_empty()))
}

/// What the call window shows before a call: the carrier (Integrations' default call connection), the numbers, and
/// what the carrier can do. Mute and hold are not offered: click-to-call through Integrations cannot hold a call.
pub async fn setup(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    let agent = last_agent_phone(records, org, by).await?;
    let carrier = json!({
        "provider": DEFAULT_CARRIER,
        "label": "Default call connection",
        "configured": true,
        "fromNumber": null,
        "recordingEnabled": false,
        "liveTranscription": false,
        "supportsHold": false,
        "realtimeAi": false,
    });
    Ok(json!({
        "configured": true,
        "provider": DEFAULT_CARRIER,
        "providers": [carrier],
        "fromNumber": null,
        "agentNumber": agent,
        "recordingEnabled": false,
        "liveTranscription": false,
        "talkFrom": ["PHONE", "BROWSER"],
        "note": "Calls go through the organization's default call connection in Integrations: your phone rings first, then the contact. Talking from the browser needs calling switched on for you in Integrations.",
    }))
}

/// Starting a call.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct StartCall {
    /// The lead's id.
    pub lead: String,
    /// The number to call (one of the lead's contacts).
    pub to: String,
    /// Who is called (the contact's name).
    pub contact_name: String,
    /// The agent's phone, which rings first.
    pub agent_phone: String,
    /// A call script's id to show during the call.
    pub script: Option<String>,
    /// PHONE (the default: the agent's phone rings first) or BROWSER (the agent talks from the browser, which dials).
    pub talk_from: Option<String>,
}

fn busy() -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "Finish your current call before starting another.",
    )
}

/// Places a call: refused for a lead marked "do not contact", without numbers, or while the person is on another call.
pub async fn start(records: &Records, org: &str, input: &StartCall, by: &str) -> ApiResult<Value> {
    let l = service::lead(records, org, &input.lead).await?;
    if l.values.get("doNotContact").and_then(Value::as_bool) == Some(true) {
        return Err(ApiError::bad_request(
            "This lead asked not to be contacted.",
        ));
    }
    let to = input.to.trim();
    if to.is_empty() || !valid_phone(to) {
        return Err(field_error("to", "Enter a valid number"));
    }
    let browser = input
        .talk_from
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("BROWSER"));
    let agent = input.agent_phone.trim();
    if browser {
        if comms::active_call(records, org, by).await?.is_some() {
            return Err(busy());
        }
        let name = if input.contact_name.trim().is_empty() {
            text(&l.values, "name").unwrap_or_default()
        } else {
            input.contact_name.trim().to_owned()
        };
        return crate::leads::calling::start_browser(records, org, &l, to, name, by).await;
    }
    if agent.is_empty() {
        return Err(field_error(
            "agentPhone",
            "No phone to ring you on. Add the phone that should ring for you.",
        ));
    }
    if !valid_phone(agent) {
        return Err(field_error("agentPhone", "Enter a valid number"));
    }
    if comms::active_call(records, org, by).await?.is_some() {
        return Err(busy());
    }
    let name = if input.contact_name.trim().is_empty() {
        text(&l.values, "name").unwrap_or_default()
    } else {
        input.contact_name.trim().to_owned()
    };
    let mut values = Map::new();
    values.insert("contact".into(), json!(name));
    values.insert("phone".into(), json!(to));
    values.insert("lead".into(), json!(l.id));
    values.insert("agentPhone".into(), json!(agent));
    values.insert("status".into(), json!("queued"));
    if let Some(script) = input.script.as_deref().filter(|s| !s.is_empty()) {
        values.insert("script".into(), json!(script));
    }
    let call = records
        .create(org, "calls", &values, None, &Actor::person(by))
        .await?;
    let log = comms::create(
        records,
        org,
        NewLog {
            kind: "CALL".into(),
            lead: l.id.clone(),
            contact_name: name,
            contact_value: to.to_owned(),
            status: "QUEUED".into(),
            provider: "Integrations".into(),
            call_provider: DEFAULT_CARRIER.into(),
            record: Some(call.id.clone()),
            by: by.to_owned(),
            ..NewLog::default()
        },
    )
    .await?;
    records
        .live()
        .publish(
            org,
            "call",
            json!({ "lead": l.id, "log": log["id"], "status": log["status"] }),
            Audience::people([by]),
        )
        .await;
    Ok(json!({ "log": log, "call": call.json() }))
}

/// A control from the live call window.
pub const ACTIONS: [&str; 5] = ["END", "MUTE", "UNMUTE", "HOLD", "RESUME"];

/// End, mute or hold a call. Click-to-call through Integrations cannot mute or hold, so those are refused; End closes
/// the call on the CRM's side (the carrier hangs up when either phone does).
pub async fn control(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    by: &str,
) -> ApiResult<Value> {
    let action = action.trim().to_uppercase();
    if !ACTIONS.contains(&action.as_str()) {
        return Err(ApiError::bad_request(
            "Pick END, MUTE, UNMUTE, HOLD or RESUME.",
        ));
    }
    let d = comms::get_doc(records, org, id).await?;
    if d.get_str("type").unwrap_or_default() != "CALL" {
        return Err(ApiError::bad_request("Only calls can be controlled."));
    }
    if action != "END" {
        return Err(ApiError::bad_request(
            "Mute and hold are not available on calls placed through Integrations.",
        ));
    }
    if !comms::is_live(d.get_str("status").unwrap_or_default()) {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "This call is already over.",
        ));
    }
    comms::set_flags(
        records,
        org,
        id,
        doc! { "ended": true, "endedBy": by, "status": "COMPLETED" },
    )
    .await?;
    let lead = d.get_str("lead").unwrap_or_default().to_owned();
    comms::changed(records, org, &lead, id).await;
    records
        .live()
        .publish(
            org,
            "call",
            json!({ "lead": lead, "log": id, "status": "COMPLETED" }),
            Audience::people([by]),
        )
        .await;
    comms::get(records, org, id).await
}

/// A call's state now (the window polls this when the live stream drops).
pub async fn status(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let v = comms::get(records, org, id).await?;
    if v["type"] != "CALL" {
        return Err(ApiError::bad_request("Only calls have a call status."));
    }
    Ok(v)
}
