//! Visits of the organization's people to DashApp's own pages, kept to be watched again where owners switched replays
//! on (own_use.rs): the steps the shared UI sent, in pieces as they came. The person is a hash. Watching one needs a
//! reason, which goes to the audit trail; replays end after the days the organization chose.

use crate::period::{DAY_MS, iso};
use crate::routes::manager;
use crate::store::{self, coll};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const REPLAYS: &str = "_replays";
const PIECES: &str = "_replay_pieces";
const PAGE: u64 = 50;
/// Steps one replay keeps at most.
const MOST_STEPS: i64 = 20_000;

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    coll(db, REPLAYS)
        .create_indexes([
            store::index(doc! { "orgId": 1, "started": -1 }, false),
            store::gone_after("endsAt", Duration::ZERO),
        ])
        .await?;
    coll(db, PIECES)
        .create_indexes([
            store::index(doc! { "replay": 1, "at": 1 }, false),
            store::gone_after("endsAt", Duration::ZERO),
        ])
        .await
        .map(|_| ())
}

fn first_time(steps: &[Value]) -> Option<i64> {
    steps.iter().filter_map(|s| s["t"].as_i64()).min()
}

/// Adds a batch of steps to the visit it belongs to.
pub async fn keep(
    db: &Database,
    org: &str,
    portal: &str,
    (session, person): (&str, &str),
    steps: &[Value],
    days: i64,
) -> mongodb::error::Result<()> {
    if session.is_empty() || steps.is_empty() {
        return Ok(());
    }
    let id = format!("{org}|{portal}|{session}");
    let now = store::now();
    let from = first_time(steps).unwrap_or(now);
    let to = steps
        .iter()
        .filter_map(|s| s["t"].as_i64())
        .max()
        .unwrap_or(now);
    let ends = DateTime::from_millis(now + days * DAY_MS);
    let pages: Vec<String> = steps
        .iter()
        .filter(|s| s["k"] == "view")
        .filter_map(|s| s["page"].as_str().map(str::to_owned))
        .collect();
    let clicks = steps.iter().filter(|s| s["k"] == "click").count() as i64;
    let rows = coll(db, REPLAYS);
    let had = rows.find_one(doc! { "_id": &id }).await?;
    if had
        .as_ref()
        .is_some_and(|d| d.get_i64("steps").unwrap_or(0) >= MOST_STEPS)
    {
        return Ok(());
    }
    rows.update_one(
        doc! { "_id": &id },
        doc! {
            "$setOnInsert": { "orgId": org, "portal": portal, "session": session, "person": person },
            "$min": { "started": DateTime::from_millis(from) },
            "$max": { "ended": DateTime::from_millis(to) },
            "$inc": { "steps": steps.len() as i64, "clicks": clicks },
            "$addToSet": { "pages": { "$each": pages } },
            "$set": { "endsAt": ends },
        },
    )
    .upsert(true)
    .await?;
    coll(db, PIECES)
        .insert_one(doc! { "replay": &id, "orgId": org, "at": DateTime::from_millis(from), "steps": Value::Array(steps.to_vec()).to_string(), "endsAt": ends })
        .await?;
    Ok(())
}

/// Every replay of an organization, when it switches them off.
pub async fn forget_org(db: &Database, org: &str) -> mongodb::error::Result<()> {
    coll(db, REPLAYS).delete_many(doc! { "orgId": org }).await?;
    coll(db, PIECES).delete_many(doc! { "orgId": org }).await?;
    Ok(())
}

fn row(d: &Document) -> Value {
    let at = |k: &str| d.get_datetime(k).map(|t| t.timestamp_millis()).unwrap_or(0);
    let pages: Vec<&str> = d
        .get_array("pages")
        .map(|a| a.iter().filter_map(|p| p.as_str()).collect())
        .unwrap_or_default();
    let person = d.get_str("person").unwrap_or_default();
    json!({
        "id": d.get_str("_id").unwrap_or_default(), "portal": d.get_str("portal").unwrap_or_default(),
        "person": person.chars().take(8).collect::<String>(), "started": iso(at("started")), "ended": iso(at("ended")),
        "durationMs": at("ended") - at("started"), "steps": d.get_i64("steps").unwrap_or(0),
        "clicks": d.get_i64("clicks").unwrap_or(0), "pages": pages,
    })
}

pub async fn list(db: &Database, org: &str, page: u64) -> ApiResult<Value> {
    let f = doc! { "orgId": org };
    let total = coll(db, REPLAYS).count_documents(f.clone()).await?;
    let rows: Vec<Document> = coll(db, REPLAYS)
        .find(f)
        .sort(doc! { "started": -1 })
        .skip(page.saturating_sub(1) * PAGE)
        .limit(PAGE as i64)
        .await?
        .try_collect()
        .await?;
    Ok(
        json!({ "total": total, "page": page.max(1), "pageSize": PAGE, "items": rows.iter().map(row).collect::<Vec<_>>() }),
    )
}

/// One replay's steps in order, after the reason was written to the audit trail.
pub async fn watch(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    reason: &str,
) -> ApiResult<Value> {
    let reason = reason.trim();
    if reason.chars().count() < 3 {
        let mut e = portal_engine::values::FieldErrors::new();
        e.insert(
            "reason".into(),
            "Say in a few words why you watch it.".into(),
        );
        return Err(ApiError::invalid(e));
    }
    let db = &records.db;
    let found = coll(db, REPLAYS)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?;
    let d = found.ok_or_else(|| ApiError::not_found("This replay is gone."))?;
    let pieces: Vec<Document> = coll(db, PIECES)
        .find(doc! { "replay": id, "orgId": org })
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let mut steps: Vec<Value> = pieces
        .iter()
        .filter_map(|p| {
            serde_json::from_str::<Vec<Value>>(p.get_str("steps").unwrap_or_default()).ok()
        })
        .flatten()
        .collect();
    steps.sort_by_key(|s| s["t"].as_i64().unwrap_or(0));
    crate::audit::publish(
        records,
        org,
        by,
        "replays.watched",
        (id, "Replay of a visit"),
        json!({ "reason": reason, "portal": d.get_str("portal").unwrap_or_default() }),
    )
    .await;
    Ok(json!({ "replay": row(&d), "steps": steps }))
}

pub async fn remove(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<Value> {
    let gone = coll(&records.db, REPLAYS)
        .delete_one(doc! { "_id": id, "orgId": org })
        .await?;
    if gone.deleted_count == 0 {
        return Err(ApiError::not_found("This replay is gone."));
    }
    coll(&records.db, PIECES)
        .delete_many(doc! { "replay": id, "orgId": org })
        .await?;
    crate::audit::publish(
        records,
        org,
        by,
        "replays.deleted",
        (id, "Replay of a visit"),
        json!({}),
    )
    .await;
    Ok(json!({ "deleted": true }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Paged {
    page: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Why {
    reason: String,
}

const WHAT: &str = "watch visits to DashApp";

async fn listed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<Paged>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(list(&state.records.db, &org, p.page).await?))
}

async fn watched(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(why): Json<Why>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(
        watch(&state.records, &org, &user.email, &id, &why.reason).await?,
    ))
}

async fn removed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(remove(&state.records, &org, &user.email, &id).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/replays", get(listed))
        .route("/o/{org}/analytics/replays/{id}", delete(removed))
        .route("/o/{org}/analytics/replays/{id}/watch", post(watched))
}
