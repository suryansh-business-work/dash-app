//! The Logs API (under /api/o/{org}). Every member of the portal may look: search, figures, how the alert rules stand.
//! Every member also sorts out errors: resolves, ignores, opens a bug. Only owners and admins delete, import, set what is
//! kept, make keys and send a test alert. DashApp's own errors are for platform admins.

use crate::alerts;
use crate::blocked;
use crate::figures::{self, Period};
use crate::find::{self, LOGS, Search, Wipe};
use crate::groups::{self, BugAsk, Decision, OWN, Wanted};
use crate::import;
use crate::intake::{self, NewKey};
use crate::monitor::Monitoring;
use crate::own;
use crate::settings::{self, Settings};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::Actor;
use portal_engine::records::Records;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/monitoring", get(monitoring))
        .route("/o/{org}/telemetry/import", post(import_logs))
        .route("/o/{org}/logs/{module}/search", post(search))
        .route("/o/{org}/logs/{module}/delete", post(wipe))
        .route(
            "/o/{org}/log-settings",
            get(read_settings).put(save_settings),
        )
        .route("/o/{org}/log-keys", get(list_keys).post(make_key))
        .route("/o/{org}/log-keys/{id}", delete(revoke_key))
        .route("/o/{org}/blocked-stats", get(blocked_stats))
        .route("/o/{org}/alerts/now", get(alerts_now))
        .route("/o/{org}/alerts/{id}/test", post(test_alert))
        .route("/o/{org}/error-groups", get(list_groups))
        .route(
            "/o/{org}/error-groups/{id}",
            get(one_group).put(decide_group),
        )
        .route("/o/{org}/error-groups/{id}/bug", post(group_bug))
        .route("/o/{org}/own-errors", get(list_own).post(own::report))
        .route("/o/{org}/own-errors/{id}", get(one_own).put(decide_own))
        .route("/o/{org}/own-errors/{id}/bug", post(own_bug))
}

/// The owner, admin or platform admin who is asking; a plain member is refused.
async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<User> {
    let (user, access) = state.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can do this.",
        ));
    }
    Ok(user)
}

async fn monitoring(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Query(period): Query<Period>,
) -> ApiResult<Json<Monitoring>> {
    state.org(&headers, &org).await?;
    Ok(Json(figures::read(&state.records, &org, &period).await?))
}

async fn search(
    State(state): State<AppState>,
    Path((org, module)): Path<(String, String)>,
    headers: HeaderMap,
    Json(s): Json<Search>,
) -> Answer {
    state.org(&headers, &org).await?;
    Ok(Json(find::search(&state.records, &org, &module, &s).await?))
}

async fn wipe(
    State(state): State<AppState>,
    Path((org, module)): Path<(String, String)>,
    headers: HeaderMap,
    Json(w): Json<Wipe>,
) -> Answer {
    let user = manager(&state, &headers, &org).await?;
    let why = "Deleted in the portal";
    let deleted = find::wipe(&state.records, &org, &module, &w, &user.email, why).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

async fn read_settings(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Settings>> {
    state.org(&headers, &org).await?;
    Ok(Json(settings::read(&state.records, &org).await?))
}

async fn save_settings(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(s): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    let user = manager(&state, &headers, &org).await?;
    settings::save(&state.records, &org, &s, &user.email).await?;
    Ok(Json(s))
}

async fn list_keys(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Answer {
    manager(&state, &headers, &org).await?;
    let items = intake::list_keys(&state.records, &org).await?;
    Ok(Json(json!({ "items": items })))
}

async fn make_key(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(new): Json<NewKey>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = manager(&state, &headers, &org).await?;
    let made = intake::make_key(&state.records, &org, &new, &user.email).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn revoke_key(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer {
    let user = manager(&state, &headers, &org).await?;
    let done = intake::revoke_key(&state.records, &org, &id, &user.email).await?;
    Ok(Json(done))
}

async fn alerts_now(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Answer {
    state.org(&headers, &org).await?;
    let items = alerts::now(&state.records, &org).await?;
    Ok(Json(json!({ "items": items })))
}

async fn test_alert(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer {
    manager(&state, &headers, &org).await?;
    Ok(Json(alerts::test(&state.records, &org, &id).await?))
}

async fn list_groups(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Query(w): Query<Wanted>,
) -> Answer {
    state.org(&headers, &org).await?;
    Ok(Json(groups::list(&state.records, &org, &w).await?))
}

async fn one_group(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer {
    state.org(&headers, &org).await?;
    Ok(Json(groups::detail(&state.records, &org, &id).await?))
}

async fn decide_group(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(d): Json<Decision>,
) -> Answer {
    let (user, _) = state.org(&headers, &org).await?;
    let done = groups::decide(&state.records, &org, &id, &d, &user.email).await?;
    Ok(Json(done))
}

async fn group_bug(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(ask): Json<BugAsk>,
) -> Answer {
    let (user, _) = state.org(&headers, &org).await?;
    let done = groups::ask_for_bug(&state.records, (&org, &org), &id, &ask, &user.email).await?;
    Ok(Json(done))
}

async fn blocked_stats(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Answer {
    state.org(&headers, &org).await?;
    Ok(Json(blocked::stats(&state.records, &org).await?))
}

async fn list_own(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Query(w): Query<Wanted>,
) -> Answer {
    own::admin(&state, &headers, &org).await?;
    Ok(Json(groups::list(&state.records, OWN, &w).await?))
}

async fn one_own(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer {
    own::admin(&state, &headers, &org).await?;
    Ok(Json(groups::detail(&state.records, OWN, &id).await?))
}

async fn decide_own(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(d): Json<Decision>,
) -> Answer {
    let by = own::admin(&state, &headers, &org).await?;
    let done = groups::decide(&state.records, OWN, &id, &d, &by).await?;
    Ok(Json(done))
}

/// The bug goes to the Tests portal of the organization the admin has open.
async fn own_bug(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(ask): Json<BugAsk>,
) -> Answer {
    let by = own::admin(&state, &headers, &org).await?;
    let done = groups::ask_for_bug(&state.records, (OWN, &org), &id, &ask, &by).await?;
    Ok(Json(done))
}

async fn import_logs(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(file): Json<Value>,
) -> Answer {
    let user = manager(&state, &headers, &org).await?;
    take_in(&state.records, &org, &user.email, &file)
        .await
        .map(Json)
}

/// Adds the logs of an exported file; one that is here already is skipped.
pub(crate) async fn take_in(
    records: &Records,
    org: &str,
    by: &str,
    file: &Value,
) -> ApiResult<Value> {
    let logs =
        import::parse(file).map_err(|m| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, m))?;
    let actor = Actor::person(by);
    let (mut created, mut skipped) = (0_u64, 0_u64);
    for values in logs {
        if let Some(id) = values.get("logId").and_then(Value::as_str) {
            let known = records
                .coll(LOGS)
                .count_documents(doc! { "orgId": org, "values.logId": id })
                .await?;
            if known > 0 {
                skipped += 1;
                continue;
            }
        }
        records.create(org, LOGS, &values, None, &actor).await?;
        created += 1;
    }
    Ok(json!({ "created": created, "skipped": skipped }))
}
