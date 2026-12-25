//! The Realstate portal (realstate.dashapp.cloud): a real estate developer's sales and after-sales desk. Projects, towers and
//! units with a lock on every unit, buyers matched to units, cost sheets, bookings with payment plans, dues, receipts,
//! demand letters and reminders, channel partners and their brokerage, home loans, RERA records, land, construction
//! work, purchases and stock, rentals and the handover of keys. The definition (`../portal.json`) holds the records;
//! units, quotes, bookings, dues, receipts and notices change only through this crate so the money always adds up.

// Amounts in tests are written as rupees_paise, e.g. 3_600_00.
#![cfg_attr(test, allow(clippy::inconsistent_digit_grouping))]

mod app_partner;
mod app_snags;
mod app_units;
mod clock;
mod guard;
mod inventory;
mod kit;
mod leads;
mod ledger;
mod matching;
mod me;
mod plans;
mod pricing;
mod quotes;
mod routes;
mod sales;
mod screens;
mod settings;
mod stock;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_app;
#[cfg(test)]
mod tests_me;
mod tools;

use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::ApiResult;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::http::AppState;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// The module of messages Communications sends.
pub const NOTICES: &str = "notices";

pub struct Realstate;

async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let keys: [(&str, Document); 12] = [
        (
            "units",
            doc! { "orgId": 1, "values.project": 1, "values.status": 1 },
        ),
        ("units", doc! { "orgId": 1, "values.heldBy": 1 }),
        ("buyers", doc! { "orgId": 1, "values.phone": 1 }),
        ("buyers", doc! { "orgId": 1, "values.email": 1 }),
        ("dues", doc! { "orgId": 1, "values.booking": 1 }),
        (
            "dues",
            doc! { "orgId": 1, "values.status": 1, "values.dueOn": 1 },
        ),
        ("receipts", doc! { "orgId": 1, "values.booking": 1 }),
        ("bookings", doc! { "orgId": 1, "values.unit": 1 }),
        ("bookings", doc! { "orgId": 1, "values.partner": 1 }),
        ("buyers", doc! { "orgId": 1, "values.partner": 1 }),
        ("snags", doc! { "orgId": 1, "values.unit": 1 }),
        ("purchases", doc! { "orgId": 1, "values.project": 1 }),
    ];
    for (coll, k) in keys {
        let index = IndexModel::builder()
            .keys(k)
            .options(IndexOptions::default())
            .build();
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await?;
    }
    Ok(())
}

impl Extension for Realstate {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { indexes(records).await.map_err(|e| e.to_string()) })
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(guard::check(records, draft))
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        routes::router()
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        leads::router()
            .merge(me::router())
            .merge(app_units::router())
            .merge(app_snags::router())
            .merge(app_partner::router())
            .merge(screens::router())
    }

    fn customers(&self) -> bool {
        true
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "realstate.clock",
            Duration::from_secs(300),
            clock::round,
        )]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Realstate)))
}
