//! The Employee portal (employee.dashapp.cloud): self-service for every employee. The definition (`../portal.json`)
//! holds the records, which HR's events keep filled; this crate adds what acts on the signed-in person's own records
//! across modules: the home page, leave with the days counted and a manager's answer, the calendar, contact details,
//! target reports, bank-account changes, expense claims, goals, reviews, trainings, documents, attendance, checklists,
//! announcements, requests, help tickets, policies to accept, papers to sign, tracked hours, a manager's team and hand-overs, notices and reminders, and the same as MCP tools.

#[cfg(test)]
mod about_tests;
mod attendance;
mod bank;
mod bell;
#[cfg(test)]
mod bell_tests;
mod checklists;
#[cfg(test)]
mod desk_tests;
mod events;
mod expenses;
mod growth;
mod home;
mod leave;
mod mcp;
mod meetings;
#[cfg(test)]
mod meetings_tests;
mod news;
mod notices;
mod papers;
mod pay;
#[cfg(test)]
mod pay_tests;
mod people;
#[cfg(test)]
mod people_tests;
mod policies;
mod reminders;
mod requests;
mod routes;
mod routes_desk;
mod routes_people;
mod rules;
mod screens;
mod screens_asks;
#[cfg(test)]
mod screens_asks_tests;
#[cfg(test)]
mod screens_tests;
mod signing;
#[cfg(test)]
mod signing_tests;
mod store;
mod targets;
mod team;
#[cfg(test)]
mod tests;
mod tickets;
mod tracked;

use futures::{FutureExt, TryStreamExt};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, Via};
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::{self, Schedule};
use portal_engine::seal::{self, Sealer};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Employee {
    /// `BANK_TRANSIT_KEY`, shared with the HR portal only: seals a new account number for HR's vault.
    pub transit: Sealer,
}

/// Masks full account numbers left in bank changes by earlier versions; HR's vault already holds them.
async fn mask_old_numbers(records: &Records) -> Result<usize, mongodb::error::Error> {
    let changes = records.coll("bank-changes");
    let old: Vec<Document> = changes
        .find(doc! { "values.accountNumber": { "$regex": "^[0-9]+$" } })
        .await?
        .try_collect()
        .await?;
    for d in &old {
        let number = d
            .get_document("values")
            .and_then(|v| v.get_str("accountNumber"))
            .unwrap_or_default();
        changes
            .update_one(
                doc! { "_id": d.get_str("_id").unwrap_or_default() },
                doc! { "$set": { "values.accountNumber": seal::mask(number) } },
            )
            .await?;
    }
    Ok(old.len())
}

/// What HR decides on a bank change that its owner took back: turning it down changes nothing here.
fn keep_withdrawn(draft: &mut Draft) {
    if draft.via == Via::Reaction
        && draft.was("status") == "withdrawn"
        && draft.text("status") == "rejected"
    {
        draft.values.insert("status".into(), "withdrawn".into());
    }
}

/// One organization's problem does not stop the rest.
async fn remind_all(records: &Records) -> Result<(), String> {
    for org in schedule::orgs(records).await? {
        if let Err(e) = targets::remind(records, &org).await {
            tracing::warn!(org, error = %e.message, "targets not reminded");
        }
        if let Err(e) = reminders::remind(records, &org).await {
            tracing::warn!(org, error = %e.message, "people not reminded");
        }
    }
    Ok(())
}

impl Extension for Employee {
    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        async move {
            match draft.module.as_str() {
                "expense-claims" => expenses::before_write(records, draft).await,
                "bank-changes" => {
                    keep_withdrawn(draft);
                    Ok(())
                }
                "profiles" => {
                    pay::mask_numbers(draft);
                    Ok(())
                }
                "goals" | "reviews" => {
                    growth::before_write(draft);
                    Ok(())
                }
                "requests" => requests::before_write(draft),
                _ => Ok(()),
            }
        }
        .boxed()
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        events::on_event(records, ev).boxed()
    }

    fn bindings(&self) -> Vec<String> {
        events::bindings()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "target-reminders",
            Duration::from_secs(3600),
            |records| async move { remind_all(&records).await },
        )]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }

    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        async move {
            notices::ensure_indexes(records)
                .await
                .map_err(|e| e.to_string())?;
            for made in [
                news::ensure_indexes(records).await,
                meetings::ensure_indexes(records).await,
                people::ensure_indexes(records).await,
                policies::ensure_indexes(records).await,
                signing::ensure_indexes(records).await,
                tickets::ensure_indexes(records).await,
                tracked::ensure_indexes(records).await,
            ] {
                made.map_err(|e| e.to_string())?;
            }
            let masked = mask_old_numbers(records).await.map_err(|e| e.to_string())?;
            if masked > 0 {
                tracing::info!(masked, "masked stored bank account numbers");
            }
            Ok(())
        }
        .boxed()
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self)
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return portal_engine::run_with(DEFINITION, None);
    }
    let transit = match Sealer::from_env(seal::BANK_TRANSIT_VAR) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    portal_engine::run_with(DEFINITION, Some(Arc::new(Employee { transit })))
}
