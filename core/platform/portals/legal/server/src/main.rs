//! The Legal portal (legal.dashapp.cloud). The definition (`../portal.json`) holds the records; this crate adds what
//! a plain record write cannot express: reference numbers, the versions every edit of a document or policy keeps,
//! templates with variables, signing by email with its evidence (and the lock that follows), PDFs, acceptances per
//! wording (also of what people accept and sign in the Employee portal), the emails people get, the grievance and appeal decisions, the verdicts on reported content, reminders, the
//! public legal pages, and what the organization's own apps ask with a key.

mod apikeys;
mod apps;
mod compliance;
mod content_check;
mod copies;
mod from_employee;
mod from_hr;
mod from_support;
mod groups;
mod html;
mod intake;
mod mail;
mod pdf;
mod reports;
mod routes;
mod rules;
mod settings;
mod signing;
mod snapshots;
#[cfg(test)]
mod tests;
mod tools;
mod types;
mod word;
mod work;

use axum::Router;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::http::AppState;
use portal_engine::links::PublicPage;
use portal_engine::mail::MailOutbox;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::setup::SNAPSHOT_REQUEST;
use std::process::ExitCode;
use std::sync::Arc;

pub struct Legal;

/// Tech closed somebody's account: what they accepted says so.
const ACCOUNT_DELETED: &str = "tech.deletion-requests.updated";

impl Extension for Legal {
    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(compliance::before_write(records, draft))
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let done = match ev.kind.as_str() {
                ACCOUNT_DELETED => {
                    let get = |k: &str| ev.data["values"][k].as_str().unwrap_or_default();
                    if get("status") != "completed" || get("email").is_empty() {
                        return Ok(());
                    }
                    let email = get("email").to_lowercase();
                    routes::account_deleted(records, &ev.org_id, &email, "legal@events").await
                }
                kind if from_support::EVENTS.contains(&kind) => {
                    from_support::take(records, ev).await
                }
                kind if from_hr::EVENTS.contains(&kind) => from_hr::take(records, ev).await,
                kind if from_employee::EVENTS.contains(&kind) => {
                    from_employee::take(records, ev).await
                }
                SNAPSHOT_REQUEST if records.events => snapshots::retell(records, ev).await,
                _ => Ok(()),
            };
            done.map_err(|e| format!("{e:?}"))
        })
    }

    fn bindings(&self) -> Vec<String> {
        let mut all = from_support::EVENTS.to_vec();
        all.extend(from_hr::EVENTS);
        all.extend(from_employee::EVENTS);
        all.extend([ACCOUNT_DELETED, SNAPSHOT_REQUEST]);
        all.into_iter().map(Into::into).collect()
    }

    fn routes(self: Arc<Self>) -> Router<AppState> {
        routes::router(self)
    }

    fn public_routes(self: Arc<Self>) -> Router<AppState> {
        signing::public_router()
            .merge(copies::public_router())
            .merge(intake::router())
            .merge(apps::router())
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        vec![signing::page(), copies::page()]
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![work::schedule()]
    }

    fn ai_prompts(&self) -> Vec<portal_engine::ai::PromptDef> {
        content_check::prompts()
    }

    fn mail_outbox(&self) -> Option<MailOutbox> {
        Some(mail::outbox())
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Legal)))
}
