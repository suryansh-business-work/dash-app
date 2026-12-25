//! The AI portal (ai.dashapp.cloud). The definition (`../portal.json`) holds the records: AI features, the prompt
//! library, automation flows and their runs, usage limits and requests, upload checks and the log of every model
//! call. This crate adds what records alone cannot do: filling that log from the other portals' events, the usage
//! dashboards, the limit checks a call goes through before it runs, answering requests for more, the versions,
//! reviews and public pages of prompts, the flow checks and test runs, and filing upload verdicts.

mod allowances;
mod assistant;
mod automation;
mod budget;
mod calls;
mod desk;
mod flows;
mod inbound;
mod intake;
mod library;
mod limits;
mod mcp;
mod monitor;
mod notetaker;
mod prices;
mod prompts;
mod reports;
mod reviews;
mod routes;
mod runs;
mod scan;
mod stats;
#[cfg(test)]
mod tests;
mod uploads;
mod util;
mod versions;
mod watch;
mod webcall;

use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::http::AppState;
use portal_engine::links::PublicPage;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Ai;

impl Extension for Ai {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let fail = |e: mongodb::error::Error| e.to_string();
            calls::ensure_indexes(records).await.map_err(fail)?;
            intake::ensure_indexes(records).await.map_err(fail)?;
            library::ensure_indexes(records).await.map_err(fail)?;
            versions::ensure_indexes(records).await.map_err(fail)?;
            assistant::ensure_indexes(records).await.map_err(fail)?;
            inbound::ensure_indexes(records).await.map_err(fail)?;
            runs::ensure_indexes(records).await.map_err(fail)?;
            notetaker::ensure_indexes(records).await.map_err(fail)
        })
    }

    fn bindings(&self) -> Vec<String> {
        let mut all = intake::bindings();
        all.push(notetaker::REQUEST_BINDING.to_owned());
        all.push(notetaker::platform::HEARD.to_owned());
        all.push(portal_engine::asks::HEARD.to_owned());
        all.push(watch::BINDING.to_owned());
        all.extend(notetaker::DELIVERY_NEWS.map(str::to_owned));
        all
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if notetaker::is_request(ev) {
                return notetaker::on_request(records, ev)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == portal_engine::asks::HEARD {
                return notetaker::CALENDARS
                    .heard(records, ev)
                    .await
                    .map_err(|e| e.to_string());
            }
            if notetaker::is_delivery_news(ev) {
                return notetaker::on_delivery_news(records, ev)
                    .await
                    .map_err(|e| e.message);
            }
            if ev.kind == notetaker::platform::HEARD {
                return notetaker::platform::on_event(records, ev).await;
            }
            if watch::is_upload(ev) {
                return watch::on_upload(records, ev).await.map_err(|e| e.message);
            }
            intake::on_event(records, ev).await
        })
    }

    /// The help knows the pages of every portal from what the portals say they are made of.
    fn definitions(&self) -> bool {
        true
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        prices::before_write(draft);
        Box::pin(async move {
            watch::before_write(records, draft).await?;
            notetaker::before_rule(records, draft).await?;
            library::before_write(records, draft).await
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        routes::router()
            .merge(assistant::routes::router())
            .merge(notetaker::router())
    }

    /// The assistant answers in the header of every portal.
    fn shared(&self) -> &'static [&'static str] {
        assistant::routes::SHARED
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        notetaker::public_router()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        let mut all = mcp::tools();
        all.extend(notetaker::tools());
        all
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let day = Duration::from_secs(24 * 3600);
        let mut all = vec![
            Schedule::every("ai.tidy-calls", day, calls::tidy),
            Schedule::every("ai.flow-runs", Duration::from_secs(60), runs::resume),
            Schedule::every("ai.upload-checks", Duration::from_secs(60), scan::waiting),
        ];
        all.extend(notetaker::schedules());
        all
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        let mut all = reviews::ai_prompts();
        all.extend(assistant::turn::ai_prompts());
        all.extend(assistant::help::ai_prompts());
        all.extend(runs::ai_prompts());
        all.extend(scan::ai_prompts());
        all.extend(notetaker::ai_prompts());
        all
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        vec![library::public_page()]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Ai)))
}
