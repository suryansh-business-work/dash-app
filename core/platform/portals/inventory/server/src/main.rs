//! The Inventory portal (inventory.dashapp.cloud): stock of every portal in one place. The definition (`../portal.json`) holds
//! the records; items, stores and suppliers are edited through the engine's API. Stock, purchase orders and counts change only
//! through this crate's rules (see each module).

mod buying;
mod contacts;
mod count;
mod desk;
mod invoices;
mod public;
mod settings;
mod stock;
#[cfg(test)]
mod tests;
mod tools;

use crate::kit::{Get, Values, invalid, vals, within};
use crate::stock::Change;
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

pub struct Inventory;

/// What the rules look records up by.
const INDEXES: &[(&str, &str)] = &[
    ("stock-levels", "values.item"),
    ("stock-levels", "values.store"),
    ("moves", "values.item"),
    ("moves", "values.record"),
    ("purchase-lines", "values.order"),
    ("purchase-orders", "values.status"),
    ("purchase-orders", "values.supplier"),
    ("supplier-contacts", "values.email"),
    ("supplier-contacts", "values.supplier"),
    ("supplier-invoices", "values.order"),
    ("supplier-invoices", "values.supplier"),
    ("count-lines", "values.count"),
    ("items", "values.low"),
];

/// What the kitchen of Dine used, as Dine says it.
const USED: &str = "dine.usage.created";
/// What Finance paid.
const PAID: &str = "finance.expenses.updated";

/// Rules on the generic screens and MCP: numbers that make sense, and what the portal keeps by itself.
fn guard(d: &mut Draft) -> ApiResult<()> {
    if !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    if d.module == "suppliers" {
        return within(&d.values, &[("days", 0.0, 365.0)]);
    }
    if d.module != "items" {
        return Ok(());
    }
    let limits = [
        ("cost", 0.0, 1e7),
        ("price", 0.0, 1e7),
        ("reorderAt", 0.0, 1e9),
        ("reorderTo", 0.0, 1e9),
    ];
    within(&d.values, &limits)?;
    if d.values.f("reorderTo") > 0.0 && d.values.f("reorderTo") <= d.values.f("reorderAt") {
        let why = "Order up to more than the point where you order.";
        return Err(invalid("reorderTo", why));
    }
    let on_hand = d.current.as_ref().map_or(0.0, |c| c.f("onHand"));
    let worth = kit::rupees(on_hand.max(0.0) * d.values.f("cost"));
    let low = stock::low(&d.values, on_hand);
    let own = json!({ "onHand": on_hand, "worth": worth, "low": low });
    d.values.extend(vals(own));
    Ok(())
}

/// The kitchen used an ingredient that is an item here: it leaves the main store.
async fn used(records: &Records, org: &str, id: &str, v: &Values) -> ApiResult<()> {
    let item = v.s("item");
    let known = !item.is_empty()
        && records
            .get(org, "items", item)
            .await?
            .is_some_and(|i| i.deleted_at.is_none());
    if !known || v.f("quantity") <= 0.0 {
        return Ok(());
    }
    let store = stock::main_store(records, org).await?;
    let c = Change {
        item,
        store: &store.id,
        kind: "used",
        quantity: -v.f("quantity"),
        portal: "dine",
        record: id,
        note: v.s("ticket"),
        ..Change::default()
    };
    let who = Actor::person("dine@inventory");
    // It is eaten already, whatever the portal knows of the stock.
    stock::change(records, org, &c, false, &who)
        .await
        .map(|_| ())
}

impl Extension for Inventory {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            kit::indexes(records, INDEXES).await?;
            contacts::indexes(records).await.map_err(|e| e.to_string())
        })
    }

    fn bindings(&self) -> Vec<String> {
        vec![USED.to_owned(), PAID.to_owned()]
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
            let v = vals(ev.data["values"].clone());
            let text = |key: &str| ev.data[key].as_str().unwrap_or_default();
            let done = match (ev.source.as_str(), ev.kind.as_str()) {
                ("dine", USED) => used(records, &ev.org_id, text("id"), &v).await,
                ("finance", PAID) => invoices::paid(records, &ev.org_id, text("source"), &v).await,
                _ => Ok(()),
            };
            done.map_err(|e| e.message)
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        desk::router().merge(public::router())
    }

    fn uploads(self: Arc<Self>) -> axum::Router<AppState> {
        public::uploads()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let day = Duration::from_secs(24 * 3600);
        vec![Schedule::every("inventory.morning", day, morning)]
    }
}

async fn morning(records: Records) -> Result<(), String> {
    for org in orgs(&records).await? {
        if let Err(e) = buying::morning(&records, &org).await {
            tracing::warn!(org, error = %e.message, "inventory morning");
        }
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Inventory)))
}
