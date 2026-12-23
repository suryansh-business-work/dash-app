//! The routes of the platform team's pages: end to end runs and their settings and safety mode, stress tests with
//! their live view and settings, and the channels of the Slack workspace a run's alert can go to. Every one of them
//! answers the platform team alone (`Who::must_be_platform`), and the MCP tools call the same functions.

use crate::util::{Who, who};
use crate::{e2e, stress};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/e2e/runs", get(e2e_runs).post(e2e_start))
        .route("/o/{org}/e2e/settings", get(e2e_settings).put(e2e_save))
        .route("/o/{org}/e2e/safety/end", post(e2e_end_safety))
        .route("/o/{org}/e2e/channels", get(channels))
        .route("/o/{org}/stress/runs", get(stress_runs).post(stress_start))
        .route("/o/{org}/stress/runs/{id}", get(stress_live))
        .route("/o/{org}/stress/runs/{id}/stop", post(stress_stop))
        .route(
            "/o/{org}/stress/settings",
            get(stress_settings).put(stress_save),
        )
}

async fn platform(s: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Who> {
    who(s, h, org).await
}

async fn e2e_runs(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(e2e::list(&s.records, &org, &w).await?))
}

async fn e2e_start(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<e2e::Start>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let w = platform(&s, &h, &org).await?;
    let run = e2e::start(&s.records, &org, &w, &input).await?;
    Ok((StatusCode::CREATED, Json(run.json())))
}

async fn e2e_settings(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(json!(e2e::settings(&s.records, &org, &w).await?)))
}

async fn e2e_save(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<e2e::Save>,
) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(json!(e2e::save(&s.records, &org, &w, &input).await?)))
}

async fn e2e_end_safety(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(e2e::end_safety(&s.records, &org, &w).await?))
}

async fn channels(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(e2e::channels(&s.records, &org, &w).await?))
}

async fn stress_runs(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(stress::list(&s.records, &org, &w).await?))
}

async fn stress_start(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<stress::Start>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let w = platform(&s, &h, &org).await?;
    let run = stress::start(&s.records, &org, &w, &input).await?;
    Ok((StatusCode::CREATED, Json(run.json())))
}

async fn stress_live(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(stress::live_view(&s.records, &org, &w, &id).await?))
}

async fn stress_stop(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(stress::stop(&s.records, &org, &w, &id).await?.json()))
}

async fn stress_settings(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(json!(stress::settings(&s.records, &org, &w).await?)))
}

async fn stress_save(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<stress::Save>,
) -> Answer {
    let w = platform(&s, &h, &org).await?;
    Ok(Json(json!(
        stress::save(&s.records, &org, &w, &input).await?
    )))
}
