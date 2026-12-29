//! The Uploads portal (uploads.dashapp.cloud): every file of an organization in one place. The definition
//! (`../portal.json`) holds the upload rules and crop presets; this crate adds the library (folders, versions, trash,
//! history), uploads in parts, upload links for people outside, importing from a link, the list of the other portals'
//! files (from their events) and the storage figures.

mod content;
mod dashboard;
mod drive;
mod folders;
mod import;
mod index;
mod library;
mod model;
mod organizer;
mod posting;
mod routes;
mod rules;
mod share;
mod store;
#[cfg(test)]
mod tests;
mod tools;
mod upload;

use import::Importer;
use portal_engine::asks::HEARD;
use portal_engine::error::ApiError;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Extension};
use portal_engine::links::PublicPage;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::{self, Schedule};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// The engine's policy, and pictures, videos and sound of the other portals: their files are previewed from where they
/// are kept.
const CSP: &str = "default-src 'self'; img-src 'self' data: https://*.dashapp.cloud; \
media-src 'self' https://*.dashapp.cloud; style-src 'self' 'unsafe-inline'; \
font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";
const HOUR: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct Uploads {
    importer: Importer,
}

/// An organization's first rules, presets and list of files. A failure is tried again at the next start.
async fn welcome(records: &Records, org: &str) {
    let first = async {
        if rules::seed(records, org).await? {
            index::ask(records, org, None, model::SYSTEM).await?;
        }
        Ok::<(), ApiError>(())
    };
    if let Err(e) = first.await {
        tracing::warn!(error = %e.message, org, "setting up an organization's uploads failed");
    }
}

async fn clean(records: Records) -> Result<(), String> {
    upload::sweep(&records).await.map_err(|e| e.message)?;
    for org in schedule::orgs(&records).await? {
        for done in [
            library::end_public(&records, &org).await,
            library::sweep(&records, &org).await,
        ] {
            done.map_err(|e| e.message)?;
        }
    }
    Ok(())
}

impl Extension for Uploads {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            store::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            drive::init(&records.db).await.map_err(|e| e.to_string())?;
            posting::init(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            library::date_public(records).await.map_err(|e| e.message)?;
            for org in schedule::orgs(records).await? {
                welcome(records, &org).await;
            }
            Ok(())
        })
    }

    fn bindings(&self) -> Vec<String> {
        vec![index::BINDING.to_owned(), HEARD.to_owned()]
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == "superadmin.org.upserted" {
                welcome(records, &ev.org_id).await;
                return Ok(());
            }
            if ev.kind == HEARD {
                return drive::LINE.heard(records, ev).await;
            }
            index::on_event(records, ev).await
        })
    }

    fn csp(&self) -> Option<&'static str> {
        Some(CSP)
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self.importer)
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::all(self.importer)
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            Schedule::every("uploads-clean", HOUR, clean),
            Schedule::every("uploads-drive", drive::EVERY, drive::copy_all).lease(drive::LEASE),
        ]
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        vec![share::page()]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Uploads::default())))
}
