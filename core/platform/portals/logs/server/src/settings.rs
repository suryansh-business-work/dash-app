//! What an organization keeps: which levels are stored, for how many days, how long message logs stay, and the targets
//! the Monitoring page measures against. A clean-up once a day deletes what is older.

use crate::cost::{self, MessagePrice};
use crate::find::{self, LOGS, MESSAGES};
use crate::{groups, own};
use mongodb::bson::{DateTime, Document, doc, from_document, to_document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::schedule;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const TABLE: &str = "logs_settings";
pub const LEVELS: [&str; 4] = ["error", "warn", "info", "debug"];
/// A year, like the event log.
const DEFAULT_DAYS: i64 = 365;
const MAX_DAYS: i64 = 3650;

/// What happens with the logs of one level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Level {
    /// Keep the logs apps send at this level; off drops them as they arrive.
    pub on: bool,
    /// Days they stay, 1 to 3650; 0 keeps them for ever.
    pub days: i64,
}

/// What the organization aims for; left out, the page shows the figure alone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Targets {
    /// At most this many errors a day.
    pub errors_per_day: Option<f64>,
    /// At least this share of messages delivered, 0 to 1.
    pub delivery_rate: Option<f64>,
    /// At least this share of payments captured, 0 to 1.
    pub payment_success: Option<f64>,
    /// At most this many blocked requests a day.
    pub blocked_per_day: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// error, warn, info and debug.
    pub levels: BTreeMap<String, Level>,
    /// Days message logs stay, 1 to 3650; 0 keeps them for ever.
    pub message_days: i64,
    /// What one message costs, to write its cost on the log when it goes out.
    #[serde(default)]
    pub message_prices: Vec<MessagePrice>,
    #[serde(default)]
    pub targets: Targets,
}

impl Default for Settings {
    fn default() -> Self {
        let level = Level {
            on: true,
            days: DEFAULT_DAYS,
        };
        Self {
            levels: LEVELS
                .iter()
                .map(|l| ((*l).to_owned(), level.clone()))
                .collect(),
            message_days: 0,
            message_prices: Vec::new(),
            targets: Targets::default(),
        }
    }
}

impl Settings {
    /// Is a log of this level kept?
    pub fn keeps(&self, level: &str) -> bool {
        self.levels.get(level).is_none_or(|l| l.on)
    }

    fn check(&self) -> Result<(), FieldErrors> {
        let mut wrong = FieldErrors::new();
        if !self.levels.keys().map(String::as_str).eq(sorted_levels()) {
            wrong.insert("levels".into(), "Give error, warn, info and debug.".into());
        }
        let days = "Use 1 to 3650 days, or 0 to keep them for ever.";
        for (name, level) in &self.levels {
            if !(0..=MAX_DAYS).contains(&level.days) {
                wrong.insert(format!("levels.{name}"), days.into());
            }
        }
        if !(0..=MAX_DAYS).contains(&self.message_days) {
            wrong.insert("messageDays".into(), days.into());
        }
        cost::check(&self.message_prices, &mut wrong);
        let t = &self.targets;
        for (key, share) in [
            ("deliveryRate", t.delivery_rate),
            ("paymentSuccess", t.payment_success),
        ] {
            if share.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
                wrong.insert(format!("targets.{key}"), "Use 0 to 100 percent.".into());
            }
        }
        for (key, most) in [
            ("errorsPerDay", t.errors_per_day),
            ("blockedPerDay", t.blocked_per_day),
        ] {
            if most.is_some_and(|v| !(0.0..=1e9).contains(&v)) {
                wrong.insert(format!("targets.{key}"), "Use 0 or more.".into());
            }
        }
        if wrong.is_empty() { Ok(()) } else { Err(wrong) }
    }
}

fn sorted_levels() -> impl Iterator<Item = &'static str> {
    let mut all = LEVELS;
    all.sort_unstable();
    all.into_iter()
}

/// The organization's settings, or the defaults while it has none.
pub async fn read(records: &Records, org: &str) -> ApiResult<Settings> {
    let row = records
        .db
        .collection::<Document>(TABLE)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(row
        .and_then(|d| d.get_document("settings").cloned().ok())
        .and_then(|d| from_document(d).ok())
        .unwrap_or_default())
}

pub async fn save(records: &Records, org: &str, s: &Settings, by: &str) -> ApiResult<()> {
    s.check().map_err(ApiError::invalid)?;
    let settings = to_document(s).map_err(|e| ApiError::internal(&e))?;
    records
        .db
        .collection::<Document>(TABLE)
        .replace_one(
            doc! { "_id": org },
            doc! { "_id": org, "settings": settings, "updatedAt": DateTime::now(), "updatedBy": by },
        )
        .upsert(true)
        .await?;
    let values = serde_json::json!({ "settings": s });
    find::publish(records, org, "settings", "Log settings changed", values, by).await
}

/// Deletes what an organization no longer keeps.
async fn sweep(records: &Records, org: &str) -> ApiResult<()> {
    let s = read(records, org).await?;
    let old = |days: i64| {
        let since = find::now_ms() - days * 86_400_000;
        doc! { "orgId": org, "createdAt": { "$lt": DateTime::from_millis(since) } }
    };
    let mut gone = 0;
    for (name, level) in s.levels.iter().filter(|(_, l)| l.days > 0) {
        let mut rows = old(level.days);
        rows.insert("values.level", name);
        gone += records.coll(LOGS).delete_many(rows).await?.deleted_count;
    }
    if let Some(level) = s.levels.get("error") {
        groups::forget(records, org, level.days).await?;
    }
    let why = "Older than the log settings keep";
    find::tell_deleted(records, org, records.module(LOGS)?, gone, "logs", why).await?;
    if s.message_days > 0 {
        let rows = old(s.message_days);
        let gone = records
            .coll(MESSAGES)
            .delete_many(rows)
            .await?
            .deleted_count;
        find::tell_deleted(records, org, records.module(MESSAGES)?, gone, "logs", why).await?;
    }
    Ok(())
}

/// The daily clean-up of every organization; one that fails does not stop the others.
pub async fn clean_up(records: Records) -> Result<(), String> {
    for org in schedule::orgs(&records).await? {
        if let Err(e) = sweep(&records, &org).await {
            tracing::error!(org, error = %e.message, "the logs clean-up failed");
        }
    }
    groups::forget(&records, groups::OWN, own::DAYS)
        .await
        .map_err(|e| e.message)
}
