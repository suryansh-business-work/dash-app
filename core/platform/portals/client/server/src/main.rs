//! The Client portal (client.dashapp.cloud) and the API of the DashApp Client app. A client organization sees its
//! dashboard, projects with milestones and updates, invoices and payments, support tickets with a live chat, and its
//! CRM and Marketing results measured against sales benchmarks. Every page is an SDUI screen built here
//! (`screens.rs`), so the React portal and the Kotlin app render the same answer; open screens refresh through
//! server signals (`signals.rs`). People outside an organization apply to become its partner and, once approved, see their
//! own side (`partners.rs`).

mod ai;
mod analytics;
mod fmt;
mod lists;
mod mcp;
mod mirror;
mod partners;
mod razorpay;
mod routes;
mod screens;
mod signals;
mod store;
#[cfg(test)]
mod tests;
mod work;

use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Extension};
use portal_engine::records::Records;
use portal_engine::seal::Sealer;
use serde_json::json;
use signals::Hub;
use std::process::ExitCode;
use std::sync::Arc;

pub struct Client {
    pub hub: Arc<Hub>,
    /// `PAYMENTS_KEY` (shared with the Tech portal): opens the Razorpay secrets.
    pub payments: Option<Arc<Sealer>>,
    pub razorpay: razorpay::Api,
}

impl Client {
    pub fn new() -> Self {
        Self {
            hub: Hub::new(),
            payments: Sealer::from_env("PAYMENTS_KEY").ok().map(Arc::new),
            razorpay: razorpay::Api::new(
                std::env::var("RAZORPAY_API_URL")
                    .unwrap_or_else(|_| "https://api.razorpay.com".into()),
            ),
        }
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Extension for Client {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            signals::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            partners::ensure_indexes(records)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn bindings(&self) -> Vec<String> {
        mirror::BINDINGS
            .iter()
            .chain([razorpay::BINDING].iter())
            .chain(partners::hear::BINDINGS.iter())
            .map(|b| (*b).to_owned())
            .collect()
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if razorpay::remember(&records.db, ev).await? {
                return Ok(());
            }
            let ours = partners::hear::on_event(records, ev).await;
            if ours.map_err(|e| e.message)? {
                return Ok(());
            }
            if let Some(module) = mirror::apply(records, ev).await? {
                signals::publish(
                    &self.hub,
                    &records.db,
                    &ev.org_id,
                    "insights.changed",
                    json!({ "module": module }),
                )
                .await;
            }
            Ok(())
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self)
            .merge(partners::apply::router())
            .merge(partners::area::router())
            .merge(partners::gigs::router())
            .merge(partners::banners::router())
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<portal_engine::mcp::McpTool> {
        mcp::tools(&self)
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::public(self)
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Client::new())))
}
