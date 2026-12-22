//! Somebody became a partner of the organization (`admin.partner-joined.created`, sent when Admin approves an
//! application): the open lead with their email is won, once, with a line in its history that says why. Somebody the
//! CRM has no open lead for changes nothing.
//!
//! A result written after a meeting (`bookings.outcomes.*`) that says no moves the open lead of the person who came
//! to the lost stage, with the result and its note in the history. A yes changes nothing here: the lead is won when
//! Admin takes the person in.

use super::{inbound, service, social::vs};
use crate::rules::{email_key, text};
use crate::{stages, store};
use axum::http::StatusCode;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};

pub const EVENT: &str = "admin.partner-joined.created";
/// Bookings tells what was decided after a meeting.
pub const VISITS: &str = "bookings.outcomes.*";
/// The result that closes a lead.
const DENIED: &str = "denied";

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let kind = ev.kind.as_str();
    let meeting = matches!(
        kind,
        "bookings.outcomes.created" | "bookings.outcomes.updated"
    );
    let Some(v) = ev.data["values"]
        .as_object()
        .filter(|_| kind == EVENT || meeting)
    else {
        return Ok(());
    };
    // Somebody saved the lead at that moment: look again.
    for _ in 0..3 {
        let done = if meeting {
            turned_down(records, ev, v).await
        } else {
            won(records, ev, v).await
        };
        match done {
            Err(e) if e.status == StatusCode::CONFLICT => {}
            done => return done.map_err(|e| e.message),
        }
    }
    Err("The lead kept changing.".into())
}

async fn won(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    // One application is one join, whichever event told of it.
    let join = format!(
        "{}|{}|{}",
        vs(v, "partner"),
        vs(v, "application"),
        vs(v, "email").trim().to_lowercase()
    );
    let application = match vs(v, "application") {
        n if n.is_empty() => String::new(),
        n => format!(" (application {n})"),
    };
    let why = format!("Became a partner: {}{application}", vs(v, "name"));
    settle(records, ev, &vs(v, "email"), "won", &why, join).await
}

async fn turned_down(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    if vs(v, "result") != DENIED {
        return Ok(());
    }
    let note = match vs(v, "note") {
        n if n.is_empty() => String::new(),
        n => format!(": {}", n.chars().take(300).collect::<String>()),
    };
    let why = format!("Meeting result was no{note}");
    let join = format!("visit|{}|{DENIED}", vs(v, "booking"));
    settle(records, ev, &vs(v, "email"), "lost", &why, join).await
}

/// Moves the first open lead with this email to the stage of its pipeline that ends as `outcome`, once for each `join`.
async fn settle(
    records: &Records,
    ev: &Envelope,
    email: &str,
    outcome: &str,
    why: &str,
    join: String,
) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let Some(email) = email_key(email) else {
        return Ok(());
    };
    let history = store::coll(&records.db, store::HISTORY);
    let told = doc! { "org": org, "joined": &join };
    if history.find_one(told).await?.is_some() {
        return Ok(());
    }
    let pipelines = store::pipelines_of(&records.db, org).await?;
    for lead in inbound::leads_with(records, org, &email).await? {
        let list = service::stages_for(&pipelines, &lead);
        let from = text(&lead.values, "pipelineStage").unwrap_or_default();
        let closed = list.iter().any(|s| s.key == from && s.outcome != "open");
        let Some(target) = list
            .iter()
            .find(|s| s.outcome == outcome)
            .filter(|_| !closed)
        else {
            continue;
        };
        let mut values = lead.values.clone();
        values.insert("pipelineStage".into(), json!(target.key));
        let status = stages::status_for(list, &target.key);
        values.insert("stage".into(), json!(status));
        save(records, org, &lead, &values, &ev.actor).await?;
        history
            .insert_one(doc! {
                "org": org, "lead": &lead.id, "from": from, "to": &target.key, "at": store::now_ms(), "by": &ev.actor,
                "why": why, "joined": join,
            })
            .await?;
        break;
    }
    Ok(())
}

async fn save(
    records: &Records,
    org: &str,
    lead: &RecordView,
    values: &Map<String, Value>,
    by: &str,
) -> ApiResult<()> {
    let by = Actor::person(by);
    let done = records
        .update(org, service::MODULE, &lead.id, values, lead.version, &by)
        .await?;
    match done {
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
        _ => Ok(()),
    }
}
