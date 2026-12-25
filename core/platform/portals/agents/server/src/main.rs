//! The Agents portal (agents.dashapp.cloud): chat bots that answer customers on WhatsApp. The definition
//! (`../portal.json`) holds the bots, numbers, contacts, messages and handovers; this crate is the live engine that
//! runs the bots (`engine.rs`), what a bot is made of (`flow.rs`), the live chats and the history.

mod bots;
mod chats;
mod engine;
mod flow;
mod mcp;
mod report;
mod routes;
mod store;
mod templates;
#[cfg(test)]
mod tests;

use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, Via, WriteKind};
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::values::FieldErrors;
use serde_json::{Value, json};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// Chats show the pictures people and bots sent, which other hosts serve; nothing else may load from outside.
const CSP: &str = "default-src 'self'; img-src 'self' data: https:; media-src 'self' https:; style-src 'self' 'unsafe-inline'; \
font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";

pub struct Agents;

impl Extension for Agents {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            store::ensure(records).await.map_err(|e| e.to_string())?;
            templates::ensure(records).await.map_err(|e| e.to_string())
        })
    }

    fn bindings(&self) -> Vec<String> {
        vec![
            "integrations.inbound-messages.created".into(),
            "integrations.numbers.*".into(),
            "integrations.templates.*".into(),
        ]
    }

    /// A message is only put in its chat's inbox here: the bot runs beside the queue, because its model steps wait for
    /// an answer that comes through this same queue.
    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let done = match ev.kind.as_str() {
                "integrations.inbound-messages.created" => chats::on_message(records, ev).await,
                k if k.starts_with("integrations.numbers.") => bots::on_number(records, ev).await,
                k if k.starts_with("integrations.templates.") => {
                    templates::on_template(records, ev).await
                }
                _ => Ok(()),
            };
            done.map_err(|e| format!("{}: {:?}", e.message, e.extra))
        })
    }

    fn before_write<'a>(
        &'a self,
        _records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            match (draft.module.as_str(), draft.kind) {
                ("contacts", WriteKind::Create | WriteKind::Update) => contact(draft),
                ("messages", WriteKind::Update) if draft.via == Via::Reaction => {
                    keep_progress(draft);
                    Ok(())
                }
                _ => Ok(()),
            }
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<portal_engine::mcp::McpTool> {
        mcp::tools()
    }

    fn csp(&self) -> Option<&'static str> {
        Some(CSP)
    }

    fn ai_prompts(&self) -> Vec<portal_engine::ai::PromptDef> {
        engine::prompts()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "agents.timers",
            Duration::from_secs(2),
            |records| async move { engine::sweep(&records).await },
        )]
    }
}

/// A contact's phone is kept in E.164, so a message finds it, and the day of an opt-out is filled in.
fn contact(draft: &mut Draft) -> ApiResult<()> {
    let phone = flow::phone(draft.text("phone"), true).ok_or_else(|| {
        let mut errors = FieldErrors::new();
        errors.insert(
            "phone".into(),
            "Write it with its country code, like +91 98765 43210.".into(),
        );
        ApiError::invalid(errors)
    })?;
    draft.values.insert("phone".into(), json!(phone));
    let out = store::yes(&draft.values, "optedOut");
    let was = draft
        .current
        .as_ref()
        .filter(|c| store::yes(&c.values, "optedOut"))
        .and_then(|c| c.values.get("optedOutAt").cloned());
    let at = match (out, was) {
        (false, _) => Value::Null,
        (true, Some(at)) => at,
        (true, None) => json!(store::iso(store::now_ms())),
    };
    draft.values.insert("optedOutAt".into(), at);
    Ok(())
}

/// Reports of a message may come out of order: "sent" after "read" does not take it back.
fn keep_progress(draft: &mut Draft) {
    let rank = |s: &str| {
        ["queued", "failed", "sent", "delivered", "read"]
            .iter()
            .position(|x| *x == s)
    };
    let was = draft.was("status").to_owned();
    if rank(&was) > rank(draft.text("status")) {
        draft.values.insert("status".into(), json!(was));
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Agents)))
}
