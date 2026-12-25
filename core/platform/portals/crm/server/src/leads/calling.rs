//! Calls beyond click-to-call, all written to the lead's communication log:
//!
//! - **Caller ID**: which leads have a number (the phone app and the incoming-call window ask it).
//! - **Phone (SIM) calls**: a call made or taken on the agent's own phone is reported once (`clientCallId`), only
//!   for a number that belongs to a lead, and logged on that lead with its outcome and length.
//! - **Incoming calls**: Integrations says a call rings at the organization's number
//!   (`integrations.inbound-calls.created`); the CRM finds the caller's lead, writes the call on it once and tells the
//!   lead's owner (everyone when it has none, or when no lead has the number) so the incoming-call window opens.
//! - **Calling from the browser**: the CRM asks Integrations for a short-lived calling token of the organization's
//!   voice connection (`vobiz.browser-token`) and passes on whether the browser is signed in (`vobiz.presence`);
//!   the browser reports how its call goes and the log follows.
//!
//! The CRM holds no provider key: it asks Integrations (`crm.connection-requests.created`).

use crate::leads::call_routing;
use crate::leads::chats::leads_with_phone;
use crate::leads::comms::{self, NewLog};
use crate::leads::model::valid_phone;
use crate::leads::service;
use crate::leads::social::{digits, phone_tail};
use crate::rules::text;
use mongodb::bson::{DateTime, doc};
use portal_engine::asks::Line;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::live::Audience;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Where the CRM keeps its questions to Integrations.
pub const ASKS: &str = "_crm_asks";
/// How the CRM asks Integrations.
pub const LINE: Line = Line {
    portal: "crm",
    table: ASKS,
    fallback: "The call connection could not do this.",
};
/// A call rings at the organization's number.
pub const INBOUND: &str = "integrations.inbound-calls.created";
/// What a phone may report of a call.
pub const OUTCOMES: [&str; 4] = ["COMPLETED", "NO_ANSWER", "BUSY", "FAILED"];
/// What the browser may report of its call.
pub const BROWSER_STATES: [&str; 6] = [
    "RINGING",
    "IN_PROGRESS",
    "COMPLETED",
    "NO_ANSWER",
    "BUSY",
    "FAILED",
];
const MAX_CALL_SECONDS: i64 = 24 * 3600;

fn field_error(field: &str, message: &str) -> ApiError {
    let mut f = BTreeMap::new();
    f.insert(field.to_owned(), message.to_owned());
    service::invalid(f)
}

/* --------------------------------- caller ID --------------------------------- */

/// A lead as the caller card shows it.
fn card(l: &RecordView) -> Value {
    let v = &l.values;
    json!({
        "id": l.id, "name": text(v, "name").unwrap_or_default(), "status": text(v, "status").unwrap_or_default(),
        "city": text(v, "city").unwrap_or_default(), "leadType": text(v, "leadType").unwrap_or_default(),
        "assignee": text(v, "assignee").unwrap_or_default(), "owner": text(v, "owner").unwrap_or_default(),
        "doNotContact": v.get("doNotContact").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// The leads that have this number (the newest first), for a caller card. A number too short to tell is none.
pub async fn lookup(records: &Records, org: &str, number: &str) -> ApiResult<Value> {
    let Some(tail) = phone_tail(number) else {
        return Ok(json!({ "number": number.trim(), "leads": [] }));
    };
    let leads = leads_with_phone(records, org, &tail).await?;
    Ok(
        json!({ "number": number.trim(), "leads": leads.iter().take(5).map(card).collect::<Vec<_>>() }),
    )
}

/* ------------------------------- phone (SIM) calls ------------------------------- */

/// A call made or taken on the agent's own phone.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceCall {
    /// The phone's own id of the call: the same call reported again is logged once.
    pub client_call_id: String,
    /// The other side's number.
    pub number: String,
    /// INBOUND or OUTBOUND.
    pub direction: String,
    /// COMPLETED, NO_ANSWER, BUSY or FAILED.
    pub outcome: String,
    /// How long the two talked, in seconds.
    pub duration_seconds: i64,
    /// The lead it was with; empty: the lead that has the number.
    pub lead: String,
    /// The contact's name, when the phone knows it.
    pub contact_name: String,
    /// A note on the call.
    pub note: String,
}

fn check_device(c: &DeviceCall) -> ApiResult<()> {
    let mut f = BTreeMap::new();
    let id = c.client_call_id.trim();
    if id.is_empty() || id.len() > 100 {
        f.insert(
            "clientCallId".into(),
            "Give the call's id (up to 100 characters)".into(),
        );
    }
    if c.number.trim().is_empty() || !valid_phone(c.number.trim()) {
        f.insert("number".into(), "Enter a valid number".into());
    }
    if !["INBOUND", "OUTBOUND"].contains(&c.direction.as_str()) {
        f.insert("direction".into(), "Pick INBOUND or OUTBOUND".into());
    }
    if !OUTCOMES.contains(&c.outcome.as_str()) {
        f.insert(
            "outcome".into(),
            "Pick COMPLETED, NO_ANSWER, BUSY or FAILED".into(),
        );
    }
    if !(0..=MAX_CALL_SECONDS).contains(&c.duration_seconds) {
        f.insert(
            "durationSeconds".into(),
            "Between 0 and 86400 seconds".into(),
        );
    }
    if c.note.chars().count() > 2000 {
        f.insert("note".into(), "Keep the note under 2000 characters".into());
    }
    if f.is_empty() {
        Ok(())
    } else {
        Err(service::invalid(f))
    }
}

/// "2m 14s": how long a call ran.
pub fn duration_label(seconds: i64) -> String {
    let (m, s) = (seconds / 60, seconds % 60);
    match (m, s) {
        (0, s) => format!("{s}s"),
        (m, 0) => format!("{m}m"),
        (m, s) => format!("{m}m {s}s"),
    }
}

/// Logs a call of the agent's own phone on its lead, once per `clientCallId` and agent. A number no lead has is
/// refused: personal calls are never logged.
pub async fn log_device(
    records: &Records,
    org: &str,
    c: &DeviceCall,
    by: &str,
) -> ApiResult<Value> {
    check_device(c)?;
    let lead = if c.lead.trim().is_empty() {
        let tail = phone_tail(&c.number).unwrap_or_default();
        leads_with_phone(records, org, &tail)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| {
                ApiError::not_found("No lead has this number, so the call is not logged.")
            })?
    } else {
        service::lead(records, org, c.lead.trim()).await?
    };
    let body = if c.outcome == "COMPLETED" {
        format!(
            "Talked for {}. {}",
            duration_label(c.duration_seconds),
            c.note.trim()
        )
    } else {
        c.note.trim().to_owned()
    };
    let name = if c.contact_name.trim().is_empty() {
        text(&lead.values, "name").unwrap_or_default()
    } else {
        c.contact_name.trim().to_owned()
    };
    let n = NewLog {
        kind: "CALL".into(),
        lead: lead.id.clone(),
        contact_name: name,
        contact_value: c.number.trim().to_owned(),
        body: body.trim().to_owned(),
        status: c.outcome.clone(),
        provider: "Phone".into(),
        call_provider: "DEVICE".into(),
        by: by.to_owned(),
        direction: c.direction.clone(),
        mode: "DEVICE".into(),
        ..NewLog::default()
    };
    let key = format!("device:{}:{}", by.to_lowercase(), c.client_call_id.trim());
    let (log, first) = comms::create_once(records, org, n, &key).await?;
    let id = log["id"].as_str().unwrap_or_default().to_owned();
    if first && c.outcome == "COMPLETED" {
        comms::set_flags(
            records,
            org,
            &id,
            doc! { "talkSeconds": c.duration_seconds },
        )
        .await?;
    }
    comms::get(records, org, &id).await
}

/* -------------------------------- incoming calls -------------------------------- */

fn vs(v: &Map<String, Value>, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// Who hears that a lead's call rings: its assignee or owner; everyone when it has neither.
fn audience_of(l: &RecordView) -> Audience {
    let people: Vec<String> = ["assignee", "owner"]
        .iter()
        .filter_map(|k| text(&l.values, k))
        .filter(|e| e.contains('@'))
        .collect();
    if people.is_empty() {
        Audience::everyone()
    } else {
        Audience::people(people)
    }
}

/// A call rings at the organization's number: written on every lead with the caller's number (once, however often
/// the event comes), and the incoming-call window opens for whom it concerns.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != INBOUND || ev.source != "integrations" {
        return Ok(());
    }
    ringing(records, ev).await.map_err(|e| e.message)
}

async fn ringing(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let (from, reference) = (vs(v, "from"), vs(v, "reference"));
    if from.is_empty() || reference.is_empty() {
        return Ok(());
    }
    let org = &ev.org_id;
    let leads = match phone_tail(&from) {
        Some(tail) => leads_with_phone(records, org, &tail).await?,
        None => Vec::new(),
    };
    if v.get("ringsPeople") == Some(&Value::Bool(true)) {
        // The carrier waits: Integrations is told apart from what is written here, whose answer is an event too.
        let (records, org, leads) = (records.clone(), org.clone(), leads.clone());
        let (reference, connection) = (reference.clone(), vs(v, "connection"));
        tokio::spawn(async move {
            let lead = leads.first();
            let told = call_routing::tell(&records, &org, lead, &reference, &connection).await;
            if let Err(e) = told {
                tracing::warn!(error = %e.message, "who takes a call could not be said");
            }
        });
    }
    let caller = vs(v, "contact");
    if leads.is_empty() {
        let news =
            json!({ "from": from, "to": vs(v, "to"), "name": caller, "lead": null, "log": null });
        records
            .live()
            .publish(org, "incoming-call", news, Audience::everyone())
            .await;
        return Ok(());
    }
    for l in leads.iter().take(3) {
        let name = text(&l.values, "name").unwrap_or_default();
        let n = NewLog {
            kind: "CALL".into(),
            lead: l.id.clone(),
            contact_name: if caller.is_empty() {
                name.clone()
            } else {
                caller.clone()
            },
            contact_value: from.clone(),
            status: "RINGING".into(),
            provider: vs(v, "provider"),
            call_provider: "INBOUND".into(),
            from_number: vs(v, "to"),
            direction: "INBOUND".into(),
            ..NewLog::default()
        };
        let (log, first) =
            comms::create_once(records, org, n, &format!("ring:{reference}")).await?;
        if first {
            let ring = doc! { "ring": &reference };
            let id = log["id"].as_str().unwrap_or_default();
            comms::set_flags(records, org, id, ring).await?;
            let news = json!({ "from": from, "to": vs(v, "to"), "name": name, "lead": l.id, "log": log["id"] });
            records
                .live()
                .publish(org, "incoming-call", news, audience_of(l))
                .await;
        }
    }
    Ok(())
}

/// What became of an incoming call: ANSWERED (it is the agent's now) or MISSED.
pub async fn incoming_outcome(
    records: &Records,
    org: &str,
    id: &str,
    outcome: &str,
    by: &str,
) -> ApiResult<Value> {
    let d = comms::get_doc(records, org, id).await?;
    if d.get_str("direction").unwrap_or_default() != "INBOUND"
        || d.get_str("type").unwrap_or_default() != "CALL"
    {
        return Err(ApiError::bad_request(
            "Only incoming calls are answered or missed.",
        ));
    }
    if d.get_str("status").unwrap_or_default() != "RINGING" {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "This call was already handled.",
        ));
    }
    let set = match outcome.trim().to_uppercase().as_str() {
        "ANSWERED" => doc! { "status": "COMPLETED", "answeredBy": by },
        "MISSED" => doc! { "status": "NO_ANSWER" },
        _ => return Err(field_error("outcome", "Pick ANSWERED or MISSED")),
    };
    comms::set_flags(records, org, id, set).await?;
    let lead = d.get_str("lead").unwrap_or_default().to_owned();
    comms::changed(records, org, &lead, id).await;
    comms::get(records, org, id).await
}

/* -------------------------------- the browser -------------------------------- */

/// Whether this person can talk from the browser now, with a short-lived calling token when they can. Integrations
/// decides: calling must be switched on for them on the organization's voice connection.
pub async fn browser_token(records: &Records, org: &str, by: &str) -> Value {
    match LINE
        .ask(records, org, "vobiz.browser-token", "", json!({}), by)
        .await
    {
        Ok(v) => json!({
            "available": true, "token": v["token"], "expiresAt": v["expiresAt"], "identity": v["identity"],
            "callerId": v["callerId"], "reason": null,
        }),
        Err(why) => {
            json!({ "available": false, "token": null, "expiresAt": null, "identity": null, "callerId": null, "reason": why.0 })
        }
    }
}

/// The browser says whether it is signed in to calling (on a change and every few minutes).
pub async fn browser_presence(
    records: &Records,
    org: &str,
    registered: bool,
    error: &str,
    by: &str,
) -> ApiResult<Value> {
    let args = json!({ "platform": "web", "registered": registered, "error": error.chars().take(200).collect::<String>() });
    Ok(LINE
        .ask(records, org, "vobiz.presence", "", args, by)
        .await?)
}

/// A call the browser places: logged now, dialled by the browser (`dial`), followed by what the browser reports.
pub async fn start_browser(
    records: &Records,
    org: &str,
    l: &RecordView,
    to: &str,
    name: String,
    by: &str,
) -> ApiResult<Value> {
    let log = comms::create(
        records,
        org,
        NewLog {
            kind: "CALL".into(),
            lead: l.id.clone(),
            contact_name: name,
            contact_value: to.to_owned(),
            status: "INITIATED".into(),
            provider: "Browser".into(),
            call_provider: "BROWSER".into(),
            by: by.to_owned(),
            mode: "BROWSER".into(),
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
    Ok(json!({ "log": log, "dial": digits(to) }))
}

/// What the browser says of its call. Only the one who placed it reports, and a finished call stays finished.
pub async fn browser_event(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    error: &str,
    by: &str,
) -> ApiResult<Value> {
    let status = status.trim().to_uppercase();
    if !BROWSER_STATES.contains(&status.as_str()) {
        return Err(field_error(
            "status",
            "Pick RINGING, IN_PROGRESS, COMPLETED, NO_ANSWER, BUSY or FAILED",
        ));
    }
    let d = comms::get_doc(records, org, id).await?;
    if d.get_str("mode").unwrap_or_default() != "BROWSER" {
        return Err(ApiError::bad_request(
            "Only calls placed from the browser report here.",
        ));
    }
    if !d
        .get_str("createdBy")
        .unwrap_or_default()
        .eq_ignore_ascii_case(by)
    {
        return Err(ApiError::forbidden(
            "Only the one who placed the call reports on it.",
        ));
    }
    if !comms::is_live(d.get_str("status").unwrap_or_default()) {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "This call is already over.",
        ));
    }
    let mut set = doc! { "status": &status, "error": error.chars().take(300).collect::<String>() };
    let now = DateTime::now();
    if status == "IN_PROGRESS" {
        set.insert("answeredAt", now);
        set.insert("phase", "TALKING");
    } else if status == "RINGING" {
        set.insert("phase", "CUSTOMER_RINGING");
    } else if !comms::is_live(&status)
        && let Ok(at) = d.get_datetime("answeredAt")
    {
        set.insert(
            "talkSeconds",
            (now.timestamp_millis() - at.timestamp_millis()) / 1000,
        );
    }
    comms::set_flags(records, org, id, set).await?;
    let lead = d.get_str("lead").unwrap_or_default().to_owned();
    comms::changed(records, org, &lead, id).await;
    records
        .live()
        .publish(
            org,
            "call",
            json!({ "lead": lead, "log": id, "status": status }),
            Audience::people([by]),
        )
        .await;
    comms::get(records, org, id).await
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn durations_read_like_people_say_them() {
        assert_eq!(duration_label(0), "0s");
        assert_eq!(duration_label(59), "59s");
        assert_eq!(duration_label(120), "2m");
        assert_eq!(duration_label(134), "2m 14s");
    }

    #[test]
    fn a_device_call_is_checked_field_by_field() {
        let ok = DeviceCall {
            client_call_id: "c1".into(),
            number: "+91 98765 43210".into(),
            direction: "OUTBOUND".into(),
            outcome: "COMPLETED".into(),
            duration_seconds: 30,
            ..DeviceCall::default()
        };
        assert!(check_device(&ok).is_ok());
        let bad = DeviceCall {
            duration_seconds: -1,
            note: "x".repeat(2001),
            ..DeviceCall::default()
        };
        let e = check_device(&bad).unwrap_err();
        let fields = e.extra.unwrap().1;
        for k in [
            "clientCallId",
            "number",
            "direction",
            "outcome",
            "durationSeconds",
            "note",
        ] {
            assert!(fields.get(k).is_some(), "{k}: {fields}");
        }
    }
}
