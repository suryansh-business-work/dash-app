//! Identity documents: what an organization asks of a person to know who they are (a passport, a tax number, proof of
//! an address), what they sent, and the decision of an owner or admin who looked at it. No outside service is needed:
//! a person compares it by hand.
//!
//! Numbers and files are sealed (`ADMIN_SEAL_KEY`) in this portal's own collections. They are in no record, event, list
//! or tool: lists show the last four characters, and opening a number or a file writes who did into the log. Without the
//! key nothing can be sent, and the pages say so.

mod documents;
mod files;
mod log;
mod settings;
mod tools;

pub use documents::{mine, rename};
pub use tools::tools;

use crate::people::Caller;
use crate::routes::Ext;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use documents::{Act, Ask, Sent, Which, act, ask, list};
use log::{LogQuery, lines};
use mongodb::bson::{Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::seal::Sealer;
use serde_json::{Value, json};
use settings::Settings;

/// The environment variable with the key: 32 random bytes in base64.
pub const KEY_VAR: &str = "ADMIN_SEAL_KEY";

const DOCUMENTS: &str = "_identity_documents";
const FILES: &str = "_identity_files";
const PARTS: &str = "_identity_parts";
const LOG: &str = "_identity_log";
const SETTINGS: &str = "_identity_settings";

fn coll(records: &Records, name: &str) -> Collection<Document> {
    records.db.collection(name)
}

/// The values of a filter that takes more than one, with a comma between; none: everything.
fn chosen(raw: &str) -> Vec<&str> {
    raw.split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect()
}

/// How many rows to skip for a page (from 1), and how many are on it: 10, 25, 50 or 100, else 25.
fn paged(page: i64, size: i64) -> (u64, i64) {
    let size = if [10, 25, 50, 100].contains(&size) {
        size
    } else {
        25
    };
    let before = (page.clamp(1, 10_000) - 1) * size;
    (before.unsigned_abs(), size)
}

/// The key of this server, if it has one. A wrong one stops the portal, a missing one only closes these pages.
pub fn sealer() -> Result<Option<Sealer>, String> {
    let dev = std::env::var("PORTAL_DEV").is_ok_and(|v| v == "1" || v == "true");
    if !dev && std::env::var(KEY_VAR).is_err() {
        return Ok(None);
    }
    Sealer::from_env(KEY_VAR).map(Some)
}

pub async fn ensure(records: &Records) -> ApiResult<()> {
    let key = |k: Document| IndexModel::builder().keys(k).build();
    coll(records, DOCUMENTS)
        .create_indexes([
            files::unique(doc! { "orgId": 1, "person": 1, "kind": 1 }),
            key(doc! { "orgId": 1, "status": 1, "sentAt": 1 }),
        ])
        .await?;
    for name in [FILES, PARTS] {
        coll(records, name)
            .create_indexes([files::expiring(), key(doc! { "file": 1, "n": 1 })])
            .await?;
    }
    let newest = key(doc! { "orgId": 1, "at": -1 });
    let one = key(doc! { "document": 1, "at": -1 });
    coll(records, LOG).create_indexes([newest, one]).await?;
    Ok(())
}

fn needed(ext: &Ext) -> ApiResult<&Sealer> {
    ext.sealer.as_ref().ok_or_else(|| {
        let m = "Identity documents are not set up on this server yet. Ask the DashApp team.";
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, m)
    })
}

// ---- Routes ----

pub fn router() -> Router<AppState> {
    let at = |rest: &str| format!("/o/{{org}}/admin/identity{rest}");
    Router::new()
        .route(&at(""), get(get_list))
        .route(&at("/mine"), get(get_mine))
        .route(&at("/log"), get(get_log))
        .route(&at("/settings"), get(get_settings).put(put_settings))
        .route(&at("/ask"), post(post_ask))
        .route(&at("/send"), post(post_send))
        .route(&at("/files"), post(post_file))
        .route(&at("/files/{file}"), get(get_file))
        .route(&at("/files/{file}/{n}"), post(post_part))
        .route(&at("/documents/{id}"), get(get_one).post(post_act))
        .route(&at("/documents/{id}/number"), post(post_number))
}

type Org = Path<String>;
type OrgAnd = Path<(String, String)>;

async fn get_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Query(which): Query<Which>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(list(&state.records, &org, &who, &which).await?))
}

async fn get_mine(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let mut out = mine(&state.records, &org, &who.email).await?;
    out["ready"] = json!(ext.sealer.is_some());
    Ok(Json(out))
}

async fn get_log(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Query(q): Query<LogQuery>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(lines(&state.records, &org, &who, &q).await?))
}

async fn get_settings(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let mut out = settings::read(&state.records, &org, &who).await?;
    out["ready"] = json!(ext.sealer.is_some());
    Ok(Json(out))
}

async fn put_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(input): Json<Settings>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        settings::save(&state.records, &org, &who, input).await?,
    ))
}

async fn post_ask(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(input): Json<Ask>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    needed(&ext)?;
    Ok(Json(ask(&state.records, &org, &who, &input).await?))
}

async fn post_send(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(input): Json<Sent>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let sealer = needed(&ext)?;
    Ok(Json(
        documents::send(&state.records, sealer, &org, &who, &input).await?,
    ))
}

async fn post_file(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Org,
    Json(input): Json<files::New>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    needed(&ext)?;
    let made = files::begin(&state.records, &org, &who.email, &input).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn post_part(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, file, n)): Path<(String, String, i64)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let sealer = needed(&ext)?;
    files::part(
        &state.records,
        sealer,
        (&org, &who.email),
        (&file, n),
        &bytes,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_file(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, file)): OrgAnd,
) -> ApiResult<Response> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    documents::file(&state.records, needed(&ext)?, &org, &who, &file).await
}

async fn get_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgAnd,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        documents::detail(&state.records, &org, &who, &id).await?,
    ))
}

async fn post_act(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgAnd,
    Json(input): Json<Act>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(act(&state.records, &org, &who, &id, &input).await?))
}

async fn post_number(
    ext: Ext,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): OrgAnd,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let number = documents::number(&state.records, needed(&ext)?, &org, &who, &id).await?;
    Ok(Json(json!({ "number": number })))
}

#[cfg(test)]
mod tests {
    use super::{chosen, paged};

    #[test]
    fn reads_what_a_table_asks_for() {
        assert_eq!(chosen("todo, done,"), ["todo", "done"]);
        assert!(chosen("").is_empty());
        assert_eq!(paged(0, 0), (0, 25));
        assert_eq!(paged(3, 50), (100, 50));
        assert_eq!(paged(2, 7), (25, 25));
        assert_eq!(paged(i64::MAX, 100), (999_900, 100));
    }
}
