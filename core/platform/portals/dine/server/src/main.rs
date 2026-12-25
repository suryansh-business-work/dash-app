//! The Dine portal (dine.dashapp.cloud): restaurants and cafes with one or many places. The definition
//! (`../portal.json`) holds the records; setup (restaurants, tables, menu, recipes) is edited through the engine's API.
//! Orders, kitchen tickets, payments and reservations change only through this crate's rules (see each module).
//!
//! Other portals do the rest: Customers signs guests in to the food app and keeps their timeline, Fleet brings
//! deliveries, Inventory brings the ingredients and takes what the kitchen used off the stock, Integrations takes payments online, Communications
//! sends the messages (`dine.notices.*`), Finance books the money.

mod app;
mod cart;
mod desk;
mod floor;
mod kitchen;
mod market;
mod menu;
mod notify;
mod orders;
mod public;
mod reserve;
mod screens;
mod seat;
mod seek;
mod settings;
mod team;
#[cfg(test)]
mod tests;
mod tools;

use crate::kit::{Get, random_code};
use portal_engine::checkout;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, WriteKind};
use portal_engine::http::AppState;
use portal_engine::kit;
use portal_engine::mcp::McpTool;
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::{Schedule, orgs};
use serde_json::json;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Dine;

const JOBS: [&str; 2] = ["fleet.jobs.created", "fleet.jobs.updated"];
const ITEMS: [&str; 2] = ["inventory.items.created", "inventory.items.updated"];

/// What the rules look records up by.
const INDEXES: &[(&str, &str)] = &[
    ("orders", "values.status"),
    ("orders", "values.table"),
    ("orders", "values.customer"),
    ("orders", "values.closedAt"),
    ("lines", "values.order"),
    ("lines", "values.ticket"),
    ("tickets", "values.order"),
    ("tickets", "values.status"),
    ("payments", "values.order"),
    ("choices", "values.dish"),
    ("recipes", "values.dish"),
    ("tables", "values.code"),
    ("reservations", "values.startsAt"),
    ("reservations", "values.customer"),
];

/// Rules on the generic screens and MCP: numbers that make sense, and what the portal keeps by itself.
fn guard(d: &mut Draft) -> ApiResult<()> {
    if !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let limits: &[(&str, f64, f64)] = match d.module.as_str() {
        "branches" => &[
            ("minOrder", 0.0, 1e6),
            ("deliveryFee", 0.0, 1e5),
            ("packing", 0.0, 1e5),
            ("minutes", 0.0, 600.0),
            ("lat", -90.0, 90.0),
            ("lng", -180.0, 180.0),
        ],
        "tables" => &[("seats", 1.0, 200.0)],
        "dishes" => &[("price", 0.0, 1e6), ("taxPercent", 0.0, 100.0)],
        "choices" => &[("price", -1e6, 1e6)],
        "ingredients" => &[("cost", 0.0, 1e7)],
        "recipes" => &[("quantity", 0.0001, 1e5)],
        _ => &[],
    };
    kit::within(&d.values, limits)?;
    if d.module == "tables" {
        // The code on the printed QR stays with its table.
        let code = match d.current.as_ref().map(|c| c.s("code")) {
            Some(code) if !code.is_empty() => code.to_owned(),
            _ => random_code(12),
        };
        d.values.insert("code".into(), json!(code));
    }
    Ok(())
}

impl Extension for Dine {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            kit::indexes(records, INDEXES).await?;
            cart::indexes(records).await.map_err(|e| e.to_string())?;
            checkout::indexes(records).await.map_err(|e| e.to_string())
        })
    }

    fn bindings(&self) -> Vec<String> {
        let all = checkout::HEARD.iter().chain(&JOBS).chain(&ITEMS);
        all.map(|k| (*k).to_owned()).collect()
    }

    fn customers(&self) -> bool {
        true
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
        Box::pin(async move {
            if JOBS.contains(&ev.kind.as_str()) {
                public::rider(records, ev).await
            } else if ITEMS.contains(&ev.kind.as_str()) {
                menu::stocked(records, ev).await
            } else {
                public::money(records, ev).await
            }
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        desk::router().merge(team::router()).merge(market::team())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        public::router()
            .merge(app::router())
            .merge(seat::router())
            .merge(market::router())
    }

    fn public_uploads(self: Arc<Self>) -> axum::Router<AppState> {
        seat::uploads()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let every = Duration::from_secs(600);
        vec![Schedule::every("dine.round", every, round)]
    }
}

/// Every ten minutes: reminders of reservations.
async fn round(records: Records) -> Result<(), String> {
    let who = Actor::person("system@dine");
    for org in orgs(&records).await? {
        if let Err(e) = reserve::remind(&records, &org, &who).await {
            tracing::warn!(org, error = %e.message, "dine round");
        }
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Dine)))
}
