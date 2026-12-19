//! Which versions of an app people really have. The app checks in when it starts
//! (`POST /api/tech/v1/apps/check-in`, a key for `installs`, which sits inside the app and can do nothing else) and
//! hears whether there is a newer version. Of a device only a hash is kept, for 90 days; no name, address or place.

use crate::apps::{self, App};
use crate::clock::{DAY_MS, now_ms, today};
use crate::keys;
use crate::monitors::{kept_for, whole};
use crate::preflight::{is_version, numbers};
use crate::routes::field_error;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::Limit;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::cmp::Reverse;

pub const INSTALLS: &str = "tech_installs";
/// Days without a word after which a device no longer counts.
const ACTIVE_DAYS: i64 = 30;
/// A whole office may start the app behind one address.
const PER_ADDRESS: Limit = Limit::per_minute(300, u32::MAX);
const PER_ORG: Limit = Limit::per_minute(u32::MAX, 12_000);

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(INSTALLS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let keys = doc! { "orgId": 1, "app": 1, "last": -1 };
    db.collection::<Document>(INSTALLS)
        .create_indexes([
            kept_for(doc! { "last": 1 }, 90),
            IndexModel::builder().keys(keys).build(),
        ])
        .await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckIn {
    platform: String,
    /// The app's identifier in its store.
    app: String,
    version: String,
    /// Anything that stays the same on one device.
    device: String,
    #[serde(default)]
    os: String,
}

/// What a device should do about its version.
fn verdict(version: &str, latest: Option<&str>, minimum: Option<&str>) -> &'static str {
    let mine = numbers(version);
    if minimum.is_some_and(|m| mine < numbers(m)) {
        "required"
    } else if latest.is_some_and(|l| mine < numbers(l)) {
        "available"
    } else {
        "none"
    }
}

async fn check_in(records: &Records, org: &str, c: &CheckIn) -> ApiResult<Value> {
    let version = c.version.trim();
    if !is_version(version) {
        return Err(field_error("version", "Send a version such as 1.4.0."));
    }
    let device = c.device.trim();
    if !(8..=200).contains(&device.len()) {
        return Err(field_error("device", "Send from 8 to 200 characters."));
    }
    let Some(app) = apps::named(records, org, &c.platform, c.app.trim()).await? else {
        return Err(field_error("app", "Tech does not know this app yet."));
    };
    let latest = apps::live_version(records, org, &app.id).await?;
    let update = verdict(version, latest.as_deref(), app.minimum.as_deref());
    let os: String = c.os.trim().chars().take(60).collect();
    let id = token_hash(&format!("{org}:{}:{device}", app.id));
    let now = DateTime::now();
    let row = doc! { "orgId": org, "app": &app.id, "version": version, "os": os, "last": now };
    let change = doc! { "$set": row, "$setOnInsert": { "first": now } };
    let mine = doc! { "_id": &id };
    table(records).update_one(mine, change).upsert(true).await?;
    // The words about a newer version come once a day; an update that is needed is said every time.
    let mut say = update == "required";
    if update != "none" {
        let quiet = doc! { "_id": &id, "noticed": { "$ne": today() } };
        let set = doc! { "$set": { "noticed": today() } };
        say |= table(records).update_one(quiet, set).await?.modified_count > 0;
    }
    Ok(json!({
        "latest": latest, "minimum": app.minimum, "update": update, "storeUrl": app.store_url,
        "notice": say.then(|| app.words()),
    }))
}

/// The devices of an app seen in the last 30 days, counted by a field: its value, how many, and how many of them were
/// told of a newer version.
async fn counted(
    records: &Records,
    org: &str,
    app: &str,
    field: &str,
) -> ApiResult<Vec<(String, i64, i64)>> {
    let since = DateTime::from_millis(now_ms() - ACTIVE_DAYS * DAY_MS);
    let told = doc! { "$sum": { "$cond": [{ "$gt": ["$noticed", ""] }, 1_i64, 0_i64] } };
    let steps = [
        doc! { "$match": { "orgId": org, "app": app, "last": { "$gte": since } } },
        doc! { "$group": { "_id": format!("${field}"), "n": { "$sum": 1_i64 }, "told": told } },
        doc! { "$sort": { "n": -1, "_id": 1 } },
    ];
    let rows: Vec<Document> = table(records).aggregate(steps).await?.try_collect().await?;
    Ok(rows
        .iter()
        .map(|d| {
            let name = d.get_str("_id").unwrap_or_default().to_owned();
            (name, whole(d, "n"), whole(d, "told"))
        })
        .collect())
}

/// The devices of an app by version, newest first, and by system.
pub async fn summary(records: &Records, org: &str, app: &App) -> ApiResult<Value> {
    let latest = apps::live_version(records, org, &app.id).await?;
    let mut versions = counted(records, org, &app.id, "version").await?;
    versions.sort_by_key(|(version, _, _)| Reverse(numbers(version)));
    let (mut all, mut outdated, mut blocked, mut noticed) = (0, 0, 0, 0);
    let mut rows = Vec::new();
    for (version, n, told) in &versions {
        let update = verdict(version, latest.as_deref(), app.minimum.as_deref());
        all += n;
        noticed += told;
        outdated += if update == "none" { 0 } else { *n };
        blocked += if update == "required" { *n } else { 0 };
        rows.push(json!({ "version": version, "count": n, "update": update }));
    }
    let systems = counted(records, org, &app.id, "os").await?;
    let systems: Vec<Value> = systems
        .iter()
        .map(
            |(os, n, _)| json!({ "name": if os.is_empty() { "Not said" } else { os }, "count": n }),
        )
        .collect();
    Ok(
        json!({ "days": ACTIVE_DAYS, "devices": all, "outdated": outdated, "blocked": blocked, "noticed": noticed,
        "latest": latest, "versions": rows, "systems": systems }),
    )
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/tech/v1/apps/check-in", post(arrive))
}

async fn arrive(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(c): Json<CheckIn>,
) -> ApiResult<Json<Value>> {
    let (org, _) = keys::opened_at(&s, &h, "installs", PER_ADDRESS, PER_ORG).await?;
    Ok(Json(check_in(&s.records, &org, &c).await?))
}
