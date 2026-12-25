//! Whose phone rings when a lead calls the organization's number: whoever spoke to the lead last, then the person the
//! lead is assigned to, then its owner. The phone is the one they called from last. Integrations rings them one after
//! the other, then the shared phone of the connection, then the AI agent when it takes calls (`answering.rs`), and says who took the call (`integrations.inbound-calls.updated`),
//! which is written on the lead's log.

use crate::leads::answering::{self, When};
use crate::leads::calling::LINE;
use crate::leads::calls::last_agent_phone;
use crate::leads::comms::{self, COMMS};
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde_json::json;
use std::collections::HashSet;

/// How an incoming call ended.
pub const ENDED: &str = "integrations.inbound-calls.updated";
const SYSTEM: &str = "crm@events";
/// The calls of a lead that are looked through for who spoke last.
const LOOKED: i64 = 30;

/// The people a lead's call rings, the best first, each with their phone. Who left the organization is left out.
pub async fn people(
    records: &Records,
    org: &str,
    lead: &RecordView,
) -> ApiResult<Vec<(String, String)>> {
    let calls: Vec<Document> = store::coll(&records.db, COMMS)
        .find(doc! { "org": org, "lead": &lead.id, "type": "CALL", "status": "COMPLETED" })
        .sort(doc! { "createdAt": -1 })
        .limit(LOOKED)
        .await?
        .try_collect()
        .await?;
    let spoke = |d: &Document| {
        let by = |k: &str| d.get_str(k).ok().filter(|e| e.contains('@'));
        by("answeredBy")
            .or_else(|| by("createdBy"))
            .map(str::to_owned)
    };
    let last = calls.iter().find_map(spoke);
    let of = |k: &str| text(&lead.values, k);
    let here = tenancy::members(&records.db, org).await?;
    let here: HashSet<String> = here.into_iter().map(|m| m.email).collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for who in [last, of("assignee"), of("owner")].into_iter().flatten() {
        if !here.contains(&who) || out.iter().any(|(e, _)| *e == who) {
            continue;
        }
        if let Some(phone) = last_agent_phone(records, org, &who).await? {
            out.push((who, phone));
        }
    }
    Ok(out)
}

/// Tells Integrations whose phones ring for a call.
pub async fn tell(
    records: &Records,
    org: &str,
    lead: Option<&RecordView>,
    reference: &str,
    connection: &str,
) -> ApiResult<()> {
    let people = match lead {
        Some(l) => people(records, org, l).await?,
        None => Vec::new(),
    };
    let mut phones: Vec<&str> = people.iter().map(|(_, p)| p.as_str()).collect();
    let agent = answering::agent(records, org).await?;
    let mut args = json!({ "reference": reference });
    match &agent {
        Some((When::Always, number)) => {
            phones = vec![number];
            args["only"] = json!(true);
        }
        Some((_, number)) => args["last"] = json!(number),
        // Without anybody to name the shared phone rings, and Integrations knows that one.
        None if phones.is_empty() => return Ok(()),
        None => {}
    }
    args["phones"] = json!(phones);
    LINE.ask(records, org, "call.route", connection, args, SYSTEM)
        .await?;
    Ok(())
}

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != ENDED || ev.source != "integrations" {
        return Ok(());
    }
    ended(records, ev).await.map_err(|e| e.message)
}

/// Writes who took the call, or that nobody did, on the logs the ring made. What somebody said by hand stays.
async fn ended(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = &ev.org_id;
    let v = &ev.data["values"];
    let of = |k: &str| v[k].as_str().unwrap_or_default();
    let by_agent =
        of("status") == "answered" && answering::took(records, org, of("phone"), v).await?;
    let find = doc! { "org": org, "type": "CALL", "status": "RINGING", "ring": of("reference") };
    let logs: Vec<Document> = store::coll(&records.db, COMMS)
        .find(find)
        .await?
        .try_collect()
        .await?;
    for d in logs.iter().filter(|_| !of("reference").is_empty()) {
        let s = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let (id, lead) = (s("_id"), s("lead"));
        let mut set = doc! { "status": "NO_ANSWER" };
        if by_agent {
            // Its length, words and recording follow from the provider.
            set = doc! { "status": "COMPLETED", "mode": "AI" };
        } else if of("status") == "answered" {
            set = doc! { "status": "COMPLETED" };
            if let Some(seconds) = v["seconds"].as_i64() {
                set.insert("talkSeconds", seconds);
            }
            let lead = records
                .get(org, crate::leads::service::MODULE, &lead)
                .await?;
            let known = match &lead {
                Some(l) => people(records, org, l).await?,
                None => Vec::new(),
            };
            if let Some((who, _)) = known.iter().find(|(_, p)| p == of("phone")) {
                set.insert("answeredBy", who);
            }
        }
        comms::set_flags(records, org, &id, set).await?;
        comms::changed(records, org, &lead, &id).await;
    }
    Ok(())
}
