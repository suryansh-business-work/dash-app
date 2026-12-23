//! The routes of the people pages: who is here, one person, their profile and custom roles, changes of access with
//! their history, and members asking for portals. The work is in [`crate::people`].

use crate::people::{self, Ask, CHANGES, Caller, PROFILES, ProfileInput};
use crate::place;
use crate::routes::answer;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::Value;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/members", get(list))
        .route("/o/{org}/admin/members/{email}", get(detail))
        .route("/o/{org}/admin/members/{email}/profile", put(save_profile))
        .route("/o/{org}/admin/members/{email}/roles", put(save_roles))
        .route("/o/{org}/admin/members/{email}/places", put(save_places))
        .route("/o/{org}/admin/members/{email}/history", get(history))
        .route("/o/{org}/admin/member-changes", post(ask))
        .route("/o/{org}/admin/member-changes/{id}/cancel", post(cancel))
        .route("/o/{org}/admin/access-requests", post(ask_portals))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(people::list(&state.records, &org, &who).await?))
}

async fn detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        people::detail(&state.records, &org, &who, &email).await?,
    ))
}

async fn history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        people::history(&state.records, &org, &who, &email).await?,
    ))
}

async fn save_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<ProfileInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let view = people::save_profile(&state.records, &org, &who, &email, input).await?;
    Ok(Json(answer(&state.records, &org, PROFILES, view).await?))
}

#[derive(Deserialize)]
struct RolesInput {
    roles: Vec<String>,
    reason: String,
}

async fn save_roles(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<RolesInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let RolesInput { roles, reason } = input;
    let view = people::save_roles(&state.records, &org, &who, &email, &roles, &reason).await?;
    Ok(Json(answer(&state.records, &org, PROFILES, view).await?))
}

#[derive(Deserialize)]
struct PlacesInput {
    places: Vec<String>,
    reason: String,
}

async fn save_places(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<PlacesInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let PlacesInput { places, reason } = input;
    let view = place::save_scope(&state.records, &org, &who, &email, &places, &reason).await?;
    Ok(Json(answer(&state.records, &org, PROFILES, view).await?))
}

async fn ask(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Ask>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let view = people::ask(&state.records, &org, &who, &input, None).await?;
    Ok((
        StatusCode::CREATED,
        Json(answer(&state.records, &org, CHANGES, view).await?),
    ))
}

#[derive(Deserialize)]
struct Why {
    reason: String,
}

async fn cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Why>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let view = people::cancel(&state.records, &org, &who, &id, &input.reason).await?;
    Ok(Json(answer(&state.records, &org, CHANGES, view).await?))
}

#[derive(Deserialize)]
struct PortalsInput {
    portals: Vec<String>,
    reason: String,
}

async fn ask_portals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<PortalsInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let PortalsInput { portals, reason } = input;
    let view = people::ask_portals(&state.records, &org, &who, &portals, &reason).await?;
    Ok((
        StatusCode::CREATED,
        Json(answer(&state.records, &org, "approvals", view).await?),
    ))
}
