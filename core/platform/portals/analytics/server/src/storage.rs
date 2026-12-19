//! How much each organization stores here, counted once a day: how many of each kind and how many bytes, how fast that
//! grows, and the limit the platform team gave it. Near the limit its owners and admins are told by mail, once per
//! step. A limit warns; it never drops or deletes anything.

use crate::audit;
use crate::history::reason_of;
use crate::jobs;
use crate::letter::{Letter, Part, Row};
use crate::mails::{self, org_name};
use crate::period::{DAY_MS, day_key, iso, round1};
use crate::routes::{manager, portal_link};
use crate::store::{self, int, ms, s};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::schedule;
use portal_engine::tenancy;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

/// One count per organization and day.
const DAYS: &str = "_storage_days";
const LIMITS: &str = "_storage_limits";
const KEPT: Duration = Duration::from_secs(400 * 24 * 60 * 60);
/// What is counted: its key, its name and where it is stored.
const KINDS: [(&str, &str, &str); 7] = [
    ("events", "Events", store::EVENTS),
    ("visits", "Visits", store::SESSIONS),
    ("names", "Names of people", crate::known::KNOWN),
    ("counts", "Daily counts", crate::activity::DAYS),
    ("records", "Records of other portals", crate::facts::FACTS),
    ("links", "Clicks of links", crate::link_clicks::CLICKS),
    ("mails", "Mails and notices", "deliveries"),
];
/// The steps of a limit, in percent, at which the owners and admins are told.
const STEPS: [i64; 2] = [80, 100];
/// The days growth is read over.
const GROWTH_DAYS: i64 = 30;
const MB: i64 = 1024 * 1024;
const MOST_MB: i64 = 10 * 1024 * 1024;
const TEAM_ONLY: &str = "Storage limits are for the platform team.";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/storage", get(one))
        .route("/o/{org}/analytics/storage/count", post(count_now))
        .route("/o/{org}/analytics/storage/all", get(all).put(set_limit))
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, DAYS)
        .create_indexes([
            store::index(doc! { "orgId": 1, "day": -1 }, true),
            store::gone_after("at", KEPT),
        ])
        .await
        .map(|_| ())
}

/// The organization's count of one day.
#[derive(Debug, Clone, Default, PartialEq)]
struct Count {
    day: String,
    at: i64,
    bytes: i64,
    kinds: Document,
}

impl Count {
    fn of(d: &Document) -> Self {
        Self {
            day: s(d, "day"),
            at: ms(d, "at"),
            bytes: int(d, "bytes"),
            kinds: d.get_document("kinds").cloned().unwrap_or_default(),
        }
    }
}

/// Counts what `org` stores and keeps it as today's count.
async fn count(db: &Database, org: &str, now: i64) -> Result<Count, mongodb::error::Error> {
    let mut kinds = Document::new();
    let mut bytes = 0;
    for (key, _, name) in KINDS {
        let rows: Vec<Document> = store::coll(db, name)
            .aggregate([
                doc! { "$match": { "orgId": org } },
                doc! { "$group": { "_id": null, "count": { "$sum": 1_i64 }, "bytes": { "$sum": { "$bsonSize": "$$ROOT" } } } },
            ])
            .await?
            .try_collect()
            .await?;
        let (n, size) = rows
            .first()
            .map_or((0, 0), |d| (int(d, "count"), int(d, "bytes")));
        kinds.insert(key, doc! { "count": n, "bytes": size });
        bytes += size;
    }
    let made = Count {
        day: day_key(now, 0),
        at: now,
        bytes,
        kinds,
    };
    store::coll(db, DAYS)
        .update_one(
            doc! { "orgId": org, "day": &made.day },
            doc! { "$set": { "at": DateTime::from_millis(now), "bytes": bytes, "kinds": &made.kinds } },
        )
        .upsert(true)
        .await?;
    Ok(made)
}

/// The organization's newest counts, the oldest first.
async fn counts(db: &Database, org: &str, days: i64) -> Result<Vec<Count>, mongodb::error::Error> {
    let rows: Vec<Document> = store::coll(db, DAYS)
        .find(doc! { "orgId": org })
        .sort(doc! { "day": -1 })
        .limit(days)
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().rev().map(Count::of).collect())
}

/// Bytes a day over the days counted; None before a week has passed.
fn growth(days: &[Count]) -> Option<i64> {
    let (first, last) = (days.first()?, days.last()?);
    let passed = (last.at - first.at) / DAY_MS;
    (passed >= 7).then(|| (last.bytes - first.bytes) / passed)
}

/// The highest step `percent` has reached, 0 for none.
fn step_of(percent: f64) -> i64 {
    STEPS
        .into_iter()
        .filter(|p| percent >= *p as f64)
        .max()
        .unwrap_or(0)
}

fn percent_of(bytes: i64, limit: i64) -> f64 {
    round1(bytes as f64 * 100.0 / limit.max(1) as f64)
}

/// 1536 bytes is "1.5 KB".
fn size_words(bytes: i64) -> String {
    let mut n = bytes as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if n < 1024.0 {
            return format!("{} {unit}", round1(n));
        }
        n /= 1024.0;
    }
    format!("{} TB", round1(n))
}

async fn limit_of(db: &Database, org: &str) -> Result<Option<Document>, mongodb::error::Error> {
    store::coll(db, LIMITS).find_one(doc! { "_id": org }).await
}

fn limit_json(limit: &Document, bytes: i64) -> Value {
    let most = int(limit, "bytes");
    let percent = percent_of(bytes, most);
    json!({ "bytes": most, "percent": percent, "step": step_of(percent), "reason": s(limit, "reason"), "by": s(limit, "by"), "at": iso(ms(limit, "at")) })
}

/// What one organization stores, as its own people see it.
pub async fn storage_of(db: &Database, org: &str) -> ApiResult<Value> {
    let days = counts(db, org, GROWTH_DAYS + 1).await?;
    let last = days.last().cloned();
    let kinds: Vec<Value> = KINDS
        .iter()
        .map(|(key, label, _)| {
            let one = last
                .as_ref()
                .and_then(|c| c.kinds.get_document(key).ok())
                .cloned()
                .unwrap_or_default();
            json!({ "key": key, "label": label, "count": int(&one, "count"), "bytes": int(&one, "bytes") })
        })
        .collect();
    let bytes = last.as_ref().map_or(0, |c| c.bytes);
    let a_day = growth(&days);
    let limit = limit_of(db, org).await?;
    let left = limit.as_ref().map(|l| int(l, "bytes") - bytes);
    let full = left
        .zip(a_day)
        .filter(|(left, a_day)| *left > 0 && *a_day > 0)
        .map(|(left, a_day)| left / a_day);
    Ok(json!({
        "countedAt": last.map(|c| iso(c.at)), "bytes": bytes, "kinds": kinds, "growthPerDay": a_day,
        "limit": limit.map(|l| limit_json(&l, bytes)), "fullInDays": full,
        "days": days.iter().map(|c| json!({ "day": c.day, "bytes": c.bytes })).collect::<Vec<_>>(),
    }))
}

/// Tells the owners and admins that another step of the limit is reached; how many mails. Each step is told once until
/// the organization is below it again.
async fn warn(records: &Records, org: &str, now: &Count, link: &str) -> ApiResult<usize> {
    let db = &records.db;
    let Some(limit) = limit_of(db, org).await? else {
        return Ok(0);
    };
    let most = int(&limit, "bytes");
    let percent = percent_of(now.bytes, most);
    let step = step_of(percent);
    let told = int(&limit, "told");
    if step == told {
        return Ok(0);
    }
    // Claimed first, so that two servers never tell the same step twice.
    let claimed = store::coll(db, LIMITS)
        .update_one(
            doc! { "_id": org, "told": limit.get("told").cloned() },
            doc! { "$set": { "told": step } },
        )
        .await?;
    if step < told || claimed.modified_count == 0 {
        return Ok(0);
    }
    let title = if step >= 100 {
        "Your analytics storage is full".to_owned()
    } else {
        format!("Your analytics storage is {percent}% full")
    };
    let row = |label: &str, value: String| Row {
        label: label.into(),
        value,
        ..Row::default()
    };
    let body = Letter {
        from: org_name(db, org).await,
        title: title.clone(),
        parts: vec![
            Part::Text("Nothing is deleted and events are still counted. To store less, keep events for fewer days or delete a part that you no longer need.".into()),
            Part::Figures(
                String::new(),
                vec![row("Stored", size_words(now.bytes)), row("Limit", size_words(most))],
            ),
        ],
        open: Some(("Open stored data".into(), format!("{link}/stored-data"))),
        why: "You get this because you are an owner or admin of this organization.".into(),
    }
    .html();
    let mut sent = 0;
    for m in tenancy::members(db, org).await? {
        if matches!(m.role.as_str(), "owner" | "admin") {
            mails::queue(records, org, (&title, &body), &m.email, "storage").await?;
            sent += 1;
        }
    }
    let values = json!({ "percent": percent, "bytes": now.bytes, "limit": most });
    audit::publish(
        records,
        org,
        "analytics",
        "storage.near-limit",
        (org, &title),
        values,
    )
    .await;
    Ok(sent)
}

/// Counts one organization now, and warns it when it has to be.
pub async fn measure(records: &Records, org: &str, link: &str) -> ApiResult<usize> {
    let made = count(&records.db, org, store::now()).await?;
    warn(records, org, &made, link).await
}

/// The daily job: every organization, one after another. One that fails does not stop the others.
pub async fn measure_all(
    records: &Records,
    link: impl Fn(&str) -> String,
) -> Result<String, String> {
    let (mut counted, mut warned, mut failed) = (0, 0, 0);
    for org in schedule::orgs(records).await? {
        match measure(records, &org, &link(&org)).await {
            Ok(sent) => {
                counted += 1;
                warned += usize::from(sent > 0);
            }
            Err(e) => {
                tracing::error!(error = %e.message, org, "counting storage failed");
                failed += 1;
            }
        }
    }
    let said = format!("Counted {counted} organizations, warned {warned}.");
    if failed == 0 {
        Ok(said)
    } else {
        Err(format!(
            "{said} {failed} could not be counted: the server log says why."
        ))
    }
}

/// Every organization with what it stores and its limit, the biggest first (the platform team).
pub async fn all_of(db: &Database) -> ApiResult<Value> {
    let orgs: Vec<Document> = store::coll(db, "_orgs")
        .find(doc! {})
        .await?
        .try_collect()
        .await?;
    let newest: Vec<Document> = store::coll(db, DAYS)
        .aggregate([
            doc! { "$sort": { "orgId": 1, "day": -1 } },
            doc! { "$group": { "_id": "$orgId", "at": { "$first": "$at" }, "bytes": { "$first": "$bytes" } } },
        ])
        .await?
        .try_collect()
        .await?;
    let newest: HashMap<String, Document> = newest.into_iter().map(|d| (s(&d, "_id"), d)).collect();
    let limits: Vec<Document> = store::coll(db, LIMITS)
        .find(doc! {})
        .await?
        .try_collect()
        .await?;
    let limits: HashMap<String, Document> = limits.into_iter().map(|d| (s(&d, "_id"), d)).collect();
    let mut rows: Vec<(i64, Value)> = orgs
        .iter()
        .map(|o| {
            let id = s(o, "_id");
            let count = newest.get(&id);
            let bytes = count.map_or(0, |c| int(c, "bytes"));
            let name = Some(s(o, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
            let row = json!({
                "org": id, "name": name, "countedAt": count.map(|c| iso(ms(c, "at"))), "bytes": bytes,
                "limit": limits.get(&id).map(|l| limit_json(l, bytes)),
            });
            (bytes, row)
        })
        .collect();
    rows.sort_by_key(|(bytes, _)| -bytes);
    let total: i64 = rows.iter().map(|(bytes, _)| bytes).sum();
    Ok(
        json!({ "bytes": total, "organizations": rows.into_iter().map(|(_, r)| r).collect::<Vec<_>>() }),
    )
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limit {
    pub org: String,
    /// None takes the limit away.
    pub megabytes: Option<i64>,
    pub reason: String,
}

/// Gives an organization its limit, or takes it away.
pub async fn save_limit(records: &Records, by: &str, l: Limit) -> ApiResult<Value> {
    let reason = reason_of(&l.reason)?;
    let db = &records.db;
    if !store::org_exists(db, &l.org).await {
        return Err(ApiError::not_found("No such organization."));
    }
    let coll = store::coll(db, LIMITS);
    match l.megabytes {
        Some(mb) if (1..=MOST_MB).contains(&mb) => {
            let set = doc! { "bytes": mb * MB, "reason": reason, "by": by, "at": DateTime::now(), "told": 0_i64 };
            coll.update_one(doc! { "_id": &l.org }, doc! { "$set": set })
                .upsert(true)
                .await?;
        }
        Some(_) => {
            let mut e = FieldErrors::new();
            e.insert("megabytes".into(), format!("Use 1 to {MOST_MB} megabytes."));
            return Err(ApiError::invalid(e));
        }
        None => {
            coll.delete_one(doc! { "_id": &l.org }).await?;
        }
    }
    let told = json!({ "megabytes": l.megabytes, "reason": reason });
    let about = (l.org.as_str(), "Storage limit");
    audit::publish(records, &l.org, by, "storage-limit.updated", about, told).await;
    Ok(json!({ "org": l.org, "megabytes": l.megabytes }))
}

async fn one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, "see what is stored").await?;
    Ok(Json(storage_of(&state.records.db, &org).await?))
}

async fn count_now(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, "count what is stored").await?;
    measure(&state.records, &org, &portal_link(&state, &org)).await?;
    Ok(Json(storage_of(&state.records.db, &org).await?))
}

async fn all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    jobs::team(&state, &headers, &org, TEAM_ONLY).await?;
    Ok(Json(all_of(&state.records.db).await?))
}

async fn set_limit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Limit>,
) -> ApiResult<Json<Value>> {
    let user = jobs::team(&state, &headers, &org, TEAM_ONLY).await?;
    Ok(Json(save_limit(&state.records, &user.email, b).await?))
}

/// What the tools about limits ask first.
pub fn for_team(call: &portal_engine::mcp::ToolCall) -> ApiResult<()> {
    jobs::team_call(call, TEAM_ONLY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(day: i64, bytes: i64) -> Count {
        Count {
            at: day * DAY_MS,
            bytes,
            ..Count::default()
        }
    }

    #[test]
    fn reads_growth_and_steps() {
        assert_eq!(growth(&[]), None);
        assert_eq!(growth(&[on(1, 10), on(7, 70)]), None, "less than a week");
        assert_eq!(growth(&[on(1, 10), on(5, 900), on(11, 1010)]), Some(100));
        assert_eq!(growth(&[on(1, 100), on(11, 0)]), Some(-10));
        assert_eq!(
            [79.9, 80.0, 99.9, 100.0, 250.0].map(step_of),
            [0, 80, 80, 100, 100]
        );
        assert_eq!(size_words(512), "512 bytes");
        assert_eq!(size_words(1536), "1.5 KB");
        assert_eq!(size_words(3 * 1024 * MB), "3 GB");
        assert_eq!(size_words(2 * 1024 * 1024 * MB), "2 TB");
    }
}
