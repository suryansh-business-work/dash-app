//! The Mobile Apps portal (mobile.dashapp.cloud): the phone apps of a business under its own name, icon and colour. The
//! definition (`../portal.json`) holds the records. One codebase (`core/platform/mobile`) is every app; a build only
//! brings the name, the icon, the ids and which screens to open. Tech keeps the organization's other apps and what the
//! stores say about them; this portal makes DashApp's own apps for a business.

mod builds;
mod crashes;
mod desk;
mod links;
mod machine;
mod public;
mod releases;
#[cfg(test)]
mod tests;
mod tools;

use crate::kit::{Get, conflict, find, invalid, now_ms, patch, random_code, refused, stamp, vals};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, Via, WriteKind};
use portal_engine::http::AppState;
use portal_engine::kit;
use portal_engine::mcp::McpTool;
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::{Schedule, orgs};
use portal_engine::{asks, blobs, tenancy};
use serde_json::json;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Mobile;

const INDEXES: &[(&str, &str)] = &[
    ("apps", "values.code"),
    ("builds", "values.app"),
    ("builds", "values.status"),
    ("releases", "values.build"),
    ("devices", "values.device"),
    ("devices", "values.app"),
];
/// DashApp's own address, which is of every business: links there cannot open the app of one.
const OURS: &str = "dashapp.cloud";
const DAY_MS: i64 = 86_400_000;

/// `1.2` and `1.2.0` are the same version.
pub fn version(text: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = text
        .split('.')
        .map(|p| p.parse().ok().filter(|n| *n < 10_000))
        .collect::<Option<_>>()?;
    match parts[..] {
        [a, b] => Some([a, b, 0]),
        [a, b, c] => Some([a, b, c]),
        _ => None,
    }
}

/// Rules on the generic screens and MCP: what the portal keeps by itself, versions that make sense, and ids that never
/// change once a build carries them.
async fn guard(records: &Records, d: &mut Draft) -> ApiResult<()> {
    if d.module != "apps" {
        return Ok(());
    }
    // The oldest version that works can stop every phone, so this is not for everybody.
    if d.via == Via::Api {
        let members = tenancy::members(&records.db, &d.org).await?;
        if members
            .iter()
            .any(|m| m.email == d.actor && m.role == "member")
        {
            return Err(refused("Only owners and admins may change the apps."));
        }
    }
    if !matches!(d.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let host = d.text("linkHost");
    if host == OURS || host.ends_with(&format!(".{OURS}")) {
        return Err(invalid(
            "linkHost",
            "Use an address of your own business, such as shop.acme.in.",
        ));
    }
    let was = |key: &str| d.current.as_ref().and_then(|c| c.values.get(key)).cloned();
    let code = was("code").unwrap_or_else(|| json!(random_code(12)));
    let devices = was("devices").unwrap_or(json!(0));
    if let (Some(least), Some(new)) = (version(d.text("minVersion")), version(d.text("latest")))
        && least > new
    {
        return Err(invalid(
            "minVersion",
            "The oldest version that works cannot be newer than the newest.",
        ));
    }
    if let Some(app) = &d.current {
        for (key, platform) in [("androidId", "android"), ("iosId", "ios")] {
            if d.was(key).is_empty() || d.was(key) == d.text(key) {
                continue;
            }
            let made = json!({ "app": app.id, "platform": platform, "status": "built" });
            if !find(records, &d.org, "builds", made).await?.is_empty() {
                return Err(conflict(
                    "The app was made with this id already. Phones would see another app; add a new one instead.",
                ));
            }
        }
    }
    d.values.insert("code".into(), code);
    d.values.insert("devices".into(), devices);
    Ok(())
}

/// Every hour: builds the machine forgot, phones per app, and phones not seen for 90 days.
async fn round(records: &Records, org: &str) -> ApiResult<()> {
    builds::lost(records, org).await?;
    let who = Actor::person("system@mobile");
    let old = doc! { "orgId": org, "values.seenAt": { "$lt": stamp(now_ms() - 90 * DAY_MS) } };
    let phones = records.db.collection::<Document>("devices");
    phones.delete_many(old).await?;
    for app in find(records, org, "apps", json!({})).await? {
        let lately = json!({ "app": app.id, "seenAt": { "$gt": stamp(now_ms() - 30 * DAY_MS) } });
        let phones = find(records, org, "devices", lately).await?.len();
        if json!(phones).as_f64() != Some(app.f("devices")) {
            patch(
                records,
                org,
                "apps",
                &app.id,
                &vals(json!({ "devices": phones })),
                &who,
            )
            .await?;
        }
    }
    Ok(())
}

impl Extension for Mobile {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            kit::indexes(records, INDEXES).await?;
            blobs::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            machine::indexes(records).await.map_err(|e| e.to_string())
        })
    }

    fn bindings(&self) -> Vec<String> {
        vec![asks::HEARD.to_owned()]
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == asks::HEARD {
                machine::LINE.heard(records, ev).await
            } else {
                Ok(())
            }
        })
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(guard(records, draft))
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        desk::router()
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        public::router()
            .merge(crashes::router())
            .merge(links::router())
    }

    fn public_uploads(self: Arc<Self>) -> axum::Router<AppState> {
        public::uploads()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "mobile.round",
            Duration::from_secs(3600),
            |records: Records| async move {
                for org in orgs(&records).await? {
                    if let Err(e) = round(&records, &org).await {
                        tracing::warn!(org, error = %e.message, "mobile round");
                    }
                }
                Ok(())
            },
        )]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Mobile)))
}
