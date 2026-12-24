//! The Fleet portal (fleet.dashapp.cloud): deliveries of every other portal, of the team and of apps outside. The definition
//! (`../portal.json`) holds the records; riders, zones and fees are edited through the engine's API. Jobs, stops, offers,
//! earnings and settlements change only through this crate's rules (see each module).

mod desk;
mod dispatch;
mod hear;
mod jobs;
mod notify;
mod price;
mod public;
mod ride;
mod screens;
mod settings;
#[cfg(test)]
mod tests;
mod tools;

use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, WriteKind};
use portal_engine::http::AppState;
use portal_engine::kit;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::{Schedule, orgs};
use serde_json::{Value, json};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Fleet;

/// What only a rider's work changes, on their record.
const OWN: [&str; 7] = ["duty", "lat", "lng", "seenAt", "cash", "rating", "ratings"];

/// What the rules look records up by.
const INDEXES: &[(&str, &str)] = &[
    ("jobs", "values.status"),
    ("jobs", "values.record"),
    ("jobs", "values.rider"),
    ("jobs", "values.trackUrl"),
    ("jobs", "values.closedAt"),
    ("stops", "values.job"),
    ("offers", "values.job"),
    ("offers", "values.status"),
    ("earnings", "values.rider"),
];

/// Rules on the generic screens and MCP: numbers that make sense, and what the portal keeps by itself.
fn guard(d: &mut Draft) -> ApiResult<()> {
    if !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let limits: &[(&str, f64, f64)] = match d.module.as_str() {
        "riders" => &[("payPerJob", 0.0, 1e5), ("payPerKm", 0.0, 1e5)],
        "zones" => &[
            ("lat", -90.0, 90.0),
            ("lng", -180.0, 180.0),
            ("radiusKm", 0.1, 500.0),
        ],
        "fees" => &[
            ("base", 0.0, 1e6),
            ("freeKm", 0.0, 1e4),
            ("perKm", 0.0, 1e5),
            ("perStop", 0.0, 1e5),
            ("codFee", 0.0, 1e5),
            ("rushPercent", 0.0, 500.0),
        ],
        _ => &[],
    };
    kit::within(&d.values, limits)?;
    if d.module == "riders" {
        for key in OWN {
            let kept = d.current.as_ref().and_then(|c| c.values.get(key).cloned());
            let new = if key == "duty" {
                json!("off")
            } else {
                Value::Null
            };
            d.values.insert(key.into(), kept.unwrap_or(new));
        }
    }
    Ok(())
}

impl Extension for Fleet {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(kit::indexes(records, INDEXES))
    }

    fn bindings(&self) -> Vec<String> {
        hear::HEARD.map(str::to_owned).to_vec()
    }

    fn before_write<'a>(
        &'a self,
        _: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move { guard(draft) })
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(hear::hear(records, ev))
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        desk::router().merge(screens::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        public::router()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let every = Duration::from_secs(10);
        vec![Schedule::every("fleet.dispatch", every, round)]
    }
}

async fn round(records: Records) -> Result<(), String> {
    for org in orgs(&records).await? {
        if let Err(e) = dispatch::round(&records, &org).await {
            tracing::warn!(org, error = %e.message, "fleet round");
        }
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Fleet)))
}
