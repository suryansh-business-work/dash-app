//! The comments under a learning, as the team sees them: anyone in Support can take a bad one off the public help page,
//! with a reason. The visitors' side is in `feed.rs`.

use crate::feed::comments_of;
use crate::routes::{bump, field_error, live, obj, person, remove, save};
use crate::rules::text;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

/// `{ items: [{ id, author, text, at }] }`: the newest hundred.
pub async fn list(records: &Records, org: &str, learning: &str) -> ApiResult<Value> {
    live(records, org, "learnings", learning).await?;
    let all = comments_of(records, org, learning).await?;
    let items: Vec<Value> = all
        .iter()
        .map(|c| {
            let v = &c.values;
            let author = text(v, "author").or_else(|| text(v, "viewer"));
            json!({ "id": c.id, "author": author, "text": text(v, "comment"), "at": c.created_at })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// Takes comment `line` off `learning`. The comment and the reason stay in the deleted record.
pub async fn take_off(
    records: &Records,
    org: &str,
    learning: &str,
    line: &str,
    reason: &str,
    by: &str,
) -> ApiResult<()> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(field_error("reason", "Say why"));
    }
    if reason.chars().count() > 500 {
        return Err(field_error("reason", "Use at most 500 characters"));
    }
    let found = live(records, org, "learning-activity", line)
        .await
        .ok()
        .filter(|c| {
            text(&c.values, "learning").as_deref() == Some(learning)
                && text(&c.values, "kind").as_deref() == Some("comment")
        });
    let comment = found.ok_or_else(|| ApiError::not_found("This comment is not here any more."))?;
    let why = obj(json!({ "removedWhy": reason }));
    save(records, org, "learning-activity", &comment, why, by).await?;
    remove(records, org, "learning-activity", line, by).await?;
    bump(records, org, learning, "comments", -1, by).await
}

async fn list_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    Ok(Json(list(&state.records, &org, &id).await?))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Why {
    reason: String,
}

async fn remove_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, line)): Path<(String, String, String)>,
    Json(input): Json<Why>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    take_off(records, &org, &id, &line, &input.reason, &email).await?;
    Ok(Json(list(records, &org, &id).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/support/learnings/{id}/comments", get(list_route))
        .route(
            "/o/{org}/support/learnings/{id}/comments/{line}/remove",
            post(remove_route),
        )
}
