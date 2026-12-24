//! The Salon portal (salon.dashapp.cloud): salons and spas with one or many branches. The definition (`../portal.json`)
//! holds the records; setup (branches, levels, team, services, prices, packages, memberships, commission rules) is edited
//! through the engine's API. Appointments, their services, bills, packages sold, members and commission sheets change only
//! through this crate's rules (see each module).
//!
//! Other portals do the rest: Bookings takes online bookings ([`online`]), Communications sends the messages
//! (`salon.notices.*`), Finance makes invoices of visits and pays approved commission.

mod app;
mod commission;
mod desk;
mod diary;
mod mine;
mod notify;
mod online;
mod pick;
mod plans;
mod settings;
mod shop;
#[cfg(test)]
mod tests;
mod till;
mod tools;

use crate::kit::{Get, invalid, ms};
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, WriteKind};
use portal_engine::http::AppState;
use portal_engine::kit;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::{Schedule, orgs};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Salon;

async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    for (coll, key) in [
        ("appointments", "values.startsAt"),
        ("appointments", "values.client"),
        ("appointments", "values.bookingId"),
        ("visits", "values.appointment"),
        ("visits", "values.busyUntil"),
        ("visits", "values.doneOn"),
        ("client-packages", "values.client"),
        ("client-memberships", "values.client"),
        ("payments", "values.client"),
        ("clients", "values.phone"),
    ] {
        let index = IndexModel::builder()
            .keys(doc! { "orgId": 1, key: 1 })
            .build();
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await?;
    }
    Ok(())
}

/// Rules on the generic screens and MCP: numbers that make sense, and a day that ends after it starts.
fn guard(d: &Draft) -> ApiResult<()> {
    if !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let v = &d.values;
    let within = |key: &str, least: f64, most: f64| {
        if v.get(key).is_none_or(serde_json::Value::is_null) || (least..=most).contains(&v.f(key)) {
            Ok(())
        } else {
            Err(invalid(key, format!("Use {least} to {most}.")))
        }
    };
    let ends_later = |from: &str, until: &str| {
        if v.s(from).is_empty() || v.s(until).is_empty() || v.s(from) < v.s(until) {
            Ok(())
        } else {
            Err(invalid(until, "This must be after the start."))
        }
    };
    match d.module.as_str() {
        "branches" => ends_later("opens", "closes"),
        "staff" => ends_later("starts", "ends"),
        "time-off" => {
            if ms(v.s("from")) >= ms(v.s("until")) {
                return Err(invalid("until", "This must be after the start."));
            }
            Ok(())
        }
        "levels" => {
            within("pricePercent", -90.0, 500.0)?;
            within("commissionPercent", 0.0, 100.0)
        }
        "services" => {
            within("minutes", 5.0, 720.0)?;
            within("after", 0.0, 240.0)?;
            within("price", 0.0, 10_000_000.0)
        }
        "rates" => {
            within("minutes", 5.0, 720.0)?;
            within("price", 0.0, 10_000_000.0)
        }
        "packages" => {
            within("sessions", 1.0, 500.0)?;
            within("days", 1.0, 3650.0)
        }
        "memberships" => {
            within("discountPercent", 0.0, 100.0)?;
            within("days", 1.0, 3650.0)
        }
        "commission-rules" => within(
            "value",
            0.0,
            if v.s("kind") == "amount" {
                1_000_000.0
            } else {
                100.0
            },
        ),
        _ => Ok(()),
    }
}

impl Extension for Salon {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { indexes(records).await.map_err(|e| e.to_string()) })
    }

    fn bindings(&self) -> Vec<String> {
        online::HEARD.iter().map(|k| (*k).to_owned()).collect()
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
        Box::pin(online::heard(records, ev))
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        desk::router().merge(app::router())
    }

    /// People sign in to the salon's app with their phone; the Customers portal says who they are.
    fn customers(&self) -> bool {
        true
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        mine::router()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "salon.round",
            Duration::from_secs(600),
            round,
        )]
    }
}

/// Every ten minutes: reminders, and packages and memberships that are over.
async fn round(records: Records) -> Result<(), String> {
    for org in orgs(&records).await? {
        let done = async {
            diary::remind(&records, &org).await?;
            plans::expire(&records, &org).await
        };
        if let Err(e) = done.await {
            tracing::warn!(org, error = %e.message, "salon round");
        }
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Salon)))
}
