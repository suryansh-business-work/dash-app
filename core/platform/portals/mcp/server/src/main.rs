//! The MCP portal (mcp.dashapp.cloud): where people connect AI apps to the portals and see what those did. The engine
//! of every portal checks the calls (`portal_engine::mcp_access`); this portal signs people in for AI apps (OAuth 2.1),
//! makes personal tokens, keeps the organizations' rules, and collects the tools and the calls of all portals.

mod calls;
mod connections;
mod coverage;
mod gateway;
mod guard;
mod mcp;
mod oauth;
mod prices;
mod prompts;
mod rules;
mod sharing;
mod store;
#[cfg(test)]
mod tests;
mod tools;

use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::mcp::McpTool;
use portal_engine::mcp_access::Signer;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::setup::SNAPSHOT_REQUEST;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Portals that start together are answered together.
const GATHER: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 2000 });

#[derive(Default)]
pub struct Mcp {
    signer: OnceLock<Signer>,
    /// How the gateway reaches a portal; the network when there is none ([`gateway::web`]).
    hop: Option<gateway::Hop>,
    /// An answer to portals that asked for everything is on its way.
    announcing: Arc<AtomicBool>,
}

impl Mcp {
    /// With another way to reach the portals, for tests that run them in one process.
    #[cfg(test)]
    pub fn with_hop(hop: gateway::Hop) -> Self {
        Self {
            hop: Some(hop),
            ..Self::default()
        }
    }

    /// The key access tokens are signed with; it is there once the portal has started.
    pub fn signer(&self) -> Result<&Signer, String> {
        self.signer
            .get()
            .ok_or_else(|| "the signing key is not loaded".to_owned())
    }

    /// Tells every portal everything soon, once for all that ask in the meantime.
    fn announce_soon(&self, records: &Records) -> Result<(), String> {
        if self.announcing.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let (flag, records) = (self.announcing.clone(), records.clone());
        let key = self.signer()?.public_key();
        tokio::spawn(async move {
            tokio::time::sleep(GATHER).await;
            flag.store(false, Ordering::SeqCst);
            if let Err(e) = store::announce(&records, &key).await {
                tracing::error!(error = %e, "telling the portals about connections failed");
            }
        });
        Ok(())
    }
}

impl Extension for Mcp {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            store::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            let secret = std::env::var("MCP_TOKEN").unwrap_or_default();
            let signer = store::signer(&records.db, secret.trim()).await?;
            let key = signer.public_key();
            let _ = self.signer.set(signer);
            store::announce(records, &key).await?;
            store::queue(
                records,
                portal_engine::mcp_access::TOOLS_REQUEST,
                "",
                "",
                serde_json::Value::Null,
            )
            .await
        })
    }

    fn bindings(&self) -> Vec<String> {
        vec![
            SNAPSHOT_REQUEST.to_owned(),
            "*.mcp-calls.created".to_owned(),
            "*.mcp-tools.snapshot".to_owned(),
        ]
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            if draft.module == prompts::MODULE {
                prompts::before_write(records, draft).await?;
            }
            Ok(())
        })
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            match ev.kind.as_str() {
                SNAPSHOT_REQUEST => self.announce_soon(records),
                "superadmin.member.removed" => {
                    let email = ev.data["email"].as_str().unwrap_or_default();
                    let org = ev.data["org"].as_str().unwrap_or_default();
                    connections::end_all(records, org, Some(email), "No longer a member.").await?;
                    sharing::end_all(records, org, Some(email), "No longer a member.").await
                }
                "superadmin.org.deleted" => {
                    let org = ev.data["slug"].as_str().unwrap_or_default();
                    connections::end_all(records, org, None, "The organization is gone.").await?;
                    sharing::end_all(records, org, None, "The organization is gone.").await
                }
                k if k == format!("{}.mcp-calls.created", ev.source) => {
                    calls::keep(records, ev).await
                }
                k if k == format!("{}.mcp-tools.snapshot", ev.source) => {
                    tools::keep(records, ev).await
                }
                _ => Ok(()),
            }
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        axum::Router::new()
            .merge(oauth::signed_in_routes())
            .merge(connections::routes())
            .merge(sharing::routes())
            .merge(rules::routes())
            .merge(tools::routes())
            .merge(calls::routes())
            .merge(prompts::routes())
            .merge(coverage::routes())
            .merge(guard::routes())
            .merge(prices::routes())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        oauth::app_routes(self.clone()).merge(sharing::public_routes(self))
    }

    fn root_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        oauth::discovery()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools(self)
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let me = self;
        vec![
            Schedule::every(
                "mcp.tidy",
                Duration::from_secs(3600),
                |records| async move {
                    connections::tidy(&records).await?;
                    sharing::tidy(&records).await
                },
            ),
            // A portal that missed an event hears it again.
            Schedule::every(
                "mcp.announce",
                Duration::from_secs(6 * 3600),
                move |records| {
                    let me = me.clone();
                    async move { store::announce(&records, &me.signer()?.public_key()).await }
                },
            ),
        ]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Mcp::default())))
}
