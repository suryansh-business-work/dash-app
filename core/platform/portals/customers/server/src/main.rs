//! The Customers portal (customers.dashapp.cloud): every customer of an organization once, by phone. The definition
//! (`../portal.json`) holds the records; customers, rewards and segments are edited through the engine's API, everything
//! else changes only through this crate's rules (see each module).
//!
//! What customers do comes from the other portals as events ([`hear`]). The apps of an organization sign its customers in
//! here ([`public`]), and the other portals hear who is signed in.

mod contact;
mod deals;
mod desk;
mod devices;
mod feedback;
mod hear;
mod inbox;
mod language;
mod leaving;
#[cfg(test)]
mod leaving_tests;
mod notify;
mod people;
mod phones;
mod points;
mod privacy;
mod public;
mod referrals;
mod reviews;
mod screens;
mod segments;
mod settings;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_inbox;
mod tools;
mod visitor;
mod wishes;

use crate::kit::{Get, invalid};
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::ai::PromptDef;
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

pub struct Customers;

/// A count as the records keep it.
#[allow(clippy::cast_precision_loss)]
pub fn whole(n: usize) -> f64 {
    n as f64
}

async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let coll = |name: &str| records.db.collection::<Document>(name);
    for (name, key) in [
        ("customers", "values.phoneKey"),
        ("customers", "values.email"),
        ("customers", "values.emailKey"),
        ("customers", "values.referralCode"),
        ("referrals", "values.friend"),
        ("referrals", "values.customer"),
        ("customers", "values.lastSeen"),
        ("points", "values.expiresOn"),
        ("vouchers", "values.code"),
        ("sign-ins", "values.keyHash"),
        ("account-deletions", "values.customer"),
    ] {
        let index = IndexModel::builder()
            .keys(doc! { "orgId": 1, key: 1 })
            .build();
        coll(name).create_index(index).await?;
    }
    let over = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let codes = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(over)
        .build();
    coll(public::CODES).create_index(codes.clone()).await?;
    coll(leaving::CODES).create_index(codes).await?;
    phones::indexes(records).await?;
    inbox::indexes(records).await
}

/// Rules on the generic screens and MCP.
async fn guard(records: &Records, d: &mut Draft) -> ApiResult<()> {
    match (d.module.as_str(), d.kind) {
        ("customers", WriteKind::Create | WriteKind::Update) => {
            people::guard(records, &d.org, d.current.as_ref(), &mut d.values).await
        }
        ("customers", WriteKind::Restore) => {
            let key = d.current.as_ref().map_or("", |c| c.s("phoneKey"));
            match people::by_key(records, &d.org, key).await? {
                Some(other) if !key.is_empty() => Err(kit::conflict(format!(
                    "Its phone number belongs to {} now.",
                    other.s("name")
                ))),
                _ => Ok(()),
            }
        }
        ("segments", WriteKind::Create | WriteKind::Update) => {
            for key in ["people", "countedAt"] {
                let was = d.current.as_ref().and_then(|c| c.values.get(key)).cloned();
                d.values.insert(key.to_owned(), was.unwrap_or(json!(null)));
            }
            for key in [
                "minVisits",
                "minSpent",
                "minPoints",
                "seenWithin",
                "notSeenFor",
                "birthdayWithin",
            ] {
                if d.values.f(key) < 0.0 {
                    return Err(invalid(key, "Use 0 or more."));
                }
            }
            Ok(())
        }
        ("rewards", WriteKind::Create | WriteKind::Update) => {
            for (key, most) in [("points", 1_000_000.0), ("days", 3650.0)] {
                if !(1.0..=most).contains(&d.values.f(key)) {
                    return Err(invalid(key, format!("Use 1 to {most}.")));
                }
            }
            Ok(())
        }
        _ => reviews::guard(records, d).await,
    }
}

impl Extension for Customers {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            indexes(records).await.map_err(|e| e.to_string())?;
            reviews::indexes(records).await
        })
    }

    fn bindings(&self) -> Vec<String> {
        let mut all = hear::bindings();
        all.extend(inbox::HEARD.map(str::to_owned));
        all.extend(leaving::HEARD.map(str::to_owned));
        all.push(portal_engine::asks::HEARD.to_owned());
        all
    }

    fn customers(&self) -> bool {
        true
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(guard(records, draft))
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            inbox::heard(records, ev).await?;
            leaving::heard(records, ev).await.map_err(|e| e.message)?;
            if reviews::google::on_event(records, ev).await? {
                return Ok(());
            }
            hear::heard(records, ev).await
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        desk::router().merge(reviews::desk::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        public::router()
            .merge(inbox::router())
            .merge(reviews::links::router())
            .merge(visitor::router())
            .merge(language::router())
            .merge(phones::router())
    }

    fn public_uploads(self: Arc<Self>) -> axum::Router<AppState> {
        contact::uploads()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        let mut all = tools::tools();
        all.extend(reviews::desk::tools());
        all
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        reviews::ai::prompts()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "customers.round",
            Duration::from_secs(3600),
            round,
        )]
    }
}

/// Every hour: points and vouchers that end, a word before they do, birthdays, and how many customers each segment has.
async fn round(records: Records) -> Result<(), String> {
    let who = Actor::person("system@customers");
    for org in orgs(&records).await? {
        let done = async {
            points::expire(&records, &org, &who).await?;
            let rules = settings::load(&records, &org).await?;
            points::remind(&records, &org, &rules, &who).await?;
            hear::birthdays(&records, &org, &who).await?;
            segments::count(&records, &org, &who).await?;
            reviews::round(&records, &org, &who).await
        };
        if let Err(e) = done.await {
            tracing::warn!(org, error = %e.message, "customers round");
        }
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Customers)))
}
