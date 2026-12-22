//! The Intel portal: ask questions across the organization's portals and get an answer that names its records. Intel
//! never reads another portal's database. It keeps its own search index (`index`), filled from record events; what a
//! person may find in it is decided in one place (`reach`); the organization's AI words an answer from the passages
//! found (`answer`).

mod answer;
mod audit;
mod chats;
mod files;
mod index;
mod known;
mod mcp;
mod notes;
mod outside;
mod reach;
mod rules;
mod search;
mod settings;
mod sources;
mod suggestions;
#[cfg(test)]
mod tests;

use portal_engine::ai::PromptDef;
use portal_engine::definitions;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Extension};
use portal_engine::http::AppState;
use portal_engine::jobs::JobKind;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

struct Intel;

/// A new build may change the rules, and a portal what it is made of: what that touches is hidden until it is written
/// again, in the background.
fn renew(records: &Records) {
    let records = records.clone();
    tokio::spawn(async move {
        if let Err(e) = index::renew_outdated(&records).await {
            tracing::warn!(error = %e, "writing records again for new definitions failed; the hourly tidy goes on");
        }
    });
}

impl Extension for Intel {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let db = &records.db;
            let fail = |e: mongodb::error::Error| e.to_string();
            index::ensure_indexes(db).await.map_err(fail)?;
            chats::ensure_indexes(db).await.map_err(fail)?;
            notes::ensure_indexes(db).await.map_err(fail)?;
            settings::ensure_indexes(db).await.map_err(fail)?;
            audit::ensure_indexes(db).await.map_err(fail)?;
            suggestions::ensure_indexes(db).await.map_err(fail)?;
            outside::ensure_indexes(db).await.map_err(fail)?;
            renew(records);
            Ok(())
        })
    }

    fn definitions(&self) -> bool {
        true
    }

    fn bindings(&self) -> Vec<String> {
        ["created", "updated", "deleted", "restored", "snapshot"]
            .iter()
            .map(|verb| format!("*.*.{verb}"))
            .collect()
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == "superadmin.org.deleted" {
                let slug = ev.data["slug"].as_str().unwrap_or(&ev.org_id);
                outside::forget_org(&records.db, slug)
                    .await
                    .map_err(|e| e.to_string())?;
                return index::forget_org(&records.db, slug)
                    .await
                    .map_err(|e| e.to_string());
            }
            if ev.kind.ends_with(definitions::SUFFIX) {
                renew(records);
                return Ok(());
            }
            if ev.kind == outside::HEARD {
                return outside::LINE.heard(records, ev).await;
            }
            index::on_event(records, ev).await
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        chats::router()
            .merge(search::router())
            .merge(sources::router())
            .merge(notes::router())
            .merge(settings::router())
            .merge(audit::router())
            .merge(suggestions::router())
            .merge(outside::router())
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }

    fn jobs(self: Arc<Self>) -> Vec<JobKind> {
        vec![index::rebuild()]
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let mut all = vec![Schedule::every(
            "intel.tidy",
            Duration::from_secs(3600),
            index::tidy,
        )];
        all.extend(outside::schedules());
        all
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        answer::prompts()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Intel)))
}
