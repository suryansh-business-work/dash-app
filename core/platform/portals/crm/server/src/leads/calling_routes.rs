//! Routes of the calls beyond click-to-call (`calling.rs`), the AI calls (`ai_calls.rs`) and the call workflows
//! (`call_workflows.rs`), under `/api/o/{org}/crm/…`. Every member works calls; changing a workflow needs an owner or
//! admin.

use crate::leads::ai_calls::{self, StartAiCall};
use crate::leads::answering;
use crate::leads::call_workflows::{self, WorkflowInput};
use crate::leads::calling::{self, DeviceCall};
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/calls/lookup", get(lookup))
        .route("/o/{org}/crm/calls/device", post(device))
        .route("/o/{org}/crm/calls/browser/token", get(token))
        .route("/o/{org}/crm/calls/browser/presence", post(presence))
        .route("/o/{org}/crm/calls/{log}/browser", post(browser_event))
        .route("/o/{org}/crm/calls/{log}/incoming", post(incoming))
        .route("/o/{org}/crm/ai-calls", post(start_ai))
        .route(
            "/o/{org}/crm/settings/ai-answering",
            get(answering).put(save_answering),
        )
        .route("/o/{org}/crm/ai-calls/{log}/refresh", post(refresh_ai))
        .route(
            "/o/{org}/crm/call-workflows",
            get(workflows).post(create_workflow),
        )
        .route(
            "/o/{org}/crm/call-workflows/{id}",
            get(workflow).put(update_workflow).delete(delete_workflow),
        )
        .route("/o/{org}/crm/call-workflows/{id}/preview", get(preview))
}

/// The signed-in member's email, and whether they manage the organization.
async fn member(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<(String, bool)> {
    let (user, access) = state.org(headers, org).await?;
    let manager = user.admin || matches!(access.role.as_str(), "owner" | "admin");
    Ok((user.email, manager))
}

async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (email, manager) = member(state, headers, org).await?;
    if manager {
        Ok(email)
    } else {
        Err(ApiError::forbidden(
            "Only an owner or admin changes how calls are handled.",
        ))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NumberQuery {
    number: String,
}

async fn lookup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<NumberQuery>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        calling::lookup(&state.records, &org, &q.number).await?,
    ))
}

async fn device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<DeviceCall>,
) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        calling::log_device(&state.records, &org, &b, &who).await?,
    ))
}

async fn token(State(state): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        calling::browser_token(&state.records, &org, &who).await,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Presence {
    registered: bool,
    error: String,
}

async fn presence(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Presence>,
) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        calling::browser_presence(&state.records, &org, b.registered, &b.error, &who).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BrowserEvent {
    status: String,
    error: String,
}

async fn browser_event(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
    Json(b): Json<BrowserEvent>,
) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        calling::browser_event(&state.records, &org, &log, &b.status, &b.error, &who).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Outcome {
    outcome: String,
}

async fn incoming(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
    Json(b): Json<Outcome>,
) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        calling::incoming_outcome(&state.records, &org, &log, &b.outcome, &who).await?,
    ))
}

async fn start_ai(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<StartAiCall>,
) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(ai_calls::start(&state.records, &org, &b, &who).await?))
}

async fn refresh_ai(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        ai_calls::refresh(&state.records, &org, &log, &who).await?,
    ))
}

/// When the AI agent takes incoming calls and what it says.
async fn answering(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let (_, manages) = member(&state, &headers, &org).await?;
    let mut out = answering::view(&state.records, &org).await?;
    out["canManage"] = json!(manages);
    Ok(Json(out))
}

async fn save_answering(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<answering::Choice>,
) -> Res {
    let who = manager(&state, &headers, &org).await?;
    let mut out = answering::save(&state.records, &org, &b, &who).await?;
    out["canManage"] = json!(true);
    Ok(Json(out))
}

async fn workflows(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(call_workflows::list(&state.records, &org).await?))
}

async fn workflow(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(call_workflows::get(&state.records, &org, &id).await?))
}

async fn create_workflow(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<WorkflowInput>,
) -> Res {
    let who = manager(&state, &headers, &org).await?;
    Ok(Json(
        call_workflows::create(&state.records, &org, &b, &who).await?,
    ))
}

async fn update_workflow(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<WorkflowInput>,
) -> Res {
    let who = manager(&state, &headers, &org).await?;
    Ok(Json(
        call_workflows::update(&state.records, &org, &id, &b, &who).await?,
    ))
}

async fn delete_workflow(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    manager(&state, &headers, &org).await?;
    Ok(Json(
        call_workflows::delete(&state.records, &org, &id).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct LeadQuery {
    lead: String,
}

async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<LeadQuery>,
) -> Res {
    let (who, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        call_workflows::preview(&state.records, &org, &id, &q.lead, &who).await?,
    ))
}
