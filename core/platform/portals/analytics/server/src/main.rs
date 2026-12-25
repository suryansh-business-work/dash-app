//! The Analytics portal (analytics.dashapp.cloud). Goals, reports, revenue, provider costs, test runs, alerts and mail
//! subscribers are records of its definition, `../portal.json`. This extension adds what records cannot do: an
//! ingestion API for an organization's own apps and websites, the product views computed from those events, the
//! business dashboards, dashboards people build themselves from what every portal tells, insights, and the hourly
//! alert checks and scheduled mails.

mod access;
mod activity;
mod alerts;
mod audit;
mod boards;
mod bulk;
mod business;
mod components;
mod dashboards;
mod departments;
mod dept_buyers;
mod dept_files;
mod dept_money;
mod dept_people;
mod dept_quality;
mod dept_reach;
mod dept_social;
mod dept_tech;
mod dept_tests;
mod erase;
mod explain;
mod explorer;
mod facts;
mod formula;
mod google;
mod habits;
mod health;
mod heatmap;
mod history;
mod ingest;
mod insights;
mod installs;
mod intake;
mod jobs;
mod kept;
mod known;
mod letter;
mod link_clicks;
mod live;
mod mails;
mod mcp;
mod mcp_boards;
mod mcp_control;
mod mcp_data;
mod mcp_own;
mod mcp_plan;
mod mcp_targets;
mod metrics;
mod notes;
mod outside;
mod own_use;
mod paths;
mod period;
mod plan;
mod planner;
mod predictions;
mod product;
mod readers;
mod readings;
mod recordings;
mod replays;
mod reports;
mod routes;
mod rules;
mod settings;
mod storage;
mod store;
mod store_days;
mod target_reminders;
mod targets;
mod team_targets;
mod technical;
mod templates;
#[cfg(test)]
mod tests;
mod traffic;
mod visit;
mod watching;
mod worktime;
mod zones;

use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, WriteKind};
use portal_engine::http::AppState;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::{self, Schedule};
use std::process::ExitCode;
use std::sync::Arc;

pub struct Analytics {
    /// The portal's public origin, for the link in a mail.
    origin: String,
}

impl Analytics {
    pub fn new(origin: String) -> Self {
        Self { origin }
    }
}

/// Deletes what each organization no longer keeps, and says how much that was. One that fails does not stop the others.
async fn sweep(records: &Records) -> Result<String, String> {
    let (mut gone, mut failed) = ((0, 0), 0);
    for org in schedule::orgs(records).await? {
        match settings::sweep(&records.db, &org, store::now()).await {
            Ok((0, 0)) => {}
            Ok((events, sessions)) => {
                tracing::info!(org, events, sessions, "old tracking data deleted");
                gone = (gone.0 + events, gone.1 + sessions);
            }
            Err(e) => {
                failed += 1;
                tracing::error!(error = %e, org, "deleting old tracking data failed");
            }
        }
        if let Err(e) = health::sweep(&records.db, &org, store::now()).await {
            tracing::error!(error = %e, org, "deleting old tracking counts failed");
        }
    }
    if let Err(e) = recordings::sweep(&records.db, store::now()).await {
        tracing::error!(error = %e, "deleting old screen recordings failed");
    }
    let told = format!("{} events and {} visits deleted.", gone.0, gone.1);
    if failed == 0 {
        Ok(told)
    } else {
        Err(format!("{told} It failed for {failed} organizations."))
    }
}

/// One pass of the scheduler: every due alert, then every due mail and target reminder.
pub async fn tick(records: &Records, origin: &str) -> (usize, usize) {
    let now = store::now();
    let origin = origin.trim_end_matches('/').to_owned();
    let link = |org: &str| format!("{origin}/o/{org}");
    let checked = alerts::check_due(records, now, link).await;
    let sent = mails::run_due(records, now, link).await;
    let reminded = target_reminders::run_due(records, now, link).await;
    (checked, sent + reminded)
}

impl Extension for Analytics {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            store::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            outside::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            own_use::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            recordings::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == "superadmin.org.deleted"
                && let Some(slug) = ev.data.get("slug").and_then(serde_json::Value::as_str)
            {
                store::close_org(&records.db, slug)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            worktime::hear(&records.db, ev)
                .await
                .map_err(|e| e.to_string())?;
            facts::hear(records, ev).await?;
            dept_files::hear(&records.db, ev).await?;
            readings::hear(&records.db, ev)
                .await
                .map_err(|e| e.to_string())?;
            link_clicks::hear(&records.db, ev)
                .await
                .map_err(|e| e.to_string())?;
            outside::LINE.heard(records, ev).await?;
            own_use::hear(records, ev).await?;
            activity::count(records, ev).await
        })
    }

    /// What the other portals are made of: which of their records can be counted, and by what.
    fn definitions(&self) -> bool {
        true
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        explain::prompts()
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            let saved = matches!(draft.kind, WriteKind::Create | WriteKind::Update);
            if draft.module == "alerts" && saved {
                dashboards::check_alert(records, draft).await?;
                alerts::check_channel(draft)?;
            }
            if draft.module == "sources" && saved {
                google::check_source(draft)?;
            }
            if saved {
                readers::check_write(records, draft).await?;
            }
            Ok(())
        })
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let origin = self.origin.trim_end_matches('/').to_owned();
        let notices = origin.clone();
        vec![
            Schedule::every(jobs::NOTICES.key, jobs::NOTICES.every, move |records| {
                let origin = notices.clone();
                async move {
                    let work = async {
                        let (checked, sent) = tick(&records, &origin).await;
                        Ok(format!("{checked} alerts checked, {sent} mails sent."))
                    };
                    jobs::booked(&records, &jobs::NOTICES, work).await
                }
            })
            .lease(jobs::NOTICES.lease),
            Schedule::every(jobs::SWEEP.key, jobs::SWEEP.every, |records| async move {
                jobs::booked(&records, &jobs::SWEEP, sweep(&records)).await
            })
            .lease(jobs::SWEEP.lease),
            Schedule::every(jobs::STORAGE.key, jobs::STORAGE.every, move |records| {
                let origin = origin.clone();
                async move {
                    let link = |org: &str| format!("{origin}/o/{org}");
                    let work = storage::measure_all(&records, link);
                    jobs::booked(&records, &jobs::STORAGE, work).await
                }
            })
            .lease(jobs::STORAGE.lease),
            Schedule::every(jobs::STORES.key, jobs::STORES.every, |records| async move {
                jobs::booked(&records, &jobs::STORES, store_days::pull_all(&records)).await
            })
            .lease(jobs::STORES.lease),
        ]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        routes::router()
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        routes::public_router()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return portal_engine::run_with(DEFINITION, None);
    }
    let origin = std::env::var("PUBLIC_ORIGIN").unwrap_or_default();
    portal_engine::run_with(DEFINITION, Some(Arc::new(Analytics::new(origin))))
}
