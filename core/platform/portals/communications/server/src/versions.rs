//! Earlier versions of an email template. A template is kept as it was before its text changes, so it can be looked at
//! and put back. With "Save as I type" one sitting is many saves; only what stood there before the sitting is kept.

use crate::routes::{template, viewer};
use crate::rules::{millis, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};

const VERSIONS: &str = "_template_versions";
/// What makes another version of a template.
const PARTS: [&str; 7] = [
    "subject",
    "body",
    "design",
    "mjml",
    "footerNote",
    "fragment",
    "variables",
];
/// Saves of one person this close together are one sitting.
const SITTING_MS: i64 = 10 * 60_000;
const KEPT: i64 = 50;

fn kept(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(VERSIONS)
}

pub async fn ensure(records: &Records) -> Result<(), String> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "template": 1, "version": -1 })
        .build();
    let made = kept(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// Is this save the next one of the sitting that brought the template to where it is?
fn same_sitting(last: &Document, now: &RecordView, who: &str, now_ms: i64) -> bool {
    last.get_str("nextBy") == Ok(who)
        && now.updated_by == who
        && millis(&now.updated_at).is_some_and(|at| now_ms - at < SITTING_MS)
}

/// Someone saves the template as `new`: what it said before their sitting is kept.
pub async fn keep_once(
    records: &Records,
    org: &str,
    now: &RecordView,
    new: &Map<String, Value>,
    who: &str,
) -> ApiResult<()> {
    let changed = |k: &&str| text(&now.values, k) != text(new, k);
    if text(&now.values, "channel") != "email" || !PARTS.iter().any(|k| changed(&k)) {
        return Ok(());
    }
    let last = kept(records)
        .find_one(doc! { "orgId": org, "template": &now.id })
        .sort(doc! { "version": -1 })
        .await?;
    if last.is_some_and(|l| same_sitting(&l, now, who, crate::routes::now_ms())) {
        return Ok(());
    }
    keep(records, org, now, who).await
}

/// The template is about to change at once: it is kept as it is now.
pub async fn keep(records: &Records, org: &str, now: &RecordView, who: &str) -> ApiResult<()> {
    let mine = doc! { "orgId": org, "template": &now.id };
    let mut row = mine.clone();
    row.extend(doc! { "version": now.version, "at": &now.updated_at, "by": &now.updated_by, "nextBy": who });
    for k in PARTS {
        row.insert(k, text(&now.values, k));
    }
    // The same save may be tried twice.
    kept(records)
        .update_one(
            doc! { "_id": format!("{org}|{}|{}", now.id, now.version) },
            doc! { "$setOnInsert": row },
        )
        .upsert(true)
        .await?;
    let too_old = kept(records)
        .find_one(mine.clone())
        .sort(doc! { "version": -1 })
        .skip(KEPT.unsigned_abs())
        .await?;
    if let Some(v) = too_old.and_then(|d| d.get_i64("version").ok()) {
        let mut old = mine;
        old.insert("version", doc! { "$lte": v });
        kept(records).delete_many(old).await?;
    }
    Ok(())
}

fn shown(d: &Document) -> Value {
    let mut out = json!({ "version": d.get_i64("version").unwrap_or(0) });
    for k in ["at", "by"].iter().chain(&PARTS) {
        out[*k] = json!(d.get_str(k).unwrap_or_default());
    }
    out
}

/// The earlier versions of a template, newest first.
pub async fn list(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    template(records, org, id).await?;
    let mut rows = kept(records)
        .find(doc! { "orgId": org, "template": id })
        .sort(doc! { "version": -1 })
        .limit(KEPT)
        .await?;
    let mut items = Vec::new();
    while rows.advance().await? {
        items.push(shown(&rows.deserialize_current()?));
    }
    Ok(json!({ "items": items }))
}

/// Saves another text of a template and keeps the one it had.
pub async fn save(
    records: &Records,
    org: &str,
    now: &RecordView,
    values: &Map<String, Value>,
    actor: &Actor,
) -> ApiResult<Value> {
    keep(records, org, now, &actor.email).await?;
    match records
        .update(org, "templates", &now.id, values, now.version, actor)
        .await?
    {
        Outcome::Done(r) => Ok(json!({ "template": r })),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
        Outcome::NotFound => Err(ApiError::not_found("This template no longer exists.")),
    }
}

/// Puts a version back, for AI apps. What stood there until now becomes a version itself.
pub async fn restore(
    records: &Records,
    org: &str,
    id: &str,
    version: i64,
    actor: &Actor,
) -> ApiResult<Value> {
    let now = template(records, org, id).await?;
    let was = kept(records)
        .find_one(doc! { "orgId": org, "template": id, "version": version })
        .await?
        .ok_or_else(|| ApiError::not_found("This version is not kept any more."))?;
    let mut values = now.values.clone();
    for k in PARTS {
        let v = was.get_str(k).unwrap_or_default();
        values.insert(k.into(), if v.is_empty() { Value::Null } else { json!(v) });
    }
    save(records, org, &now, &values, actor).await
}

async fn versions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(list(&state.records, &org, &id).await?))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/email/templates/{id}/versions", get(versions))
}
