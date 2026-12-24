//! Videos that were uploaded with a `videos` record, at a public address (`/media/{org}/video/{file}.mp4`) for as long
//! as the record exists. The record's link becomes that address, so every block, app and captions list plays it like
//! any other video file.

use crate::public::open_org;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use mongodb::bson::{Bson, doc};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::film;
use portal_engine::http::AppState;
use portal_engine::values::is_id;
use serde_json::Value;

/// The address of an uploaded video, from the value of its file field.
pub fn address(org: &str, file: &Value) -> Option<String> {
    let id = file["id"].as_str().filter(|id| is_id(id))?;
    let end = film::ending(file["mime"].as_str().unwrap_or_default());
    Some(format!("{}{id}.{end}", home(org)))
}

/// Where the uploaded videos of an organization are.
pub fn home(org: &str) -> String {
    format!("{}/media/{org}/video/", portal_url("website"))
}

pub async fn show(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let missing = || ApiError::not_found("This video does not exist.");
    let id = file.split('.').next().unwrap_or_default();
    if !is_id(id) {
        return Err(missing());
    }
    let records = &state.records;
    open_org(records, &org).await.map_err(|_| missing())?;
    let used = doc! { "orgId": &org, "deletedAt": Bson::Null, "values.file.id": id };
    if records.coll("videos").find_one(used).await?.is_none() {
        return Err(missing());
    }
    let mut res = film::play(records, &org, id, &headers)
        .await?
        .ok_or_else(missing)?;
    // The website itself can be at another domain.
    res.headers_mut().insert(
        axum::http::HeaderName::from_static("cross-origin-resource-policy"),
        axum::http::HeaderValue::from_static("cross-origin"),
    );
    Ok(res)
}
