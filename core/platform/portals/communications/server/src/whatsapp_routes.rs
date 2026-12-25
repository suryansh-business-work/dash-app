//! The routes over the WhatsApp connections, the templates sent to WhatsApp for approval and the scenarios. Everyone
//! with access to the organization may look; what asks a provider or changes something needs an owner or admin.

use crate::desk::{Answer, manager};
use crate::routes::viewer;
use crate::scenarios::{self, Scenario};
use crate::{ready, whatsapp};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::Actor;
use serde::Deserialize;
use serde_json::Value;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/whatsapp/accounts", get(accounts))
        .route("/o/{org}/whatsapp/accounts/{id}/{action}", post(account))
        .route("/o/{org}/whatsapp/templates/{id}/submit", post(submit))
        .route("/o/{org}/whatsapp/catalogue/{id}", delete(take_away))
        .route("/o/{org}/whatsapp/scenarios", get(list).post(create))
        .route("/o/{org}/whatsapp/scenarios/preview", post(preview))
        .route("/o/{org}/whatsapp/scenarios/ready", post(set_up))
        .route("/o/{org}/whatsapp/scenarios/picture", put(picture))
        .route(
            "/o/{org}/whatsapp/scenarios/{id}",
            put(change).delete(remove),
        )
}

type One = Path<(String, String)>;

async fn accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let actor = Actor::person(&viewer(&state, &headers, &org).await?);
    Ok(Json(
        whatsapp::accounts(&state.records, &org, &actor).await?,
    ))
}

async fn account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        whatsapp::account(&state.records, &org, &id, &action, &actor).await?,
    ))
}

#[derive(Deserialize)]
struct Through {
    connection: String,
}

async fn submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): One,
    Json(b): Json<Through>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    let sent = whatsapp::submit(&state.records, &org, &id, &b.connection, &actor).await?;
    Ok(Json(sent.json()))
}

async fn take_away(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): One,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        whatsapp::take_away(&state.records, &org, &id, &actor).await?,
    ))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(scenarios::list(&state.records, &org).await?))
}

async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Scenario>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(scenarios::preview(&state.records, &org, &s).await?))
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Scenario>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = manager(&state, &headers, &org).await?;
    let all = scenarios::save(&state.records, &org, None, &s, &actor).await?;
    Ok((StatusCode::CREATED, Json(all)))
}

#[derive(Deserialize)]
struct Ready {
    event: String,
    connection: String,
}

async fn set_up(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Ready>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        ready::set_up(&state.records, &org, &b.event, &b.connection, &actor).await?,
    ))
}

#[derive(Deserialize)]
struct Picture {
    picture: String,
}

async fn picture(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Picture>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        ready::set_picture(&state.records, &org, &b.picture, &actor).await?,
    ))
}

#[derive(Deserialize)]
struct Changed {
    version: i64,
    scenario: Scenario,
}

async fn change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): One,
    Json(b): Json<Changed>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    let which = Some((id.as_str(), Some(b.version)));
    let all = scenarios::save(&state.records, &org, which, &b.scenario, &actor).await?;
    Ok(Json(all))
}

async fn remove(State(state): State<AppState>, headers: HeaderMap, Path((org, id)): One) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        scenarios::delete(&state.records, &org, &id, &actor).await?,
    ))
}
