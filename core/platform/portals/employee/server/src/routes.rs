//! The Employee API (under /api, behind the engine's write guard): every route acts for the signed-in person, found
//! by their email, never by an id the page sends. The MCP tools (`mcp.rs`) run the same functions.

use crate::Employee;
use crate::rules::{BankInput, ContactInput, LeaveInput, TargetInput, TeamDecision, text};
use crate::store::{Me, view, views};
use crate::{bank, expenses, home, leave, notices, pay, targets};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub type Answer = ApiResult<Json<Value>>;

/// The routes; the bank change seals its account number with the extension's key.
pub fn router(ext: Arc<Employee>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/me", get(me))
        .route("/o/{org}/me/home", get(my_home))
        .route("/o/{org}/me/contact", put(contact))
        .route("/o/{org}/me/pay", get(my_pay))
        .route("/o/{org}/me/payslips/{id}/pdf", get(payslip_pdf))
        .route("/o/{org}/me/notices", get(my_notices))
        .route("/o/{org}/me/notices/read", post(read_all))
        .route("/o/{org}/me/notices/{id}/read", post(read_one))
        .route("/o/{org}/me/leave/preview", post(preview))
        .route("/o/{org}/me/leave", post(apply))
        .route("/o/{org}/me/leave/{id}/cancel", post(cancel))
        .route("/o/{org}/me/records/{module}", get(mine))
        .route("/o/{org}/me/team", get(team))
        .route("/o/{org}/me/team/leave/{id}/decision", post(decide))
        .route("/o/{org}/me/calendar", get(calendar))
        .route("/o/{org}/me/targets/{id}/submit", post(submit_target))
        .route("/o/{org}/me/bank-changes", post(bank_change))
        .route(
            "/o/{org}/me/bank-changes/{id}/withdraw",
            post(withdraw_bank),
        )
        .route(
            "/o/{org}/me/expense-claims/{id}/withdraw",
            post(withdraw_claim),
        )
        .merge(crate::routes_people::router())
        .merge(crate::routes_desk::router())
        .merge(crate::screens::router())
        .merge(crate::bell::routes())
        .layer(Extension(ext))
}

/// The signed-in person's email, once they are a member of the organization.
pub async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = state.org(headers, org).await?;
    Ok(user.email)
}

pub fn who<'a>(state: &'a AppState, org: &'a str, email: &'a str) -> Me<'a> {
    Me {
        records: &state.records,
        org,
        email,
    }
}

async fn me(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    Ok(Json(home::me(&who(&s, &org, &email)).await?))
}

async fn my_home(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    Ok(Json(home::home(&who(&s, &org, &email)).await?))
}

async fn contact(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ContactInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let profile = home::save_contact(&who(&s, &org, &email), &input).await?;
    Ok(Json(json!({ "profile": profile })))
}

async fn my_pay(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    Ok(Json(pay::structure(&who(&s, &org, &email)).await?))
}

async fn payslip_pdf(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    pay::slip_pdf(&who(&s, &org, &email), &id).await
}

async fn my_notices(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let (items, unread) = notices::list(&who(&s, &org, &email)).await?;
    Ok(Json(json!({ "items": views(&items), "unread": unread })))
}

async fn read_all(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let unread = notices::mark_read(&who(&s, &org, &email), None).await?;
    Ok(Json(json!({ "unread": unread })))
}

async fn read_one(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let unread = notices::mark_read(&who(&s, &org, &email), Some(&id)).await?;
    Ok(Json(json!({ "unread": unread })))
}

async fn preview(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<LeaveInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    Ok(Json(leave::preview(&who(&s, &org, &email), &input).await?))
}

async fn apply(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<LeaveInput>,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    let made = leave::apply(&who(&s, &org, &email), &input).await?;
    Ok((StatusCode::CREATED, Json(json!({ "request": view(&made) }))).into_response())
}

async fn cancel(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let r = leave::cancel(&who(&s, &org, &email), &id).await?;
    Ok(Json(json!({ "request": view(&r) })))
}

/// The viewer's own records of a module with an owner field, in the module's default order. Members get the same
/// from the module API; owners and admins, who see everyone's there, need this for their own page.
async fn mine(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let items = who(&s, &org, &email).mine(&module).await?;
    Ok(Json(json!({ "items": views(&items) })))
}

pub fn person(p: &RecordView) -> Value {
    json!({
        "name": text(&p.values, "name"),
        "email": text(&p.values, "email"),
        "jobTitle": text(&p.values, "jobTitle"),
    })
}

async fn team(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let (members, leave) = leave::team(&who(&s, &org, &email)).await?;
    Ok(Json(json!({
        "members": members.iter().map(person).collect::<Vec<_>>(),
        "leave": views(&leave),
    })))
}

async fn decide(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<TeamDecision>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let r = leave::decide(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "request": view(&r) })))
}

#[derive(Deserialize)]
struct MonthQuery {
    month: Option<String>,
}

async fn calendar(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<MonthQuery>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    Ok(Json(home::calendar(&who(&s, &org, &email), q.month).await?))
}

async fn submit_target(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<TargetInput>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let t = targets::submit(&who(&s, &org, &email), &id, &input).await?;
    Ok(Json(json!({ "target": view(&t) })))
}

async fn bank_change(
    State(s): State<AppState>,
    Extension(ext): Extension<Arc<Employee>>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<BankInput>,
) -> ApiResult<Response> {
    let email = viewer(&s, &headers, &org).await?;
    let made = bank::ask(&who(&s, &org, &email), &ext, &input).await?;
    Ok((StatusCode::CREATED, Json(json!({ "change": view(&made) }))).into_response())
}

async fn withdraw_bank(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let change = bank::withdraw(&who(&s, &org, &email), &id).await?;
    Ok(Json(json!({ "change": view(&change) })))
}

async fn withdraw_claim(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let email = viewer(&s, &headers, &org).await?;
    let claim = expenses::withdraw(&who(&s, &org, &email), &id).await?;
    Ok(Json(json!({ "claim": view(&claim) })))
}
