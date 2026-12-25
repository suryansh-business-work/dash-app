//! The Tests portal (tests.dashapp.cloud). The definition (`../portal.json`) holds the records people keep (projects,
//! suites, cases, plans, bugs) and the ones this crate writes (test runs, manual runs and their results). This crate
//! adds the intake any CI sends results to (`intake`), what is read from the runs (`runs`: failures, comparison, flaky
//! tests, trends), release confidence (`confidence`), and running cases by hand (`manual`). It never runs a test,
//! executes anything it is sent or opens a link it is given.

mod bug_page;
mod bug_share;
mod bugs;
mod case_files;
mod case_log;
mod code;
mod confidence;
mod coverage;
mod desk;
mod e2e;
mod errors;
#[cfg(test)]
mod files_tests;
mod github;
mod intake;
mod inventory;
mod junit;
mod load;
mod manual;
mod mcp;
mod overview;
mod platform;
mod platform_mcp;
#[cfg(test)]
mod platform_tests;
mod prefs;
mod report;
mod routes;
mod runs;
mod safety;
mod scenarios;
mod settings;
mod steps;
#[cfg(test)]
mod story_tests;
mod stress;
#[cfg(test)]
mod tests;
mod tickets;
mod tokens;
mod util;
mod xml;

use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Tests;

impl Extension for Tests {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            github::LINE
                .ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            stress::ensure_indexes(records)
                .await
                .map_err(|e| e.to_string())?;
            runs::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(desk::before_write(records, draft))
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == portal_engine::asks::HEARD {
                return github::LINE.heard(records, ev).await;
            }
            let done = async {
                case_log::on_event(records, ev).await?;
                case_files::on_event(records, ev).await?;
                e2e::on_event(records, ev).await?;
                errors::on_event(records, ev).await?;
                stress::on_event(records, ev).await?;
                tickets::on_event(records, ev).await
            };
            done.await.map_err(|e| format!("{e:?}"))
        })
    }

    fn bindings(&self) -> Vec<String> {
        let mut all = errors::bindings();
        all.push(case_log::HEARD.into());
        all.push(e2e::HEARD.into());
        all.push(tickets::HEARD.into());
        all.push(stress::LOAD.into());
        all.push(portal_engine::asks::HEARD.into());
        all
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router()
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        intake::router().merge(stress::router())
    }

    fn public_pages(self: Arc<Self>) -> Vec<portal_engine::links::PublicPage> {
        vec![bug_share::page()]
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            Schedule::every(
                "tests.cleanup",
                Duration::from_secs(6 * 3600),
                |records| async move { settings::cleanup(&records).await },
            ),
            // Scheduled end to end runs, runs that never reported, the safety mode's end, and stress tests whose
            // runner went away. A run's start waits for Integrations, so the lease is longer than usual.
            Schedule::every(
                "tests.runs",
                Duration::from_secs(60),
                |records| async move {
                    e2e::tick(&records).await?;
                    stress::tick(&records).await
                },
            )
            .lease(Duration::from_secs(120)),
        ]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Tests)))
}
