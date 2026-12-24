//! What the team does with the people who wrote or signed up: who answers a message and where it stands, deleting a
//! message or an application, and adding a newsletter subscriber or turning one off and on. These records come from
//! the public forms, so the generic records API does not write them (`"writes": "extension"` in portal.json).

use crate::guards::colleague;
use crate::routes::{NO_APPLICATION, live, member, merge, view};
use crate::rules::now_rfc3339;
use crate::settings::one_line;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const NO_SUBMISSION: &str = "Submission not found";
const NO_SUBSCRIBER: &str = "Subscriber not found";
/// What the team writes on a submission; the rest is what the visitor sent.
const ANSWER: [&str; 3] = ["status", "assignee", "note"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/careers/applications/{id}",
            delete(drop_application),
        )
        .route(
            "/o/{org}/submissions/{id}",
            put(answer).delete(drop_submission),
        )
        .route("/o/{org}/subscribers", post(add))
        .route("/o/{org}/subscribers/{id}/status", post(switch))
}

/// The record as it is now, when it is still the version the reader saw.
async fn seen(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    version: Option<i64>,
    missing: &str,
) -> ApiResult<RecordView> {
    let current = live(records, org, module, id, missing).await?;
    if version.is_some_and(|v| v != current.version) {
        return Err(ApiError::conflict(view(&current)));
    }
    Ok(current)
}

// ---- Submissions ----

/// Changes who answers a submission, where it stands and the team's note; other fields are not taken.
pub async fn set_answer(
    records: &Records,
    org: &str,
    id: &str,
    given: &Map<String, Value>,
    by: &str,
) -> ApiResult<RecordView> {
    let current = live(records, org, "submissions", id, NO_SUBMISSION).await?;
    let mut set: Map<String, Value> = given
        .iter()
        .filter(|(k, _)| ANSWER.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    // Someone who has left may stay on what they already had.
    let who = set.get("assignee").and_then(Value::as_str);
    if let Some(who) = who.filter(|w| !w.trim().is_empty())
        && Some(who) != current.values.get("assignee").and_then(Value::as_str)
    {
        let who = colleague(records, org, who).await?;
        set.insert("assignee".into(), json!(who));
    }
    merge(records, org, "submissions", id, set, by).await
}

#[derive(Deserialize)]
struct AnswerBody {
    values: Map<String, Value>,
    #[serde(default)]
    version: Option<i64>,
}

async fn answer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<AnswerBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let records = &state.records;
    seen(records, &org, "submissions", &id, b.version, NO_SUBMISSION).await?;
    let saved = set_answer(records, &org, &id, &b.values, &user.email).await?;
    Ok(Json(view(&saved)))
}

// ---- Deleting ----

/// Deletes a submission or an application, with its files.
pub async fn forget(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    version: Option<i64>,
    by: &str,
) -> ApiResult<()> {
    let missing = if module == "applications" {
        NO_APPLICATION
    } else {
        NO_SUBMISSION
    };
    live(records, org, module, id, missing).await?;
    match records
        .set_deleted(org, module, id, true, version, &Actor::person(by))
        .await?
    {
        Outcome::Done(_) => Ok(()),
        Outcome::Conflict(c) => Err(ApiError::conflict(view(&c))),
        Outcome::NotFound => Err(ApiError::not_found(missing)),
    }
}

#[derive(Deserialize)]
struct VersionQuery {
    version: Option<i64>,
}

async fn drop_submission(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<StatusCode> {
    let (user, _) = member(&state, &headers, &org).await?;
    let records = &state.records;
    forget(records, &org, "submissions", &id, q.version, &user.email).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn drop_application(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<StatusCode> {
    let (user, _) = member(&state, &headers, &org).await?;
    let records = &state.records;
    forget(records, &org, "applications", &id, q.version, &user.email).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Newsletter ----

/// Adds someone who asked the team for the newsletter.
pub async fn add_subscriber(
    records: &Records,
    org: &str,
    email: &str,
    name: Option<&str>,
    by: &str,
) -> ApiResult<RecordView> {
    let name = name.map(one_line).filter(|n| !n.is_empty());
    let mut values = Map::new();
    values.insert("email".into(), json!(email.trim().to_lowercase()));
    values.insert("name".into(), json!(name));
    values.insert("signupSource".into(), json!("admin"));
    values.insert("status".into(), json!("subscribed"));
    let by = Actor::person(by);
    records.create(org, "subscribers", &values, None, &by).await
}

/// Turns a subscriber off, or on again.
pub async fn set_subscribed(
    records: &Records,
    org: &str,
    id: &str,
    on: bool,
    by: &str,
) -> ApiResult<RecordView> {
    let current = live(records, org, "subscribers", id, NO_SUBSCRIBER).await?;
    let status = if on { "subscribed" } else { "unsubscribed" };
    if current.values.get("status").and_then(Value::as_str) == Some(status) {
        return Ok(current);
    }
    let left = if on {
        Value::Null
    } else {
        json!(now_rfc3339())
    };
    let mut set = Map::new();
    set.insert("status".into(), json!(status));
    set.insert("unsubscribedAt".into(), left);
    merge(records, org, "subscribers", id, set, by).await
}

#[derive(Deserialize)]
struct NewSubscriber {
    email: String,
    #[serde(default)]
    name: Option<String>,
}

async fn add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<NewSubscriber>,
) -> ApiResult<Response> {
    let (user, _) = member(&state, &headers, &org).await?;
    let name = b.name.as_deref();
    let made = add_subscriber(&state.records, &org, &b.email, name, &user.email).await?;
    Ok((StatusCode::CREATED, Json(view(&made))).into_response())
}

#[derive(Deserialize)]
struct SwitchBody {
    subscribed: bool,
    #[serde(default)]
    version: Option<i64>,
}

async fn switch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<SwitchBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let records = &state.records;
    seen(records, &org, "subscribers", &id, b.version, NO_SUBSCRIBER).await?;
    let saved = set_subscribed(records, &org, &id, b.subscribed, &user.email).await?;
    Ok(Json(view(&saved)))
}
