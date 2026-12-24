//! The routes of help tickets, policies and papers to sign, and tracked hours (see `routes.rs`): each acts for the
//! signed-in person.

use crate::routes::{Answer, viewer, who};
use crate::store::view;
use crate::{meetings, policies, signing, tickets, tracked};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::json;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/me/tickets", get(all).post(ask))
        .route("/o/{org}/me/tickets/{id}", get(one))
        .route("/o/{org}/me/tickets/{id}/replies", post(reply))
        .route("/o/{org}/me/tickets/{id}/status", post(status))
        .route("/o/{org}/me/tickets/{id}/handler", post(assign))
        .route("/o/{org}/me/tickets/{id}/escalate", post(escalate))
        .route("/o/{org}/me/tickets/{id}/files/{file}", get(file))
        .route("/o/{org}/me/policies", get(papers))
        .route("/o/{org}/me/policies/{id}", get(policy))
        .route("/o/{org}/me/policies/{id}/accept", post(accept))
        .route("/o/{org}/me/papers/{id}", get(paper))
        .route("/o/{org}/me/papers/{id}/sign", post(sign))
        .route("/o/{org}/me/papers/{id}/decline", post(decline))
        .route("/o/{org}/me/tracked", get(hours))
        .route(
            "/o/{org}/me/meetings",
            get(meeting_list).post(send_note_taker),
        )
        .route("/o/{org}/me/meetings/{id}", get(meeting))
        .route("/o/{org}/me/meetings/{id}/items/{index}", post(tick_item))
}

type Ids = Path<(String, String)>;

async fn all(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    tickets::list(&who(&s, &org, &email)).await.map(Json)
}

async fn ask(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<tickets::TicketInput>,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    let made = tickets::ask(&who(&s, &org, &email), &input).await?;
    Ok((StatusCode::CREATED, Json(json!({ "ticket": view(&made) }))).into_response())
}

async fn one(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): Ids) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    tickets::page(&who(&s, &org, &email), &id).await.map(Json)
}

async fn reply(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<tickets::ReplyInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let t = tickets::reply(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "ticket": view(&t) })))
}

async fn status(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<tickets::StatusInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let t = tickets::set_status(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "ticket": view(&t) })))
}

async fn assign(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<tickets::AssignInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let t = tickets::assign(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "ticket": view(&t) })))
}

async fn escalate(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<tickets::EscalateInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let t = tickets::escalate(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "ticket": view(&t) })))
}

async fn file(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id, file)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    tickets::file(&who(&s, &org, &email), &id, &file).await
}

async fn papers(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    policies::page(&who(&s, &org, &email)).await.map(Json)
}

async fn policy(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): Ids) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    policies::read(&who(&s, &org, &email), &id).await.map(Json)
}

async fn accept(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<policies::AcceptInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    policies::accept(&who(&s, &org, &email), &id, &input)
        .await
        .map(Json)
}

async fn paper(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): Ids) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    signing::read(&who(&s, &org, &email), &id).await.map(Json)
}

async fn sign(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<signing::SignInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let me = who(&s, &org, &email);
    signing::sign(&me, &id, &input).await.map(Json)
}

async fn decline(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<signing::DeclineInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let me = who(&s, &org, &email);
    signing::decline(&me, &id, &input).await.map(Json)
}

#[derive(Deserialize)]
struct MonthQuery {
    month: Option<String>,
}

async fn hours(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<MonthQuery>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    tracked::month(&who(&s, &org, &email), q.month)
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct KindQuery {
    kind: Option<String>,
}

async fn meeting_list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<KindQuery>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    meetings::list(&who(&s, &org, &email), q.kind.as_deref())
        .await
        .map(Json)
}

async fn send_note_taker(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<meetings::SendInput>,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    let sent = meetings::send(&who(&s, &org, &email), &input).await?;
    Ok((StatusCode::CREATED, Json(json!({ "request": sent }))).into_response())
}

async fn meeting(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): Ids) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    meetings::page(&who(&s, &org, &email), &id).await.map(Json)
}

#[derive(Deserialize)]
struct TickInput {
    done: bool,
}

async fn tick_item(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id, index)): Path<(String, String, usize)>,
    Json(input): Json<TickInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let me = who(&s, &org, &email);
    meetings::tick(&me, &id, index, input.done).await.map(Json)
}
