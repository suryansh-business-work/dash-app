//! The team's own routes: the gigs, the freelancer directory, contacts and the settings.

use super::{board, people, posts, reveal, setup};
use crate::routes::{can_manage, member};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Map, Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/gigs", get(list).post(create))
        .route("/o/{org}/gigs/{id}", put(update).delete(remove))
        .route("/o/{org}/gigs/{id}/status", post(status))
        .route("/o/{org}/gigs/{id}/interests", get(interests))
        .route("/o/{org}/gig-setup", get(read_setup).put(save_setup))
        .route("/o/{org}/freelancers", get(freelancers))
        .route("/o/{org}/freelancers/{id}", delete(forget))
        .route("/o/{org}/freelancers/{id}/block", post(block))
        .route("/o/{org}/gig-contacts", get(log).post(show_contact))
}

/// Who asks: their email and whether they run the organization.
async fn who(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<(String, bool)> {
    let (user, access) = member(state, headers, org).await?;
    let manages = can_manage(&user, &access);
    Ok((user.email, manages))
}

async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<()> {
    if who(state, headers, org).await?.1 {
        return Ok(());
    }
    let no = "Only the organization's owners and admins can do this.";
    Err(ApiError::forbidden(no))
}

fn ok() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let (_, manages) = who(&state, &headers, &org).await?;
    let mut out = posts::list(&state.records, &org).await?;
    let s = setup::load(&state.records, &org).await?;
    out["canReveal"] = json!(s.may_reveal(manages));
    out["setup"] = s.json();
    out["boardUrl"] = json!(board::page_url(&org));
    Ok(Json(out))
}

#[derive(Deserialize)]
struct Body {
    values: Map<String, Value>,
    #[serde(default)]
    version: Option<i64>,
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Body>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = who(&state, &headers, &org).await?;
    let made = posts::save(&state.records, &org, None, &b.values, None, &email).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Body>,
) -> Answer {
    let (email, _) = who(&state, &headers, &org).await?;
    let saved = posts::save(
        &state.records,
        &org,
        Some(&id),
        &b.values,
        b.version,
        &email,
    );
    Ok(Json(saved.await?))
}

async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let (email, _) = who(&state, &headers, &org).await?;
    posts::delete(&state.records, &org, &id, &email).await?;
    Ok(ok())
}

#[derive(Deserialize)]
struct StatusBody {
    status: String,
    #[serde(default)]
    note: String,
}

async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<StatusBody>,
) -> Answer {
    let (email, _) = who(&state, &headers, &org).await?;
    let moved = posts::set_status(&state.records, &org, &id, &b.status, &b.note, &email);
    Ok(Json(moved.await?))
}

async fn interests(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    who(&state, &headers, &org).await?;
    posts::live(&state.records, &org, &id).await?;
    let items = people::interested(&state.records, &org, &id).await?;
    Ok(Json(json!({ "items": items })))
}

async fn read_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let (_, manages) = who(&state, &headers, &org).await?;
    let setup = setup::load(&state.records, &org).await?.json();
    Ok(Json(
        json!({ "setup": setup, "canEdit": manages, "boardUrl": board::page_url(&org) }),
    ))
}

async fn save_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Body>,
) -> Answer {
    manager(&state, &headers, &org).await?;
    let saved = setup::save(&state.records, &org, &b.values, b.version).await?;
    Ok(Json(json!({ "setup": saved.json() })))
}

async fn freelancers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<people::Wanted>,
) -> Answer {
    let (_, manages) = who(&state, &headers, &org).await?;
    let mut out = people::directory(&state.records, &org, &q).await?;
    let s = setup::load(&state.records, &org).await?;
    out["canReveal"] = json!(s.may_reveal(manages));
    out["canManage"] = json!(manages);
    out["categories"] = json!(s.categories);
    Ok(Json(out))
}

async fn forget(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    manager(&state, &headers, &org).await?;
    people::forget(&state.records, &org, &id).await?;
    Ok(ok())
}

#[derive(Deserialize)]
struct BlockBody {
    blocked: bool,
}

async fn block(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<BlockBody>,
) -> Answer {
    manager(&state, &headers, &org).await?;
    people::block(&state.records, &org, &id, b.blocked).await?;
    Ok(ok())
}

#[derive(Deserialize)]
struct ContactBody {
    #[serde(flatten)]
    whose: reveal::Whose,
    #[serde(default)]
    reason: String,
}

async fn show_contact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ContactBody>,
) -> Answer {
    let (email, manages) = who(&state, &headers, &org).await?;
    let seen = reveal::by_staff(&state.records, &org, &email, manages, &b.whose, &b.reason);
    Ok(Json(seen.await?))
}

async fn log(State(state): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    manager(&state, &headers, &org).await?;
    Ok(Json(reveal::log(&state.records, &org).await?))
}
