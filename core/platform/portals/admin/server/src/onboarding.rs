//! Partners joining: what an organization asks of them (its own words, questions, documents and checks), the queue of
//! what people outside sent, and the answers. The pages for those people are in the Client portal (its README,
//! "Partners"): it tells each request as a `partner-cases` event, and hears from here the form, who may sign in for
//! which partner, and every answer. Nothing here calls another portal.
//!
//! Only owners and admins see any of it: it holds what applicants told about themselves.

mod cases;
mod decide;
mod figures;
mod meetings;
mod settings;

pub use cases::{Which, detail, list, literal};
pub use decide::{Act, act};
pub use figures::figures;
pub use settings::{
    Settings, emails as emails_of, keep as keep_settings, keyed, read as read_settings,
    save as save_settings,
};

use crate::people::Caller;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::setup::SNAPSHOT_REQUEST;
use serde::Deserialize;
use serde_json::Value;

/// The portal that has the pages for people outside.
pub const PAGES: &str = "client";
const CASES: &str = "_partner_cases";
const SETTINGS: &str = "_partner_settings";
const LISTS: &str = "admin.option-lists.updated";
const HEARD: &str = "client.partner-cases.";
const OWN: &str = "admin.partners.";
/// The sign-in portal starts and asks who may sign in for a partner.
const SIGN_IN_ASKS: &str = "superadmin.partners.requested";

pub async fn ensure(records: &Records) -> ApiResult<()> {
    let key = |k: Document| IndexModel::builder().keys(k).build();
    let newest = key(doc! { "orgId": 1, "createdAt": -1 });
    let person = key(doc! { "orgId": 1, "email": 1 });
    coll(records, CASES)
        .create_indexes([newest, person])
        .await?;
    meetings::ensure(records).await
}

fn coll(records: &Records, name: &str) -> Collection<Document> {
    records.db.collection(name)
}

fn now() -> i64 {
    DateTime::now().timestamp_millis()
}

pub fn bindings() -> [String; 5] {
    [
        format!("{}*", meetings::HEARD),
        format!("{HEARD}*"),
        format!("{OWN}*"),
        LISTS.to_owned(),
        SIGN_IN_ASKS.to_owned(),
    ]
}

/// Whether an event is for this file; what it says is kept, and what follows from it told.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    if ev.kind.starts_with(HEARD) {
        cases::hear(records, ev).await?;
    } else if ev.kind.starts_with(meetings::HEARD) {
        meetings::hear(records, ev).await?;
    } else if ev.kind.starts_with(OWN) {
        let id = ev.data["id"].as_str().unwrap_or_default();
        settings::tell_account(records, &ev.org_id, id).await?;
    } else if ev.kind == LISTS {
        settings::tell(records, &ev.org_id).await?;
    } else if ev.kind == SIGN_IN_ASKS {
        settings::tell_all(records).await?;
    } else if ev.kind == SNAPSHOT_REQUEST && ev.source == PAGES {
        settings::tell_all(records).await?;
        // What else is said then is not this file's.
        return Ok(false);
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// Queues events for the other portals.
pub async fn say(records: &Records, all: Vec<Envelope>) -> ApiResult<()> {
    if !records.events || all.is_empty() {
        return Ok(());
    }
    let docs = all.iter().map(Envelope::outbox_doc);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_many(docs).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

// ---- Routes ----

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/admin/partner-settings",
            get(get_settings).put(put_settings),
        )
        .route("/o/{org}/admin/partner-cases", get(get_list))
        .route("/o/{org}/admin/partner-cases/figures", get(get_figures))
        .route(
            "/o/{org}/admin/partner-cases/{id}",
            get(get_one).post(post_act),
        )
}

async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(settings::read(&state.records, &org, &who).await?))
}

async fn put_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Settings>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        settings::save(&state.records, &org, &who, input).await?,
    ))
}

async fn get_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(which): Query<Which>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(list(&state.records, &org, &who, &which).await?))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Days {
    days: i64,
    /// The time zone of who looks, for today's meetings.
    tz: String,
}

async fn get_figures(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Days>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(
        figures(&state.records, &org, &who, q.days, &q.tz).await?,
    ))
}

async fn get_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(detail(&state.records, &org, &who, &id).await?))
}

async fn post_act(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Act>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(act(&state.records, &org, &who, &id, &input).await?))
}
