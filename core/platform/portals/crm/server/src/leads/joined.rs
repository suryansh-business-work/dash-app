//! Somebody became a partner of the organization (`admin.partner-joined.created`, sent when Admin approves an
//! application): the open lead with their email is won, once, with a line in its history that says why. Somebody the
//! CRM has no open lead for changes nothing.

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

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(v) = ev.data["values"].as_object().filter(|_| ev.kind == EVENT) else {
        return Ok(());
    };
    // Somebody saved the lead at that moment: look again.
    for _ in 0..3 {
        match won(records, ev, v).await {
            Err(e) if e.status == StatusCode::CONFLICT => {}
            done => return done.map_err(|e| e.message),
        }
    }
    Err("The lead of the new partner kept changing.".into())
}

async fn won(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let Some(email) = email_key(&vs(v, "email")) else {
        return Ok(());
    };
    // One application is one join, whichever event told of it.
    let join = format!("{}|{}|{email}", vs(v, "partner"), vs(v, "application"));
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
        let Some(target) = list.iter().find(|s| s.outcome == "won").filter(|_| !closed) else {
            continue;
        };
        let mut values = lead.values.clone();
        values.insert("pipelineStage".into(), json!(target.key));
        let status = stages::status_for(list, &target.key);
        values.insert("stage".into(), json!(status));
        save(records, org, &lead, &values, &ev.actor).await?;
        let application = match vs(v, "application") {
            n if n.is_empty() => String::new(),
            n => format!(" (application {n})"),
        };
        let why = format!("Became a partner: {}{application}", vs(v, "name"));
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
