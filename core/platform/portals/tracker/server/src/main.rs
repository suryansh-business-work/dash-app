//! The Time Tracker portal (tracker.dashapp.cloud): the server of the desktop app that records work time, and the pages
//! that show it. Every organization decides what is recorded and for how long (`settings`), nothing is stored without
//! the person's consent to exactly that (`consent`), and nobody sees more than they may (`people::Viewer`).

mod arrangements;
mod attend;
mod billing;
mod breaks;
mod bugs;
mod builds;
mod claims;
mod consent;
mod device;
mod health;
mod hours;
mod invoices;
mod mail;
mod mcp;
mod messages;
mod pair;
mod people;
mod places;
mod policies;
mod projects;
mod refusal;
mod releases;
mod reports;
mod routes;
mod settings;
mod shots;
mod store;
mod sweep;
mod sync;
mod team;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_app;
#[cfg(test)]
mod tests_device;
#[cfg(test)]
mod tests_linked;
#[cfg(test)]
mod tests_team;
#[cfg(test)]
mod tests_tickets;
mod tickets;
mod workplaces;
mod zone;

use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::http::AppState;
use portal_engine::mail::MailOutbox;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::setup::SNAPSHOT_REQUEST;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Tracker;

impl Extension for Tracker {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            store::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(projects::before_write(records, draft))
    }

    fn bindings(&self) -> Vec<String> {
        vec![
            invoices::BINDING.into(),
            policies::BINDING.into(),
            arrangements::BINDING.into(),
            workplaces::BINDING.into(),
            bugs::WANTED.into(),
            tickets::TASKS.into(),
            tickets::COMMENTS.into(),
            SNAPSHOT_REQUEST.into(),
        ]
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let of = |k: &str| ev.data[k].as_str().unwrap_or_default();
            match ev.kind.as_str() {
                "superadmin.org.deleted" => store::forget_org(&records.db, of("slug"))
                    .await
                    .map_err(|e| e.to_string()),
                "superadmin.member.removed" => people::left(records, of("org"), of("email"))
                    .await
                    .map_err(|e| e.message),
                kind if kind.starts_with("finance.invoices.") => {
                    invoices::heard(records, ev).await.map_err(|e| e.message)
                }
                arrangements::BINDING => arrangements::heard(records, ev)
                    .await
                    .map_err(|e| e.message),
                workplaces::BINDING => workplaces::heard(records, ev).await.map_err(|e| e.message),
                kind if ev.source == "tracker" && tickets::hears(kind) => {
                    tickets::heard(records, ev).await.map_err(|e| e.message)
                }
                bugs::WANTED => bugs::heard(records, ev).await.map_err(|e| e.message),
                SNAPSHOT_REQUEST if ev.source == "employee" => {
                    billing::tell_all_pay(records).await.map_err(|e| e.message)
                }
                kind if kind.starts_with("legal.policies.") => {
                    policies::heard(records, ev).await.map_err(|e| e.message)
                }
                _ => Ok(()),
            }
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        routes::router().merge(tickets::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        device::routes()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }

    fn mail_outbox(&self) -> Option<MailOutbox> {
        Some(mail::outbox())
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            Schedule::every(
                "tracker.totals",
                Duration::from_secs(600),
                |records| async move {
                    hours::publish(&records)
                        .await
                        .map(drop)
                        .map_err(|e| e.message)
                },
            ),
            Schedule::every(
                "tracker.mails",
                Duration::from_secs(900),
                |records| async move { reports::send_due(&records, &portal_url("tracker")).await },
            ),
            Schedule::every(
                "tracker.due",
                Duration::from_secs(1800),
                |records| async move { tickets::remind(&records).await },
            ),
            Schedule::every(
                "tracker.sweep",
                Duration::from_secs(3600),
                |records| async move { sweep::all(&records).await },
            )
            .lease(Duration::from_secs(1800)),
        ]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Tracker)))
}
