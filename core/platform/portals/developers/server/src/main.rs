//! The Developers portal (developers.dashapp.cloud). The definition (`../portal.json`) holds the records; this crate
//! adds API keys and clients, the key API (`/api/v1`), signed webhooks with their deliveries, the logs, and the health
//! page. `catalogue.rs` is the one list of what the API can do: the router, the docs, the tests and MCP read it.

mod api;
#[cfg(test)]
mod api_tests;
mod catalogue;
mod clients;
mod common;
mod deliveries;
mod health;
mod hooks;
#[cfg(test)]
mod hooks_tests;
mod issue;
mod keys;
mod logs;
mod mask;
mod mcp;
mod net;
mod records;
#[cfg(test)]
mod records_tests;
mod routes;
mod stats;
#[cfg(test)]
mod tests;

use axum::Router;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Extension};
use portal_engine::http::AppState;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

#[derive(Default)]
pub struct Developers {
    net: net::Net,
    inside: records::Inside,
}

impl Extension for Developers {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let done = common::ensure_indexes(records).await;
            done.map_err(|e| e.to_string())
        })
    }

    /// What happens to records anywhere: for webhooks, the event feed and the integration log.
    fn bindings(&self) -> Vec<String> {
        let of = |(action, _): &(&str, &str)| format!("*.*.{action}");
        catalogue::ACTIONS.iter().map(of).collect()
    }

    /// Webhooks and the docs know every portal's modules, fields and which of them are private.
    fn definitions(&self) -> bool {
        true
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            logs::on_event(records, ev).await.map_err(|e| e.message)?;
            let done = deliveries::on_event(records, ev).await;
            done.map_err(|e| e.message)
        })
    }

    fn routes(self: Arc<Self>) -> Router<AppState> {
        routes::router(self)
    }

    fn public_routes(self: Arc<Self>) -> Router<AppState> {
        api::router(self)
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools(&self)
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let send = move |records: Records| {
            let ext = self.clone();
            async move {
                let done = deliveries::run(&records, &ext.net).await;
                done.map(|_| ()).map_err(|e| e.message)
            }
        };
        let often = Duration::from_secs(10);
        vec![Schedule::every("developers.deliveries", often, send)]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    let ext = Developers {
        inside: records::Inside::from_env(),
        ..Developers::default()
    };
    portal_engine::run_with(DEFINITION, Some(Arc::new(ext)))
}
