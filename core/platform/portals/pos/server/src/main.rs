//! The Counter POS portal (pos.dashapp.cloud): a till for any counter business. Bills with discounts, tax and split
//! payments, staff PINs, registers and shifts, a manager's PIN for big discounts, voids and refunds, sales sent once even
//! when the counter was offline, paired devices, reports, offers and coupons. Switched on in Settings, table service:
//! a menu, the floor, orders from the counter or a table QR, a kitchen screen and a live desk. The definition
//! (`../portal.json`) holds the records; bills, shifts, refunds, devices and orders change only through this crate.

mod after;
mod checks;
mod counter;
mod coupons;
mod desk;
mod devices;
mod food_routes;
mod food_tools;
mod guard;
mod guest;
mod kitchen;
mod live;
mod menu;
mod notify;
mod offers;
mod orders;
mod pay;
mod pricing;
mod public;
mod report;
mod routes;
mod rules;
mod sales;
mod service;
mod shifts;
mod staff;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_food;
mod tools;

use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::http::AppState;
use portal_engine::links::PublicPage;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use std::process::ExitCode;
use std::sync::Arc;

pub struct Pos;

async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    // A bill is made once for the id the counter sent, even when two requests race.
    let once = IndexModel::builder()
        .keys(doc! { "orgId": 1, "source": 1 })
        .options(
            IndexOptions::builder()
                .unique(true)
                .partial_filter_expression(doc! { "source": { "$type": "string" } })
                .name("pos_source_once".to_owned())
                .build(),
        )
        .build();
    records
        .db
        .collection::<Document>("sales")
        .create_index(once)
        .await?;
    for (coll, keys) in [
        ("sales", doc! { "orgId": 1, "values.shift": 1 }),
        ("sales", doc! { "orgId": 1, "values.soldAt": -1 }),
        ("refunds", doc! { "orgId": 1, "values.shift": 1 }),
        ("devices", doc! { "orgId": 1, "detail.tokenHash": 1 }),
        ("devices", doc! { "orgId": 1, "detail.codeHash": 1 }),
        (
            "orders",
            doc! { "orgId": 1, "values.table": 1, "values.status": 1 },
        ),
        ("orders", doc! { "orgId": 1, "detail.pay.request": 1 }),
        ("orders", doc! { "orgId": 1, "values.placedAt": -1 }),
        (
            "tickets",
            doc! { "orgId": 1, "values.status": 1, "values.station": 1 },
        ),
        (
            "requests",
            doc! { "orgId": 1, "values.table": 1, "values.status": 1 },
        ),
        (
            "sessions",
            doc! { "orgId": 1, "values.table": 1, "values.status": 1 },
        ),
        (
            "shifts",
            doc! { "orgId": 1, "values.register": 1, "values.status": 1 },
        ),
    ] {
        let index = IndexModel::builder().keys(keys).build();
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await?;
    }
    Ok(())
}

impl Extension for Pos {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { indexes(records).await.map_err(|e| e.to_string()) })
    }

    fn before_write<'a>(
        &'a self,
        _records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move { guard::check(draft) })
    }

    fn bindings(&self) -> Vec<String> {
        vec![pay::PAGES.to_owned(), pay::PAYMENTS.to_owned()]
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(pay::heard(records, ev))
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        routes::router().merge(food_routes::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        public::router()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        let mut all = tools::tools();
        all.extend(food_tools::tools());
        all
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        guest::pages()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Pos)))
}
