//! The Client API under `/api/o/{org}/client/…` (behind the engine's write guard), plus the app sign-in handoff.

use crate::store::viewer;
use crate::{Client, ai, lists, razorpay, screens, signals, work};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use portal_engine::auth::{bearer, cookie};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// The scheme the DashApp Client app (Android and iOS) registers for its sign-in callback.
pub const APP_SCHEME: &str = "dashappclient";
const SSO_COOKIE: &str = "dashapp_sso";

pub fn router(ext: Arc<Client>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/client/ai", get(ai::page))
        .route("/o/{org}/client/nav", get(screens::nav))
        .route("/o/{org}/client/screens/{*route}", get(screens::screen))
        .route("/o/{org}/client/lists/{name}", get(lists::list))
        .route("/o/{org}/client/signals", get(poll))
        .route("/o/{org}/client/insights", get(insights))
        .route("/o/{org}/client/tickets", post(work::open_ticket))
        .route(
            "/o/{org}/client/tickets/{id}/messages",
            get(work::ticket_thread).post(work::post_message),
        )
        .route(
            "/o/{org}/client/tickets/{id}/status",
            post(work::ticket_status),
        )
        .route("/o/{org}/client/projects", post(work::create_project))
        .route("/o/{org}/client/projects/{id}", post(work::update_project))
        .route(
            "/o/{org}/client/projects/{id}/milestones",
            post(work::add_milestone),
        )
        .route(
            "/o/{org}/client/projects/{id}/updates",
            post(work::post_update),
        )
        .route(
            "/o/{org}/client/milestones/{id}/status",
            post(work::milestone_status),
        )
        .route("/o/{org}/client/invoices", post(work::create_invoice))
        .route(
            "/o/{org}/client/invoices/{id}/cancel",
            post(work::cancel_invoice),
        )
        .route(
            "/o/{org}/client/invoices/{id}/payments",
            post(work::submit_payment),
        )
        .route(
            "/o/{org}/client/payments/{id}/decision",
            post(work::decide_payment),
        )
        .route(
            "/o/{org}/client/invoices/{id}/razorpay",
            post(razorpay::pay),
        )
        .route("/client/razorpay/return", get(razorpay::back))
        .route("/client/app/handoff", get(handoff))
        .layer(Extension(ext))
}

/// Razorpay's webhook: no session, signed with the webhook secret.
pub fn public(ext: Arc<Client>) -> Router<AppState> {
    Router::new()
        .route("/client/razorpay/webhook", post(razorpay::webhook))
        .layer(Extension(ext))
}

/// `GET signals?after=<cursor>&wait=<seconds>`: the long poll every open screen listens on.
async fn poll(
    State(s): State<AppState>,
    Extension(c): Extension<Arc<Client>>,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    viewer(&s, &headers, &org).await?;
    let wait = q
        .get("wait")
        .and_then(|w| w.parse().ok())
        .unwrap_or(signals::MAX_WAIT_SECONDS);
    signals::poll(
        &c.hub,
        &s.records.db,
        &org,
        q.get("after").map(String::as_str),
        wait,
    )
    .await
    .map(Json)
    .map_err(|e| ApiError::internal(&e))
}

/// The sales and marketing figures as plain JSON, for MCP and other readers.
async fn insights(
    State(s): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    viewer(&s, &headers, &org).await?;
    let i = screens::load_insights(&s.records, &org).await?;
    let metrics = |list: &[crate::analytics::Metric]| -> Vec<Value> {
        list.iter()
            .map(|m| {
                json!({
                    "id": m.id, "label": m.label, "value": m.value, "display": m.display,
                    "benchmark": m.benchmark, "rating": m.rating.word(),
                })
            })
            .collect()
    };
    Ok(Json(json!({
        "windowDays": crate::analytics::WINDOW_DAYS,
        "sales": metrics(&i.sales),
        "marketing": metrics(&i.marketing),
        "wonByMonth": i.won_by_month.iter().map(|(m, v)| json!({ "month": m, "won": v })).collect::<Vec<_>>(),
    })))
}

fn valid_state(state: &str) -> bool {
    (8..=128).contains(&state.len())
        && state
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn redirect(to: &str) -> Response {
    match HeaderValue::from_str(to) {
        Ok(v) => (
            StatusCode::FOUND,
            [
                (header::LOCATION, v),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
        )
            .into_response(),
        Err(_) => ApiError::bad_request("Bad redirect.").into_response(),
    }
}

/// `GET /api/client/app/handoff?state=…`: the app opens this in the system browser. Signed out, it goes through
/// DashApp sign-in and comes back; signed in, it hands the session to the app through its own URL scheme, with the
/// app's one-time `state` so the app only accepts the answer to its own request.
async fn handoff(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let Some(state) = q.get("state").filter(|st| valid_state(st)) else {
        return ApiError::bad_request("Open this page from the DashApp Client app.")
            .into_response();
    };
    if s.auth.user(&headers).is_none() {
        let back = format!(
            "{}/api/client/app/handoff?state={state}",
            s.cfg.public_origin
        );
        let login = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("return", &back)
            .finish();
        return redirect(&format!("{}/sso?{login}", s.cfg.superadmin_url));
    }
    let Some(token) = cookie(&headers, SSO_COOKIE).or_else(|| bearer(&headers)) else {
        return ApiError::bad_request("Sign in again.").into_response();
    };
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("token", token)
        .append_pair("state", state)
        .finish();
    redirect(&format!("{APP_SCHEME}://signed-in?{query}"))
}

#[cfg(test)]
mod unit {
    use super::valid_state;

    #[test]
    fn the_app_state_is_a_plain_random_token() {
        assert!(valid_state("abcDEF123_-xyz"));
        assert!(!valid_state("short"));
        assert!(!valid_state("has space inside it"));
        assert!(!valid_state("evil&token=x12345"));
        assert!(!valid_state(&"a".repeat(129)));
    }
}
