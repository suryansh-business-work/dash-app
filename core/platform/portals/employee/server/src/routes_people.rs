//! The routes of goals, reviews, trainings, records, attendance, checklists, announcements, requests and a manager's
//! team (see `routes.rs`): each acts for the signed-in person.

use crate::Employee;
use crate::routes::{Answer, viewer, who};
use crate::rules::TeamDecision;
use crate::store::view;
use crate::{
    attendance, checklists, expenses, growth, news, notices, papers, people, requests, team,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/me/about", put(about))
        .route("/o/{org}/me/directory", get(directory))
        .route("/o/{org}/me/people/{email}/photo", get(photo))
        .route("/o/{org}/me/notices/settings", get(choices).put(choose))
        .route("/o/{org}/me/goals/{id}/progress", post(goal))
        .route("/o/{org}/me/reviews/{id}/self", post(own_review))
        .route("/o/{org}/me/trainings/{id}/status", post(training))
        .route("/o/{org}/me/documents/{id}/file", get(file))
        .route("/o/{org}/me/attendance", get(month).post(mark))
        .route("/o/{org}/me/checklists", get(lists))
        .route("/o/{org}/me/checklists/{id}/steps/{key}", post(tick))
        .route("/o/{org}/me/announcements", get(announcements))
        .route("/o/{org}/me/requests/{id}/withdraw", post(take_back))
        .route("/o/{org}/me/team/overview", get(overview))
        .route("/o/{org}/me/team/goals/{id}/note", post(goal_note))
        .route("/o/{org}/me/team/reviews/{id}", post(review))
        .route("/o/{org}/me/team/requests/{id}/decision", post(decide))
        .route(
            "/o/{org}/me/team/expenses/{id}/decision",
            post(decide_claim),
        )
        .route("/o/{org}/me/team/expenses/{id}/bill", get(claim_bill))
        .route("/o/{org}/me/delegations", get(hand_overs).post(hand_over))
        .route("/o/{org}/me/delegations/{id}/end", post(end))
}

type Ids = Path<(String, String)>;

async fn about(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<people::AboutInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let work = people::save_about(&who(&s, &org, &email), &input).await?;
    Ok(Json(json!({ "work": work })))
}

async fn directory(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    people::directory(&who(&s, &org, &email)).await.map(Json)
}

async fn photo(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, of)): Ids,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    people::photo(&who(&s, &org, &email), &of).await
}

async fn choices(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    notices::choices(&who(&s, &org, &email)).await.map(Json)
}

async fn choose(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<notices::ChoicesInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    notices::choose(&who(&s, &org, &email), &input)
        .await
        .map(Json)
}

async fn goal(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<growth::GoalInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let g = growth::report_goal(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "goal": view(&g) })))
}

async fn own_review(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<growth::SelfInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let r = growth::self_assess(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "review": view(&r) })))
}

async fn training(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<growth::TrainingInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let t = growth::report_training(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "training": view(&t) })))
}

async fn file(
    State(s): State<AppState>,
    Extension(ext): Extension<Arc<Employee>>,
    headers: HeaderMap,
    Path((org, id)): Ids,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    let there = papers::link(&who(&s, &org, &email), &ext, &id).await?;
    Ok(Redirect::to(&there).into_response())
}

#[derive(Deserialize)]
struct MonthQuery {
    month: Option<String>,
}

async fn month(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<MonthQuery>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    attendance::month(&who(&s, &org, &email), q.month)
        .await
        .map(Json)
}

async fn mark(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<attendance::MarkInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let m = attendance::mark(&who(&s, &org, &email), &input).await?;
    Ok(Json(json!({ "mark": view(&m) })))
}

async fn lists(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    checklists::page(&who(&s, &org, &email)).await.map(Json)
}

async fn tick(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id, key)): Path<(String, String, String)>,
    Json(input): Json<checklists::TickInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let me = who(&s, &org, &email);
    checklists::tick(&me, &id, &key, &input).await?;
    checklists::page(&me).await.map(Json)
}

async fn announcements(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    news::page(&who(&s, &org, &email)).await.map(Json)
}

async fn take_back(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): Ids) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let r = requests::withdraw(&who(&s, &org, &email), &id).await?;
    Ok(Json(json!({ "request": view(&r) })))
}

async fn overview(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    team::overview(&who(&s, &org, &email)).await.map(Json)
}

async fn goal_note(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<growth::NoteInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let g = growth::note_goal(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "goal": view(&g) })))
}

async fn review(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<growth::ManagerInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let r = growth::manager_assess(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "review": view(&r) })))
}

async fn decide(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<TeamDecision>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let r = requests::decide(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "request": view(&r) })))
}

async fn decide_claim(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
    Json(input): Json<TeamDecision>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let c = expenses::decide(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "claim": view(&c) })))
}

async fn claim_bill(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Ids,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    expenses::bill(&who(&s, &org, &email), &id).await
}

async fn hand_overs(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    team::hand_overs(&who(&s, &org, &email)).await.map(Json)
}

async fn hand_over(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<team::HandOver>,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    let made = team::hand_over(&who(&s, &org, &email), &input).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "handOver": view(&made) })),
    )
        .into_response())
}

async fn end(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): Ids) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let d = team::take_back(&who(&s, &org, &email), &id).await?;
    Ok(Json(json!({ "handOver": view(&d) })))
}
