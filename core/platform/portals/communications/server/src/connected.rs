//! Which connection each channel goes out through, and what is wrong with it: Integrations is asked
//! (`connections.status`), so what is shown is how it stands now. No key and no address is told.

use crate::asks;
use crate::routes::viewer;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/channel-connections", get(route))
}

pub async fn list(records: &Records, org: &str, actor: &Actor) -> ApiResult<Value> {
    let said = asks::look(records, org, "connections.status", actor).await?;
    let setup = format!("{}/o/{org}/connections", portal_url("integrations"));
    Ok(json!({ "items": said["items"], "setup": setup }))
}

async fn route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let actor = Actor::person(&viewer(&state, &headers, &org).await?);
    Ok(Json(list(&state.records, &org, &actor).await?))
}
