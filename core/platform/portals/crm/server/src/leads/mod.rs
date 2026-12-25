//! The one Leads section: the lead model and its form
//! rules, the leads table (search, filters, sort, nearby), the lead form's routes, the forward-only status, the
//! lead stage and dynamic field settings, the "Recalculate scores" job and the lead MCP tools.

pub mod activity;
pub mod ai;
pub mod ai_calls;
pub mod answering;
#[cfg(test)]
mod answering_tests;
pub mod audience;
mod audience_routes;
pub mod broadcasts;
pub mod call_routing;
mod call_steps;
pub mod call_workflows;
pub mod calling;
mod calling_mcp;
mod calling_routes;
#[cfg(test)]
mod calling_tests;
pub mod calls;
pub mod campaigns;
pub mod chat_customers;
pub mod chats;
pub mod choices;
#[cfg(test)]
mod choices_tests;
pub mod cold;
pub mod comms;
pub mod conversations;
pub mod desk;
pub mod detail;
mod detail_mcp;
mod detail_routes;
#[cfg(test)]
mod detail_tests;
pub mod due;
#[cfg(test)]
mod due_tests;
pub mod form;
pub mod import;
pub mod inbound;
#[cfg(test)]
mod inbound_tests;
pub mod insights;
pub mod joined;
mod mailbox;
#[cfg(test)]
mod mailbox_tests;
pub mod mcp;
pub mod media;
pub mod meetings;
mod meetings_api;
#[cfg(test)]
mod meetings_tests;
mod messages;
#[cfg(test)]
mod messages_tests;
pub mod model;
pub mod nearby;
#[cfg(test)]
mod nearby_tests;
pub mod notes;
pub mod open_surveys;
#[cfg(test)]
mod open_tests;
pub mod people;
#[cfg(test)]
mod people_tests;
mod phone;
pub mod places;
pub mod reminders;
mod report_mcp;
#[cfg(test)]
mod report_tests;
pub mod reports;
mod routes;
pub mod service;
pub mod settings;
pub mod site_emails;
pub mod social;
#[cfg(test)]
pub(crate) mod support;
mod survey_mcp;
mod survey_numbers;
mod survey_routes;
pub mod surveys;
mod tab_mcp;
mod tab_routes;
#[cfg(test)]
mod tab_tests;
pub mod table;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transcript_tests;
pub mod visits;
pub mod web;
pub mod website;
pub mod whatsapp;
#[cfg(test)]
mod whatsapp_tests;

use axum::Router;
use portal_engine::ai::PromptDef;
use portal_engine::http::AppState;
use portal_engine::jobs::{JobCtx, JobKind, Step};
use serde_json::{Map, json};

/// The job kind of "Recalculate scores" (every lead's quality score, 50 a step).
pub const RESCORE_JOB: &str = "lead-rescore";
const RESCORE_BATCH: usize = 50;
/// The job kind of "Locate leads" (every lead placed on the map again, 1000 a step).
pub const LOCATE_JOB: &str = "lead-locate";

/// What services outside call with an address made for them.
pub fn public_router() -> Router<AppState> {
    call_steps::public_router()
}

pub fn router() -> Router<AppState> {
    routes::router()
        .merge(detail_routes::router())
        .merge(tab_routes::router())
        .merge(whatsapp::router())
        .merge(messages::router())
        .merge(survey_routes::router())
        .merge(reports::router())
        .merge(activity::router())
        .merge(audience_routes::router())
        .merge(import::router())
        .merge(calling_routes::router())
        .merge(mailbox::router())
        .merge(meetings_api::router())
        .merge(phone::router())
        .merge(due::router())
}

pub fn jobs() -> Vec<JobKind> {
    let mut kinds = vec![
        JobKind::new(RESCORE_JOB, rescore_step),
        JobKind::new(LOCATE_JOB, locate_step),
        JobKind::new(choices::JOB, choices::step),
    ];
    kinds.extend(audience::jobs());
    kinds
}

pub fn ai_prompts() -> Vec<PromptDef> {
    let mut list = settings::prompts();
    list.extend(comms::prompts());
    list.extend(messages::prompts());
    list.extend(social::prompts());
    list.extend(ai::prompts());
    list.extend(desk::prompts());
    list.extend(cold::prompts());
    list.extend(reports::prompts());
    list.extend(audience::prompts());
    list.extend(broadcasts::prompts());
    list.extend(import::prompts());
    list
}

/// Where the CRM's own emails go (a teammate tagged in a manual log): the broadcast outbox, which Communications
/// sends through the default email connection.
pub fn mail_outbox() -> portal_engine::mail::MailOutbox {
    portal_engine::mail::MailOutbox::new("broadcast-messages", "recipient", "subject", "body")
        .set("channel", "email")
        .set("status", "queued")
}

/// The throttled sender every broadcast message waits in.
pub fn senders() -> Vec<portal_engine::sender::SenderKind> {
    vec![broadcasts::sender_kind()]
}

/// The minute sweep of running broadcasts (done, auto-pause), AI calls, and the emails about what is due.
pub fn schedules() -> Vec<portal_engine::schedule::Schedule> {
    let mut all = broadcasts::schedules();
    all.extend(ai_calls::schedules());
    all.extend(answering::schedules());
    all.extend(due::schedules());
    all
}

/// Leads carry a map point (`geo`) for "Nearby".
pub fn geo_modules() -> Vec<String> {
    vec![service::MODULE.to_owned()]
}

/// Saves the location list (checked, stale revision refused) and starts "Locate leads" so every lead is placed
/// from the new list. Answers the saved list, its revision and the job.
pub async fn save_locations(
    records: &portal_engine::records::Records,
    org: &str,
    cities: &[places::Location],
    revision: i64,
    by: &str,
) -> portal_engine::error::ApiResult<(Vec<places::Location>, i64, serde_json::Value)> {
    let clean = places::validate(cities).map_err(service::invalid)?;
    let revision =
        crate::store::save_setting(&records.db, org, "locations", &json!(clean), revision, by)
            .await?;
    let job = records
        .jobs()
        .start(
            org,
            portal_engine::jobs::NewJob::new(LOCATE_JOB, "Locate leads on the map", by)
                .url("/leads"),
        )
        .await?;
    Ok((clean, revision, json!(job)))
}

/// The Services Offered titles for a lead's type and category (the group named like the category).
pub async fn service_titles(
    records: &portal_engine::records::Records,
    org: &str,
    lead_type: &str,
    category: &str,
) -> portal_engine::error::ApiResult<Vec<String>> {
    let category = category.trim();
    if category.is_empty() {
        return Ok(Vec::new());
    }
    let in_group = crate::data::services::titles_for(
        records,
        org,
        lead_type.trim(),
        Some(category.to_owned()),
    )
    .await?;
    // A group is matched without case; titles keep the catalogue order.
    if !in_group.is_empty() {
        return Ok(in_group);
    }
    let rows = crate::data::services::groups(records, org).await?;
    let group = rows["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g["group"].as_str())
        .find(|g| g.eq_ignore_ascii_case(category))
        .map(str::to_owned);
    match group {
        Some(g) => crate::data::services::titles_for(records, org, lead_type.trim(), Some(g)).await,
        None => Ok(Vec::new()),
    }
}

async fn locate_step(ctx: JobCtx) -> Result<Step, String> {
    let at = ctx.cursor.as_ref().and_then(|c| c.as_u64()).unwrap_or(0) as usize;
    let mut all = service::every_lead(&ctx.records, &ctx.org, 50_000)
        .await
        .map_err(|e| e.message)?;
    all.sort_by(|a, b| a.id.cmp(&b.id));
    let total = all.len();
    let (list, revision) = crate::store::locations_of(&ctx.records, &ctx.org)
        .await
        .map_err(|e| e.message)?;
    let mut ok = 0u64;
    let mut stats: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let mut failures = Vec::new();
    for l in all.iter().skip(at).take(places::PLACE_BATCH) {
        if ctx.cancelled().await {
            break;
        }
        match service::place_with(&ctx.records, &ctx.org, l, &list, revision).await {
            Ok(p) => {
                ok += 1;
                *stats
                    .entry(p.unwrap_or_else(|| "unplaced".into()))
                    .or_default() += 1;
            }
            Err(e) => failures.push((l.id.clone(), e.message)),
        }
    }
    let next = at + places::PLACE_BATCH;
    let mut step = if next >= total {
        Step::done().result(json!({ "leads": total }))
    } else {
        Step::more(json!(next))
    };
    if at == 0 {
        step = step.total(total as u64);
    }
    step = step.succeeded(ok);
    for (k, n) in stats {
        step = step.stat(&k, i64::try_from(n).unwrap_or(i64::MAX));
    }
    for (id, message) in failures {
        step = step.failure(id, message);
    }
    Ok(step)
}

async fn rescore_step(ctx: JobCtx) -> Result<Step, String> {
    let at = ctx.cursor.as_ref().and_then(|c| c.as_u64()).unwrap_or(0) as usize;
    let mut all = ctx
        .records
        .all(&ctx.org, service::MODULE, &Map::new())
        .await
        .map_err(|e| e.message)?;
    all.sort_by(|a, b| a.id.cmp(&b.id));
    let total = all.len();
    let actor = ctx.started_by.clone();
    let mut ok = 0u64;
    let mut failures = Vec::new();
    for l in all.iter().skip(at).take(RESCORE_BATCH) {
        if ctx.cancelled().await {
            break;
        }
        match crate::routes::auto_check(None, &ctx.records, &ctx.org, l, &actor).await {
            Ok(_) => ok += 1,
            Err(e) => failures.push((l.id.clone(), e.message)),
        }
    }
    let next = at + RESCORE_BATCH;
    let mut step = if next >= total {
        Step::done().result(json!({ "leads": total }))
    } else {
        Step::more(json!(next))
    };
    if at == 0 {
        step = step.total(total as u64);
    }
    step = step.succeeded(ok);
    for (id, message) in failures {
        step = step.failure(id, message);
    }
    Ok(step)
}
