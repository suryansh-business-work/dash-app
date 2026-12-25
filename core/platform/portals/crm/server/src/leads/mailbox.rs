//! The Mail page: the mailboxes connected in Integrations, read as their owner reads them. Their folders, a search,
//! one conversation with its files, and starring, archiving and binning it. Owners and admins see every mailbox, a
//! member only the ones they connected themselves. Integrations reads the mailbox each time; the CRM keeps nothing,
//! and only adds which leads the people of a conversation are.

use crate::leads::calling::LINE;
use crate::leads::inbound::leads_with;
use crate::who::{Who, who};
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use base64::Engine;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The people of a conversation that are looked for among the leads.
const MOST_PEOPLE: usize = 10;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/mail", get(mailboxes))
        .route("/o/{org}/crm/mail/{mailbox}", get(threads))
        .route("/o/{org}/crm/mail/{mailbox}/file", get(file))
        .route(
            "/o/{org}/crm/mail/{mailbox}/threads/{id}",
            get(thread).post(change),
        )
}

async fn accounts(records: &Records, org: &str, w: &Who) -> ApiResult<Vec<Value>> {
    let said = LINE
        .ask(records, org, "webmail.accounts", "", json!({}), &w.email)
        .await?;
    let mut all = said["accounts"].as_array().cloned().unwrap_or_default();
    all.retain(|a| w.manager || a["by"] == w.email.as_str());
    Ok(all)
}

/// Asks one mailbox, once the person may see it.
async fn ask(
    state: &AppState,
    headers: &HeaderMap,
    (org, mailbox): (&str, &str),
    kind: &str,
    args: Value,
) -> ApiResult<Value> {
    let w = who(state, headers, org).await?;
    let all = accounts(&state.records, org, &w).await?;
    if !all.iter().any(|a| a["id"] == mailbox) {
        return Err(ApiError::not_found("This mailbox is not here."));
    }
    let records = &state.records;
    Ok(LINE
        .ask(records, org, kind, mailbox, args, &w.email)
        .await?)
}

async fn mailboxes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let w = who(&state, &headers, &org).await?;
    let all = accounts(&state.records, &org, &w).await?;
    Ok(Json(json!({ "mailboxes": all, "canManage": w.manager })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct List {
    folder: String,
    search: String,
    next: String,
}

async fn threads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, mailbox)): Path<(String, String)>,
    Query(q): Query<List>,
) -> ApiResult<Json<Value>> {
    let args = json!({ "folder": q.folder, "search": q.search.trim(), "next": q.next });
    let at = (org.as_str(), mailbox.as_str());
    ask(&state, &headers, at, "webmail.threads", args)
        .await
        .map(Json)
}

/// The leads that have an address of the conversation.
async fn leads(records: &Records, org: &str, talk: &Value) -> ApiResult<Vec<Value>> {
    let mut people = BTreeSet::new();
    for m in talk["messages"].as_array().into_iter().flatten() {
        let others = m["to"].as_array().into_iter().chain(m["cc"].as_array());
        let all = others.flatten().chain([&m["from"]["address"]]);
        people.extend(all.filter_map(Value::as_str).map(str::to_lowercase));
    }
    let mut out: Vec<Value> = Vec::new();
    for address in people.iter().filter(|p| is_email(p)).take(MOST_PEOPLE) {
        for l in leads_with(records, org, address).await? {
            if !out.iter().any(|o| o["id"] == l.id.as_str()) {
                out.push(json!({ "id": l.id, "name": l.values.get("name"), "email": address }));
            }
        }
    }
    Ok(out)
}

async fn thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, mailbox, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let at = (org.as_str(), mailbox.as_str());
    let mut talk = ask(&state, &headers, at, "webmail.thread", json!({ "id": id })).await?;
    talk["leads"] = json!(leads(&state.records, &org, &talk).await?);
    Ok(Json(talk))
}

#[derive(Deserialize)]
struct Change {
    what: String,
}

async fn change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, mailbox, id)): Path<(String, String, String)>,
    Json(b): Json<Change>,
) -> ApiResult<Json<Value>> {
    let args = json!({ "id": id, "what": b.what });
    let at = (org.as_str(), mailbox.as_str());
    ask(&state, &headers, at, "webmail.change", args)
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct FileOf {
    mail: String,
    file: String,
    name: String,
}

async fn file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, mailbox)): Path<(String, String)>,
    Query(q): Query<FileOf>,
) -> ApiResult<Response> {
    let args = json!({ "mail": q.mail, "file": q.file });
    let at = (org.as_str(), mailbox.as_str());
    let v = ask(&state, &headers, at, "webmail.file", args).await?;
    let data = v["data"].as_str().unwrap_or_default().trim_end_matches('=');
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(data)
        .map_err(|_| ApiError::bad_request("This file cannot be opened here."))?;
    // Whatever somebody mailed is only saved, never shown as a page of the portal.
    Ok(files::made(&q.name, "application/octet-stream", bytes))
}
