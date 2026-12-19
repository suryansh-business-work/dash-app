//! The Workflows portal (workflows.dashapp.cloud). The definition (`../portal.json`) holds workflows, AI decisions,
//! lessons and messages; this crate adds the drawing of a workflow with its versions, the live runner that moves runs
//! step by step through background jobs, schedules, starts on the events of any portal, questions to people, the
//! figures and the AI builder.

mod agent;
mod approvals;
mod board;
mod builder;
mod check;
mod cron;
mod drawing;
mod flows;
mod improve;
mod insights;
mod kinds;
mod known;
mod mcp;
mod net;
mod prompts;
mod routes;
mod runner;
mod runs;
mod schedules;
mod settings;
mod steps;
mod store;
mod templates;
#[cfg(test)]
mod tests;
mod trust;
mod values;

use axum::Router;
use mongodb::bson::{Document, doc};
use portal_engine::ai::PromptDef;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, Via};
use portal_engine::http::AppState;
use portal_engine::jobs::JobKind;
use portal_engine::mail::MailOutbox;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::{self, Schedule};
use std::collections::HashSet;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const DEFINITION: &str = include_str!("../../portal.json");

#[derive(Default)]
pub struct Workflows {
    net: net::Net,
    /// The events already noted down for the pickers since this replica started.
    noted: Mutex<HashSet<String>>,
}

impl Workflows {
    /// Notes down which events an organization really has, with the names of their fields (never the values).
    async fn note(&self, records: &Records, ev: &Envelope) -> ApiResult<()> {
        let mut parts = ev.kind.split('.');
        let (portal, module) = (
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
        );
        let values = ev.data["values"].as_object().cloned().unwrap_or_default();
        let fields: Vec<String> = records
            .definitions()
            .shareable(portal, module, &values)
            .into_iter()
            .map(|(k, _)| k)
            .take(60)
            .collect();
        let key = format!("{}|{}|{}", ev.org_id, ev.kind, fields.join(","));
        {
            let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
            if noted.len() > 20_000 {
                noted.clear();
            }
            if !noted.insert(key) {
                return Ok(());
            }
        }
        let mut set = doc! { "orgId": &ev.org_id, "kind": &ev.kind, "at": store::now() };
        if !fields.is_empty() {
            set.insert("fields", fields);
        }
        store::of(records)
            .raw(store::SEEN)
            .update_one(
                doc! { "_id": format!("{}|{}", ev.org_id, ev.kind) },
                doc! { "$set": set },
            )
            .upsert(true)
            .await?;
        Ok(())
    }

    async fn heard(&self, records: &Records, ev: &Envelope) -> ApiResult<()> {
        if ev.kind.ends_with(".record-action-results.created") {
            return runner::record_answer(records, ev).await;
        }
        if ev.kind.starts_with("integrations.deliveries.") {
            runner::message_answer(records, ev).await?;
        }
        if starts_runs(ev) {
            self.note(records, ev).await?;
            runs::on_event(records, ev).await?;
        }
        Ok(())
    }
}

/// Events a workflow can start on: of an organization's records, not the platform's own traffic.
fn starts_runs(ev: &Envelope) -> bool {
    let module = ev.kind.split('.').nth(1).unwrap_or_default();
    let own = ["superadmin", "workflows", "logs"].contains(&ev.source.as_str());
    let inner = [
        "ai-requests",
        "ai-answers",
        "lookup-requests",
        "lookup-answers",
        "record-actions",
        "record-action-results",
        "sync-requests",
        "option-lists",
        "app-settings",
    ];
    !ev.org_id.is_empty() && !own && !inner.contains(&module)
}

fn said(e: ApiError) -> String {
    e.message
}

impl Extension for Workflows {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            store::of(records)
                .ensure_indexes()
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Which fields of the other portals are private: their own portals say it.
    fn definitions(&self) -> bool {
        true
    }

    fn bindings(&self) -> Vec<String> {
        ["created", "updated", "deleted", "restored"]
            .iter()
            .map(|action| format!("*.*.{action}"))
            .collect()
    }

    /// Lessons change what the AI decides for everyone, so a member does not write them.
    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            if draft.module != "lessons" || draft.via != Via::Api {
                return Ok(());
            }
            let member = doc! { "org": &draft.org, "email": &draft.actor, "role": "member" };
            let found = records
                .db
                .collection::<Document>(portal_engine::tenancy::MEMBERS)
                .find_one(member)
                .await?;
            if found.is_some() {
                return Err(ApiError::forbidden("Only owners and admins write lessons."));
            }
            Ok(())
        })
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.heard(records, ev).await.map_err(said) })
    }

    fn routes(self: Arc<Self>) -> Router<AppState> {
        routes::router()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }

    fn jobs(self: Arc<Self>) -> Vec<JobKind> {
        let step = move |ctx| {
            let ext = self.clone();
            async move { runner::work(&ext.net, &ctx).await }
        };
        vec![JobKind::new(runner::JOB, step).step_timeout(Duration::from_secs(110))]
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            Schedule::every(
                "workflows.tick",
                Duration::from_secs(15),
                |records| async move {
                    runner::tick(&records).await.map_err(said)?;
                    schedules::tick(&records).await.map_err(said)?;
                    runs::lines(&records).await.map_err(said)
                },
            ),
            Schedule::every(
                "workflows.clean",
                Duration::from_secs(6 * 3600),
                |records| async move {
                    for org in schedule::orgs(&records).await? {
                        runs::clean_up(&records, &org).await.map_err(said)?;
                    }
                    Ok(())
                },
            ),
        ]
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        prompts::all()
    }

    fn mail_outbox(&self) -> Option<MailOutbox> {
        Some(
            MailOutbox::new("messages", "recipient", "subject", "body")
                .set("channel", "email")
                .set("status", "queued"),
        )
    }
}

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Workflows::default())))
}
