//! My mailboxes: a member connects their own Gmail or Microsoft mailbox and sends emails from it. Integrations signs
//! them in, keeps the tokens and shows a mailbox to nobody but its owner ([`crate::asks`]). A message carries the
//! person whose mailbox sends it in `sendAs`, and only that person can write there.

use crate::asks;
use crate::desk::Answer;
use crate::routes::{refuse, viewer};
use crate::rules::text;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// What a composer writes instead of the id of a connection.
pub const MINE: &str = "mine";
/// The value of a message that names the person whose mailbox sends it.
pub const FIELD: &str = "sendAs";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/my-mailboxes", get(list_route).post(add_route))
        .route("/o/{org}/my-mailboxes/{id}/{action}", post(act_route))
}

/// The person's own mailboxes and the apps they can sign in through.
pub async fn list(records: &Records, org: &str, actor: &Actor) -> ApiResult<Value> {
    let mut said = asks::look(records, org, "mailbox.own-accounts", actor).await?;
    let connections = format!("{}/o/{org}/connections", portal_url("integrations"));
    said["integrations"] = json!(connections);
    Ok(said)
}

/// Another mailbox, through the app `like`; the answer holds the address of the provider's sign-in page.
pub async fn add(records: &Records, org: &str, like: &str, actor: &Actor) -> ApiResult<Value> {
    let args = json!({ "like": like, "name": "My mailbox" });
    asks::ask(records, org, "mailbox.own-add", args, actor).await
}

/// `connect` (answers the address of the sign-in page), `usual`, `test` or `disconnect`.
pub async fn act(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    if !matches!(action, "connect" | "usual" | "test" | "disconnect") {
        return Err(ApiError::not_found("No such action."));
    }
    let args = json!({ "connection": id });
    asks::ask(records, org, &format!("mailbox.own-{action}"), args, actor).await
}

/// Is this the message of somebody else's mailbox?
pub fn is_anothers(values: &Map<String, Value>, who: &str) -> bool {
    let owner = text(values, FIELD);
    !owner.is_empty() && !owner.eq_ignore_ascii_case(who)
}

/// Nobody writes in the name of another: a message of somebody's own mailbox can only be cancelled by others. Another
/// portal has checked its own person.
pub fn guard(draft: &Draft) -> ApiResult<()> {
    if draft.via == Via::Reaction || draft.kind == WriteKind::Delete {
        return Ok(());
    }
    let was = draft.current.as_ref().map(|c| &c.values);
    let theirs = was.is_some_and(|w| is_anothers(w, &draft.actor));
    if !theirs && !is_anothers(&draft.values, &draft.actor) {
        return Ok(());
    }
    let mut cancelled = was.cloned().unwrap_or_default();
    cancelled.insert("status".into(), json!("cancelled"));
    if theirs && cancelled == draft.values {
        return Ok(());
    }
    Err(refuse(
        "This email goes from somebody's own mailbox, so only they can write or send it.",
    ))
}

async fn list_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let actor = Actor::person(&viewer(&state, &headers, &org).await?);
    Ok(Json(list(&state.records, &org, &actor).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct New {
    like: String,
}

async fn add_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(new): Json<New>,
) -> Answer {
    let actor = Actor::person(&viewer(&state, &headers, &org).await?);
    Ok(Json(add(&state.records, &org, &new.like, &actor).await?))
}

async fn act_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> Answer {
    let actor = Actor::person(&viewer(&state, &headers, &org).await?);
    Ok(Json(act(&state.records, &org, &id, &action, &actor).await?))
}
