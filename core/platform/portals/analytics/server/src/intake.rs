//! `POST /api/analytics/ingest`: the one address anyone may call. The key names the source, nothing else does: no
//! cookie is read, a website's key works only from its own domain, and a visitor who asked not to be tracked is not.

use crate::health::{self, Left, Tally};
use crate::history;
use crate::ingest;
use crate::known;
use crate::routes::{KEY_PREFIX, hash_key};
use crate::store::{self, KEYS};
use crate::visit;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use mongodb::bson::{Bson, DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// The header an ingestion key travels in.
pub const KEY_HEADER: &str = "x-analytics-key";

/// Requests with any key, per client address and over all of them: what guessing keys can cost the database.
const KNOCK_LIMIT: Limit = Limit::per_minute(600, 60_000);
/// Batches per client address (an office shares one) and per organization.
const INGEST_LIMIT: Limit = Limit::per_minute(600, 12_000);

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .trim()
}

fn refused() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "This ingestion key is not valid, or was revoked.",
    )
}

/// Whether the visitor's browser asks sites not to track them.
fn asks_not_to_be_tracked(headers: &HeaderMap) -> bool {
    header(headers, "dnt") == "1" || header(headers, "sec-gpc") == "1"
}

fn answer(accepted: usize, duplicates: usize, dropped: usize) -> Response {
    let body = json!({ "accepted": accepted, "duplicates": duplicates, "dropped": dropped });
    (StatusCode::ACCEPTED, Json(body)).into_response()
}

/// The source a request's key stands for.
pub struct Sender {
    pub org: String,
    pub source: String,
    /// The source's record.
    pub values: Map<String, Value>,
    key_id: String,
    /// The site the request came from.
    site: String,
    /// The domain the key is for, when the request came from another one.
    foreign: Option<String>,
}

impl Sender {
    fn told(&self, k: &str) -> &str {
        self.values
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    /// A browser names the site it is on. The key is in that site's page for anyone to copy, so it works nowhere else.
    pub fn at_home(&self) -> ApiResult<()> {
        match &self.foreign {
            None => Ok(()),
            Some(domain) => Err(ApiError::forbidden(format!(
                "This key is for {domain}: events from another website are not taken."
            ))),
        }
    }
}

/// Who the key in the request's header belongs to; a refusal for one that is not valid.
pub async fn source_of(state: &AppState, headers: &HeaderMap) -> ApiResult<Sender> {
    let db = &state.records.db;
    let ip = client_ip(headers);
    state
        .limiter
        .check("analytics-knock", ip.as_deref(), "", KNOCK_LIMIT)?;
    let key = header(headers, KEY_HEADER);
    if !key.starts_with(KEY_PREFIX) {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "Send an ingestion key in the x-analytics-key header.",
        ));
    }
    let found = store::coll(db, KEYS)
        .find_one(doc! { "hash": hash_key(key), "revokedAt": Bson::Null })
        .await?
        .ok_or_else(refused)?;
    let (Ok(org), Ok(source)) = (found.get_str("orgId"), found.get_str("sourceId")) else {
        return Err(refused());
    };
    state
        .limiter
        .check("analytics-ingest", ip.as_deref(), org, INGEST_LIMIT)?;
    let live = state
        .records
        .get(org, "sources", source)
        .await?
        .filter(|s| s.deleted_at.is_none())
        .ok_or_else(|| ApiError::forbidden("The source of this key was deleted."))?;
    let mut sender = Sender {
        org: org.to_owned(),
        source: source.to_owned(),
        key_id: store::s(&found, "_id"),
        site: String::new(),
        foreign: None,
        values: live.values,
    };
    let origin = header(headers, "origin");
    sender.site = visit::host_of(origin);
    if !origin.is_empty() && matches!(sender.told("kind"), "website" | "web-app") {
        let domain = visit::domain_of(sender.told("domain"));
        sender.foreign =
            (!domain.is_empty() && !visit::within(&sender.site, &domain)).then_some(domain);
    }
    Ok(sender)
}

pub async fn ingest_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let db = &state.records.db;
    let from = source_of(&state, &headers).await?;
    let (org, source) = (from.org.as_str(), from.source.as_str());
    let now = store::now();
    if from.told("status") == "paused" {
        health::refused(db, org, source, now, "paused").await;
        return Err(ApiError::forbidden(
            "This source is paused: its events are not taken.",
        ));
    }
    if from.foreign.is_some() {
        health::refused(db, org, source, now, "domain").await;
    }
    from.at_home()?;

    let batch = match ingest::parse_batch(&body) {
        Ok(b) => b,
        Err(e) => {
            health::refused(db, org, source, now, "invalid").await;
            return Err(ApiError::invalid(e));
        }
    };
    let sent = batch.events.len();
    let plan = history::load(db, org).await?;
    let mut tally = Tally::default();
    let untracked = if !plan.settings.collecting {
        Some(Left::Off)
    } else {
        asks_not_to_be_tracked(&headers).then_some(Left::Asked)
    };
    if let Some(why) = untracked {
        tally.left.insert(why, sent);
        health::record(db, org, source, now, &tally).await;
        return Ok(answer(0, 0, sent));
    }
    let agent = header(&headers, "user-agent");
    let robot = visit::is_robot(agent);
    let mut docs = ingest::documents(&batch, now);
    tally.left.insert(Left::Unusable, sent - docs.len());
    docs.retain(|e| {
        let why = if robot && matches!(e.platform.as_str(), "web" | "mweb") {
            Some(Left::Robot)
        } else {
            plan.leaves(org, e, now)
        };
        if let Some(why) = why {
            *tally.left.entry(why).or_default() += 1;
        }
        why.is_none()
    });
    let fresh = store::store_events(db, org, source, &docs).await?;
    let came = visit::read(batch.context.as_ref(), agent, &from.site);
    store::roll_up(db, org, source, &ingest::session_deltas(&fresh), &came).await?;
    if let (Some(user), Some(who)) = (&batch.user_id, &batch.person)
        && plan.settings.keep_names
        && docs.iter().any(|e| e.user_id.as_ref() == Some(user))
    {
        known::keep(db, org, user, who).await?;
    }
    store::coll(db, KEYS)
        .update_one(
            doc! { "_id": &from.key_id },
            doc! { "$set": { "lastUsedAt": DateTime::now() } },
        )
        .await?;
    tally.accepted = fresh.len();
    tally.duplicates = docs.len() - fresh.len();
    health::record(db, org, source, now, &tally).await;
    let names: HashSet<&str> = fresh.iter().map(|e| e.event_name.as_str()).collect();
    health::note_names(db, org, &names, now).await;
    Ok(answer(
        fresh.len(),
        docs.len() - fresh.len(),
        sent - docs.len(),
    ))
}
