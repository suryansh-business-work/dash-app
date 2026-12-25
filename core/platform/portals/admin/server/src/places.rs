//! Finding a place for the pin of an address: the person types a few words, picks one of the places a provider names, and
//! the address form is filled with its lines and its pin. Admin keeps no provider key: both steps are asked of
//! Integrations (`places.search`, `places.details`) through the same line as Truecaller (`signup::LINE`), and what comes
//! back is cut down to the few fields an address has. Only a signed-in member may ask, and only a few times a minute.

use crate::people::Caller;
use crate::routes::one;
use crate::signup::LINE;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use serde::Deserialize;
use serde_json::{Value, json};

const ASKS: Limit = Limit::per_minute(20, 600);
/// Places shown for one search.
const MOST: usize = 8;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/places/search", post(search))
        .route("/o/{org}/admin/places/details", post(details))
}

#[derive(Deserialize)]
struct Words {
    #[serde(default)]
    q: String,
}

#[derive(Deserialize)]
struct Which {
    #[serde(default, rename = "placeId")]
    place_id: String,
}

fn text(v: &Value, key: &str, most: usize) -> String {
    v[key]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(most)
        .collect()
}

/// A number of the answer that is a real coordinate within `limit`.
fn coordinate(v: &Value, key: &str, limit: f64) -> Option<f64> {
    v[key]
        .as_f64()
        .filter(|n| n.is_finite() && n.abs() <= limit)
}

fn unreadable() -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "The places service sent an answer that cannot be read. Try again in a moment.",
    )
}

async fn gate(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<()> {
    Caller::signed_in(state, headers, org).await?;
    state
        .limiter
        .check("admin-places", client_ip(headers).as_deref(), org, ASKS)
}

async fn search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Words>,
) -> ApiResult<Json<Value>> {
    gate(&state, &headers, &org).await?;
    let q = input.q.trim();
    if !(3..=120).contains(&q.chars().count()) {
        return Err(one("q", "Write 3 to 120 letters of the place."));
    }
    let said = LINE
        .ask(
            &state.records,
            &org,
            "places.search",
            "",
            json!({ "q": q }),
            "admin@events",
        )
        .await?;
    let found = said["items"].as_array().ok_or_else(unreadable)?;
    let items: Vec<Value> = found
        .iter()
        .filter(|p| !text(p, "placeId", 200).is_empty() && !text(p, "name", 200).is_empty())
        .take(MOST)
        .map(|p| json!({ "placeId": text(p, "placeId", 200), "name": text(p, "name", 200), "line": text(p, "line", 300) }))
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn details(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Which>,
) -> ApiResult<Json<Value>> {
    gate(&state, &headers, &org).await?;
    let id = input.place_id.trim();
    if id.is_empty() || id.len() > 200 || id.contains(char::is_whitespace) {
        return Err(one("placeId", "This place id is not valid."));
    }
    let said = LINE
        .ask(
            &state.records,
            &org,
            "places.details",
            "",
            json!({ "placeId": id }),
            "admin@events",
        )
        .await?;
    let (Some(lat), Some(lng)) = (
        coordinate(&said, "lat", 90.0),
        coordinate(&said, "lng", 180.0),
    ) else {
        return Err(unreadable());
    };
    Ok(Json(json!({
        "placeId": id, "lat": lat, "lng": lng,
        "line1": text(&said, "line1", 200), "line2": text(&said, "line2", 200), "landmark": text(&said, "landmark", 160),
        "city": text(&said, "city", 120), "state": text(&said, "state", 120),
        "postalCode": text(&said, "postalCode", 12), "country": text(&said, "country", 80),
    })))
}
