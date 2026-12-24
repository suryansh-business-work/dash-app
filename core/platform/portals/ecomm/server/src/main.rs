//! The Ecomm portal (ecomm.dashapp.cloud): the online shop of an organization. The definition (`../portal.json`) holds
//! the records; categories, brands, tax rates and shipping rates are edited through the engine's API with the rules of
//! [`guard`]. Products, stock, orders, returns, customers, reviews and points change only through this crate's own
//! routes and tools, in transactions: what an order costs is worked out here in whole minor units, and two orders
//! cannot sell the same last piece.

mod accounts;
mod activity;
mod ai;
mod alerts;
mod bags;
mod bulk;
mod carts;
mod collections;
mod coupons;
mod credit;
mod customers;
mod dashboard;
mod giftcards;
mod guard;
mod links;
mod mcp;
mod menus;
mod money;
mod notices;
mod online;
mod orders;
mod own;
mod parcels;
mod passwords;
mod phones;
mod pictures;
mod postcodes;
mod pricing;
mod products;
mod questions;
mod referrals;
mod remittances;
mod returns;
mod reviews;
mod routes;
mod sections;
mod settings;
mod stock;
mod store;
mod subscriptions;
mod team;
#[cfg(test)]
mod tests;
mod tx;
mod util;
mod vendors;
mod warehouses;

use mongodb::IndexModel;
use mongodb::bson::{Bson, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Ecomm;

/// What no two live records of an organization may share, also when they are written at the same moment.
async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let unique = |key: &str, only: Document| {
        IndexModel::builder()
            .keys(doc! { "orgId": 1, key: 1 })
            .options(
                IndexOptions::builder()
                    .name(format!("one_{}", key.replace('.', "_")))
                    .unique(true)
                    .partial_filter_expression(only)
                    .build(),
            )
            .build()
    };
    for (module, key) in [
        ("products", "detail.variants.sku"),
        ("products", "values.slug"),
        ("orders", "values.number"),
        ("orders", "values.reference"),
        ("orders", "detail.key"),
        ("returns", "values.number"),
        ("customers", "values.email"),
        ("customers", "detail.code"),
        ("customers", "detail.app"),
    ] {
        let only = doc! { "deletedAt": Bson::Null, key: { "$type": "string" } };
        records.coll(module).create_index(unique(key, only)).await?;
    }
    for (module, key) in [
        ("orders", "detail.lines.product"),
        ("payments", "values.order"),
        ("customers", "values.phone"),
        ("coupons", "values.code"),
        ("stock-alerts", "values.status"),
        ("reviews", "values.product"),
    ] {
        let index = IndexModel::builder()
            .keys(doc! { "orgId": 1, key: 1 })
            .build();
        records.coll(module).create_index(index).await?;
    }
    for (coll, key, only_one) in [
        (
            credit::ENTRIES,
            doc! { "orgId": 1, "customer": 1, "at": -1 },
            false,
        ),
        (credit::ENTRIES, doc! { "orgId": 1, "at": -1 }, false),
        (
            accounts::CODES,
            doc! { "orgId": 1, "email": 1, "createdAt": -1 },
            false,
        ),
        (
            accounts::SESSIONS,
            doc! { "orgId": 1, "customer": 1 },
            false,
        ),
        (giftcards::COLL, doc! { "orgId": 1, "number": 1 }, true),
        (giftcards::COLL, doc! { "orgId": 1, "purchase": 1 }, false),
        (giftcards::COLL, doc! { "status": 1, "sendOn": 1 }, false),
        (referrals::COLL, doc! { "orgId": 1, "friend": 1 }, true),
        (referrals::COLL, doc! { "orgId": 1, "referrer": 1 }, false),
        (carts::COLL, doc! { "orgId": 1, "email": 1 }, true),
        (carts::COLL, doc! { "orgId": 1, "touchedAt": -1 }, false),
        (
            subscriptions::COLL,
            doc! { "orgId": 1, "status": 1, "nextAt": 1 },
            false,
        ),
        (
            subscriptions::COLL,
            doc! { "orgId": 1, "customer": 1 },
            false,
        ),
        (postcodes::COLL, doc! { "orgId": 1, "plain": 1 }, true),
        (
            activity::VIEWS,
            doc! { "orgId": 1, "product": 1, "day": 1 },
            true,
        ),
        (
            activity::CHANGES,
            doc! { "orgId": 1, "product": 1, "at": -1 },
            false,
        ),
        (warehouses::COLL, doc! { "orgId": 1, "key": 1 }, true),
        (vendors::COLL, doc! { "orgId": 1, "key": 1 }, true),
        (vendors::COLL, doc! { "orgId": 1, "status": 1 }, false),
        (vendors::OWNS, doc! { "orgId": 1, "product": 1 }, true),
        (vendors::OWNS, doc! { "orgId": 1, "vendor": 1 }, false),
        (
            vendors::listings::COLL,
            doc! { "orgId": 1, "status": 1, "createdAt": 1 },
            false,
        ),
        (
            vendors::listings::COLL,
            doc! { "orgId": 1, "vendor": 1 },
            false,
        ),
        (
            vendors::places::COLL,
            doc! { "orgId": 1, "vendor": 1 },
            false,
        ),
        (
            vendors::places::COLL,
            doc! { "orgId": 1, "status": 1 },
            false,
        ),
        (
            vendors::removal::COLL,
            doc! { "orgId": 1, "status": 1, "dueAt": 1 },
            false,
        ),
        (
            vendors::orders::FULFIL,
            doc! { "orgId": 1, "vendor": 1, "status": 1 },
            false,
        ),
        (
            vendors::payouts::COLL,
            doc! { "orgId": 1, "status": 1, "createdAt": -1 },
            false,
        ),
        (
            vendors::payouts::COLL,
            doc! { "orgId": 1, "vendor": 1, "createdAt": -1 },
            false,
        ),
        (
            vendors::payouts::SETTLED,
            doc! { "orgId": 1, "vendor": 1, "order": 1 },
            true,
        ),
        (
            vendors::payouts::SETTLED,
            doc! { "orgId": 1, "payout": 1 },
            false,
        ),
        (parcels::COLL, doc! { "orgId": 1, "orderId": 1 }, false),
        (parcels::COLL, doc! { "orgId": 1, "number": 1 }, true),
        (parcels::COLL, doc! { "orgId": 1, "status": 1 }, false),
        (remittances::COLL, doc! { "orgId": 1, "at": -1 }, false),
        (remittances::COLL, doc! { "orders.id": 1 }, false),
    ] {
        let index = IndexModel::builder()
            .keys(key)
            .options(IndexOptions::builder().unique(only_one).build())
            .build();
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await?;
    }
    // Only where there is a value: a purchase's key, a card's code, a reminder's link, a subscription not cancelled, the main
    // warehouse.
    for (coll, key) in [
        (giftcards::COLL, "key"),
        (giftcards::COLL, "hash"),
        (carts::COLL, "token"),
        (subscriptions::COLL, "live"),
        (warehouses::COLL, "mainOf"),
        (vendors::COLL, "users"),
    ] {
        let index = unique(key, doc! { key: { "$type": "string" } });
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await?;
    }
    // What is over goes by itself; asked codes stay an hour longer, to count them.
    for (coll, key, seconds) in [
        (accounts::CODES, "expiresAt", 3600),
        (phones::COLL, "expiresAt", 3600),
        (accounts::SESSIONS, "expiresAt", 0),
        (passwords::TRIES, "until", 0),
        (carts::COLL, "expiresAt", 0),
        (giftcards::WRONG, "until", 0),
        (activity::VIEWS, "at", 100 * 86_400),
        bags::ages(),
    ] {
        let index = IndexModel::builder()
            .keys(doc! { key: 1 })
            .options(
                IndexOptions::builder()
                    .expire_after(Duration::from_secs(seconds))
                    .build(),
            )
            .build();
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await?;
    }
    vendors::bank::LINE.ensure_indexes(&records.db).await?;
    portal_engine::checkout::indexes(records).await?;
    online::indexes(records).await
}

impl Extension for Ecomm {
    fn csp(&self) -> Option<&'static str> {
        Some(store::video::CSP)
    }

    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { indexes(records).await.map_err(|e| e.to_string()) })
    }

    fn customers(&self) -> bool {
        true
    }

    fn bindings(&self) -> Vec<String> {
        [parcels::ANSWERS]
            .iter()
            .chain(&parcels::NEWS)
            .chain(&parcels::line::EVENTS)
            .chain(&online::EVENTS)
            .chain(&phones::EVENTS)
            .chain(&vendors::payouts::EVENTS)
            .chain(&[portal_engine::asks::HEARD])
            .map(|k| (*k).to_owned())
            .collect()
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        let kind = ev.kind.as_str();
        if online::EVENTS.contains(&kind) {
            Box::pin(async {
                giftcards::online::on_event(records, ev).await?;
                online::on_event(records, ev).await
            })
        } else if parcels::line::EVENTS.contains(&kind) {
            Box::pin(parcels::line::on_event(records, ev))
        } else if phones::EVENTS.contains(&kind) {
            Box::pin(phones::on_event(records, ev))
        } else if vendors::payouts::EVENTS.contains(&kind) {
            Box::pin(vendors::payouts::on_event(records, ev))
        } else if kind == portal_engine::asks::HEARD {
            Box::pin(vendors::bank::LINE.heard(records, ev))
        } else {
            Box::pin(parcels::on_event(records, ev))
        }
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(guard::check(records, draft))
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router()
            .merge(vendors::routes::router())
            .merge(team::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        store::router()
    }

    fn public_uploads(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        store::uploads()
    }

    fn root_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        store::head::router()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            Schedule::every(
                "ecomm.back-in-stock",
                Duration::from_secs(900),
                alerts::sweep,
            ),
            Schedule::every(
                "ecomm.online-payments",
                Duration::from_secs(60),
                online::sweep,
            ),
            Schedule::every(
                "ecomm.unpaid-orders",
                Duration::from_secs(3600),
                orders::steps::sweep,
            ),
            Schedule::every(
                "ecomm.store-credit",
                Duration::from_secs(3600),
                credit::sweep,
            ),
            Schedule::every(
                "ecomm.gift-cards",
                Duration::from_secs(900),
                giftcards::sweep,
            ),
            Schedule::every("ecomm.carts", Duration::from_secs(900), carts::sweep),
            Schedule::every(
                "ecomm.removals",
                Duration::from_secs(900),
                vendors::removal::sweep,
            ),
            Schedule::every(
                "ecomm.subscriptions",
                Duration::from_secs(900),
                subscriptions::sweep,
            ),
        ]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        ai::prompts()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Ecomm)))
}
