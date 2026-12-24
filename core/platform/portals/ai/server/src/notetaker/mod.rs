//! The Note Taker: a bot that joins a Google Meet meeting as a guest, hears it, and leaves the organization with a
//! transcript and written notes (summary, decisions, action items and more). A meeting is a record of `meetings`; its
//! notes, transcript lines, recorded parts and activity trail live in collections of their own that no generic screen
//! or event shows. The capture itself is done by a separate service behind [`worker::CaptureWorker`]; without it a
//! person can still paste or upload a transcript and get the same notes.
//!
//! Who sees what: people see the meetings they own, owners and admins see every meeting, and the organization may name
//! more people who may read every meeting (`access`). Only the owner and the managers change a meeting.

mod access;
mod actions;
mod calendar;
mod callback;
mod deliveries;
mod engine;
mod export;
mod library;
mod mcp;
mod notes;
pub mod platform;
mod requests;
mod retention;
mod routes;
mod screens;
pub mod settings;
mod sharing;
mod speakers;
mod store;
mod tell;
pub mod transcript;
mod view;
pub mod worker;

use portal_engine::ai::PromptDef;
use portal_engine::http::AppState;
use portal_engine::mcp::McpTool;
use portal_engine::schedule::Schedule;
use std::time::Duration;

pub use calendar::LINE as CALENDARS;
pub use deliveries::{
    HEARD as DELIVERY_NEWS, before_write as before_rule, is_news as is_delivery_news,
    on_news as on_delivery_news,
};
pub use library::{push as push_prompt, sync as sync_prompts};
pub use requests::{BINDING as REQUEST_BINDING, is_request, on_event as on_request};

pub async fn ensure_indexes(
    records: &portal_engine::records::Records,
) -> Result<(), mongodb::error::Error> {
    store::ensure_indexes(records).await?;
    requests::ensure_indexes(records).await?;
    deliveries::ensure_indexes(records).await?;
    calendar::ensure_indexes(records).await
}

#[cfg(test)]
pub use notes::Notes;
#[cfg(test)]
pub use {
    calendar::sweep as read_calendars, deliveries::sweep as send_deliveries, engine::tick,
    retention::sweep,
};

/// Keeps notes of a meeting as if they were just written, and plans what the rules send.
#[cfg(test)]
pub async fn plan_for_test(
    records: &portal_engine::records::Records,
    org: &str,
    m: &portal_engine::records::RecordView,
    notes: &Notes,
) {
    store::save_notes(records, org, &m.id, notes, store::ACTOR)
        .await
        .unwrap();
    deliveries::plan(records, org, m, "ready").await.unwrap();
}

pub fn router() -> axum::Router<AppState> {
    routes::router().merge(screens::router())
}

/// Routes the capture worker calls: no session, signed instead.
pub fn public_router() -> axum::Router<AppState> {
    callback::router()
}

pub fn tools() -> Vec<McpTool> {
    mcp::tools()
}

pub fn ai_prompts() -> Vec<PromptDef> {
    notes::ai_prompts()
}

pub fn schedules() -> Vec<Schedule> {
    vec![
        Schedule::every("ai.notetaker", Duration::from_secs(20), engine::tick)
            .lease(Duration::from_secs(600)),
        Schedule::every(
            "ai.notetaker-health",
            Duration::from_secs(15),
            platform::tell,
        ),
        Schedule::every(
            "ai.notetaker-retention",
            Duration::from_secs(3600),
            retention::sweep,
        ),
        Schedule::every(
            "ai.notetaker-calendar",
            Duration::from_secs(300),
            calendar::sweep,
        )
        .lease(Duration::from_secs(600)),
        Schedule::every(
            "ai.notetaker-deliveries",
            Duration::from_secs(30),
            deliveries::sweep,
        )
        .lease(Duration::from_secs(900)),
    ]
}

/// The feature keys of the notes prompts start with this: what they send is never kept in the call log.
pub const PRIVATE_PREFIX: &str = "notetaker.";

/// Whether an AI call belongs to the Note Taker (its texts are meeting words and are never kept in the call log).
pub fn is_private(feature: &str) -> bool {
    feature.starts_with(PRIVATE_PREFIX)
}
