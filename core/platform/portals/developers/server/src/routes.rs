//! The portal's own routes (under /api), for people who are signed in. Reading health and figures is for everyone who
//! may open the portal; keys, clients, webhooks and tests are for the organization's owners and admins.

use crate::clients::{self, ClientBody};
use crate::common::{CLIENTS, HOOKS, KEYS, manager, today};
use crate::hooks::{self, Change};
use crate::issue::{self, KeyBody};
use crate::records::Access;
use crate::{Developers, catalogue, deliveries, health, stats};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

type Answer = ApiResult<Json<Value>>;
type Made = ApiResult<(StatusCode, Json<Value>)>;
type Of = Path<(String, String)>;

pub fn router(ext: Arc<Developers>) -> Router<AppState> {
    let (one, two, three, four) = (ext.clone(), ext.clone(), ext.clone(), ext);
    Router::new()
        .route("/o/{org}/keys", post(create_key))
        .route("/o/{org}/keys/{id}/records", put(key_access))
        .route("/o/{org}/keys/{id}/rotate", post(rotate_key))
        .route("/o/{org}/keys/{id}/revoke", post(revoke_key))
        .route("/o/{org}/clients", post(create_client))
        .route("/o/{org}/clients/{id}", put(change_client))
        .route("/o/{org}/clients/{id}/status", post(client_status))
        .route("/o/{org}/webhooks", post(create_hook))
        .route(
            "/o/{org}/webhooks/{id}",
            put(change_hook).delete(remove_hook),
        )
        .route("/o/{org}/webhooks/{id}/secret", post(new_secret))
        .route(
            "/o/{org}/webhooks/{id}/test",
            post(move |s, p, h| test_hook(one, s, p, h)),
        )
        .route("/o/{org}/deliveries/{id}/retry", post(retry))
        .route("/o/{org}/requests/stats", get(request_stats))
        .route("/o/{org}/api/catalogue", get(reference))
        .route(
            "/o/{org}/api/test",
            post(move |s, p, h, b| test_endpoint(two, s, p, h, b)),
        )
        .route(
            "/o/{org}/api/test-all",
            post(move |s, p, h| test_all(three, s, p, h)),
        )
        .route("/o/{org}/health", get(overview))
        .route(
            "/o/{org}/health/checks",
            post(move |s, p, h| run_checks(four, s, p, h)),
        )
}

/// The organization's manager behind a request, as the one who writes.
async fn who(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Actor> {
    let (user, _) = manager(state, headers, org).await?;
    Ok(Actor::person(&user.email))
}

async fn with_refs(
    state: &AppState,
    org: &str,
    module: &str,
    record: RecordView,
) -> ApiResult<Value> {
    let module = state.records.module(module)?;
    let mut list = [record];
    state.records.with_refs(org, module, &mut list).await?;
    Ok(list[0].json())
}

// ---- Keys ----

async fn create_key(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<KeyBody>,
) -> Made {
    let actor = who(&state, &headers, &org).await?;
    let (record, secret) = issue::create(&state.records, &org, &body, &actor).await?;
    let key = with_refs(&state, &org, KEYS, record).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "key": key, "secret": secret })),
    ))
}

#[derive(Deserialize)]
struct AccessBody {
    records: Access,
    version: i64,
}

async fn key_access(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
    Json(body): Json<AccessBody>,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let (records, access) = (&state.records, &body.records);
    let saved = issue::set_access(records, &org, &id, access, body.version, &actor).await?;
    Ok(Json(
        json!({ "key": with_refs(&state, &org, KEYS, saved).await? }),
    ))
}

async fn revoke_key(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let revoked = issue::revoke(&state.records, &org, &id, &actor).await?;
    Ok(Json(
        json!({ "key": with_refs(&state, &org, KEYS, revoked).await? }),
    ))
}

async fn rotate_key(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let (fresh, secret, previous) = issue::rotate(&state.records, &org, &id, &actor).await?;
    Ok(Json(json!({
        "key": with_refs(&state, &org, KEYS, fresh).await?, "secret": secret,
        "previous": with_refs(&state, &org, KEYS, previous).await?,
    })))
}

// ---- Clients ----

async fn create_client(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ClientBody>,
) -> Made {
    let actor = who(&state, &headers, &org).await?;
    let (client, key, secret) = clients::create(&state.records, &org, &body, &actor).await?;
    let client = with_refs(&state, &org, CLIENTS, client).await?;
    let key = with_refs(&state, &org, KEYS, key).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "client": client, "key": key, "secret": secret })),
    ))
}

async fn change_client(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
    Json(body): Json<ClientBody>,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let saved = clients::change(&state.records, &org, &id, &body, &actor).await?;
    Ok(Json(
        json!({ "client": with_refs(&state, &org, CLIENTS, saved).await? }),
    ))
}

#[derive(Deserialize)]
struct StatusBody {
    status: String,
}

async fn client_status(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
    Json(body): Json<StatusBody>,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let saved = clients::set_status(&state.records, &org, &id, &body.status, &actor).await?;
    Ok(Json(
        json!({ "client": with_refs(&state, &org, CLIENTS, saved).await? }),
    ))
}

// ---- Webhooks ----

async fn create_hook(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Change>,
) -> Made {
    let actor = who(&state, &headers, &org).await?;
    let (hook, secret) = hooks::create(&state.records, &org, &body, &actor).await?;
    let hook = with_refs(&state, &org, HOOKS, hook).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "webhook": hook, "secret": secret })),
    ))
}

async fn change_hook(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
    Json(body): Json<Change>,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let saved = hooks::change(&state.records, &org, &id, &body, &actor).await?;
    Ok(Json(
        json!({ "webhook": with_refs(&state, &org, HOOKS, saved).await? }),
    ))
}

async fn remove_hook(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let actor = who(&state, &headers, &org).await?;
    hooks::remove(&state.records, &org, &id, &actor).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn new_secret(
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let (hook, secret) = hooks::new_secret(&state.records, &org, &id, &actor).await?;
    let hook = with_refs(&state, &org, HOOKS, hook).await?;
    Ok(Json(json!({ "webhook": hook, "secret": secret })))
}

async fn test_hook(
    ext: Arc<Developers>,
    State(state): State<AppState>,
    Path((org, id)): Of,
    headers: HeaderMap,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let done = deliveries::test(&state.records, &ext.net, &org, &id, &actor.email).await?;
    Ok(Json(done))
}

async fn retry(State(state): State<AppState>, Path((org, id)): Of, headers: HeaderMap) -> Answer {
    who(&state, &headers, &org).await?;
    Ok(Json(deliveries::retry(&state.records, &org, &id).await?))
}

// ---- Docs, tests, health ----

/// The docs page: everything the API can do, from the same table the router uses.
async fn reference(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Answer {
    state.org(&headers, &org).await?;
    let book = state.records.definitions();
    let model: Vec<Value> = book
        .portals
        .iter()
        .filter_map(|p| {
            let modules = catalogue::modules(&book, &p.id)?;
            Some(json!({ "id": p.id, "name": p.name, "modules": modules }))
        })
        .collect();
    Ok(Json(json!({
        "origin": state.cfg.public_origin, "base": catalogue::BASE, "header": crate::keys::HEADER,
        "endpoints": catalogue::reference(), "scopes": catalogue::scopes(),
        "recordScopes": catalogue::record_scopes(), "errors": catalogue::errors(),
        "events": catalogue::events(&book), "model": model,
    })))
}

#[derive(Deserialize)]
struct TestBody {
    id: String,
    #[serde(default)]
    params: HashMap<String, String>,
}

async fn test_endpoint(
    ext: Arc<Developers>,
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<TestBody>,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let e = catalogue::by_id(&body.id)
        .ok_or_else(|| ApiError::not_found("There is no endpoint like that."))?;
    let (records, net) = (&state.records, &ext.net);
    let done = health::run_endpoint(records, net, &org, &actor.email, e, &body.params).await?;
    Ok(Json(done))
}

async fn test_all(
    ext: Arc<Developers>,
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Answer {
    let actor = who(&state, &headers, &org).await?;
    let done = health::run_safe(&state.records, &ext.net, &org, &actor.email).await?;
    Ok(Json(done))
}

async fn overview(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Answer {
    state.org(&headers, &org).await?;
    Ok(Json(health::overview(&state.records, &org).await?))
}

async fn run_checks(
    ext: Arc<Developers>,
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Answer {
    who(&state, &headers, &org).await?;
    let origin = &state.cfg.public_origin;
    let done = health::checks(&state.records, &ext.net, &org, origin).await?;
    Ok(Json(done))
}

async fn request_stats(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<stats::Stats>> {
    state.org(&headers, &org).await?;
    let days = q.get("days").and_then(|d| d.parse().ok()).unwrap_or(7);
    let stats = stats::of(&state.records, &org, &today(), days).await?;
    Ok(Json(stats))
}
