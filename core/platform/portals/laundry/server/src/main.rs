//! The Laundry portal (laundry.dashapp.cloud): laundry, ironing and dry cleaning for many branches. The definition
//! (`../portal.json`) holds the records; setup (branches, fabrics, garments, services, rates, packages, machines,
//! consumables, people) is edited through the engine's API. Orders, pieces, batches, issues, trips, transfers,
//! packages in use and wages change only through this crate's rules (see each module).
//!
//! Other portals do the rest: Communications sends the messages (`laundry.notices.*`), Finance makes invoices of orders
//! and pays approved wages, CRM keeps customers as contacts, Ecomm keeps loyalty points, HR's people become workers.

mod ai;
mod buy;
mod flow;
mod kit;
mod notify;
mod orders;
mod plant;
mod price;
mod public;
mod quality;
mod screens;
mod settings;
mod subs;
mod team;
#[cfg(test)]
mod tests;
mod tools;
mod transfers;
mod trips;
mod wages;

use crate::kit::invalid;
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::ai::PromptDef;
use portal_engine::checkout;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, Via, WriteKind};
use portal_engine::http::AppState;
use portal_engine::mcp::McpTool;
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Laundry;

async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let add = async |coll: &str, keys: Document, expire: Option<u64>| {
        let options = expire.map(|s| {
            IndexOptions::builder()
                .expire_after(Duration::from_secs(s))
                .build()
        });
        let index = IndexModel::builder().keys(keys).options(options).build();
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await
            .map(|_| ())
    };
    for key in ["values.tag", "values.order", "values.stage", "values.batch"] {
        add("items", doc! { "orgId": 1, key: 1 }, None).await?;
    }
    for key in [
        "values.customer",
        "values.status",
        "values.trackCode",
        "values.phone",
    ] {
        add("orders", doc! { "orgId": 1, key: 1 }, None).await?;
    }
    add(flow::SCANS, doc! { "orgId": 1, "item": 1, "at": -1 }, None).await?;
    add(flow::SCANS, doc! { "orgId": 1, "when": 1 }, None).await?;
    add(trips::STOPS, doc! { "orgId": 1, "trip": 1, "seq": 1 }, None).await?;
    add(
        trips::STOPS,
        doc! { "orgId": 1, "status": 1, "when": 1 },
        None,
    )
    .await?;
    add(orders::PAYMENTS, doc! { "orgId": 1, "order": 1 }, None).await?;
    add(
        plant::STOCK,
        doc! { "orgId": 1, "consumable": 1, "at": -1 },
        None,
    )
    .await?;
    add(
        "_laundry_codes",
        doc! { "orgId": 1, "contact": 1, "at": -1 },
        None,
    )
    .await?;
    // Codes and ended sessions are kept a day longer than they work, then go.
    add("_laundry_codes", doc! { "expireAt": 1 }, Some(0)).await?;
    add(
        "_laundry_sessions",
        doc! { "orgId": 1, "customer": 1 },
        None,
    )
    .await?;
    add("_laundry_sessions", doc! { "expireAt": 1 }, Some(0)).await?;
    add(
        buy::COLL,
        doc! { "orgId": 1, "customer": 1, "at": -1 },
        None,
    )
    .await
}

/// Rules on the generic screens and MCP: a branch code and a service code are written in capitals; a maintenance job
/// saved as done puts its machine back to work.
async fn guard(records: &Records, d: &mut Draft) -> ApiResult<()> {
    if !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    match d.module.as_str() {
        "branches" => {
            let code = d.text("code").trim().to_uppercase();
            d.values.insert("code".into(), serde_json::json!(code));
        }
        "fabrics" => {
            let f = d
                .values
                .get("multiplier")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(1.0);
            if !(0.1..=10.0).contains(&f) {
                return Err(invalid("multiplier", "Use 0.1 to 10."));
            }
        }
        "maintenance" if d.text("status") == "done" && d.was("status") != "done" => {
            let who = Actor::person(&d.actor);
            plant::job_done(records, &d.org, &d.values, &who).await?;
        }
        "staff" if d.via != Via::Reaction => {
            let email = d.text("email").trim().to_lowercase();
            d.values.insert("email".into(), serde_json::json!(email));
        }
        _ => {}
    }
    Ok(())
}

impl Extension for Laundry {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let made = indexes(records).await.and(checkout::indexes(records).await);
            made.map_err(|e| e.to_string())
        })
    }

    fn bindings(&self) -> Vec<String> {
        checkout::HEARD.iter().map(|k| (*k).to_owned()).collect()
    }

    fn customers(&self) -> bool {
        true
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(buy::heard(records, ev))
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(guard(records, draft))
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        team::router()
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        public::router()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        ai::prompts()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "laundry.packages",
            Duration::from_secs(3600),
            packages_round,
        )]
    }
}

/// Every organization's packages: ends, renews and warns.
async fn packages_round(records: Records) -> Result<(), String> {
    let orgs: Vec<String> = records
        .db
        .collection::<Document>(portal_engine::tenancy::ORGS)
        .distinct("_id", doc! {})
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter_map(|b| b.as_str().map(str::to_owned))
        .collect();
    for org in orgs {
        if let Err(e) = buy::finish(&records, &org).await {
            tracing::warn!(org, error = %e.message, "laundry packages paid in the app");
        }
        if let Err(e) = subs::round(&records, &org).await {
            tracing::warn!(org, error = %e.message, "laundry packages round");
        }
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Laundry)))
}
