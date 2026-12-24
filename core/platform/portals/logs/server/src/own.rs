//! DashApp's own errors: what went wrong in the pages and servers of the portals themselves. A portal's page sends them
//! to its own server with the signed-in session, and its server tells this portal by `<portal>.screen-errors.created`,
//! and of its own failures by `<portal>.server-errors.created` (`portal_engine::screen_errors`); this portal's pages
//! send them here directly ([`report`]).
//!
//! They are about the software, not about an organization: they sit in a place of their own (`groups::OWN`), only
//! platform admins see them, and of the person behind one nothing but a hash is kept.

use crate::groups::{self, OWN, fingerprint};
use crate::intake::Kept;
use crate::mask;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::error::{ErrorKind, WriteFailure};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use portal_engine::screen_errors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

const HEARD: &str = "logs_own_heard";
/// Errors of one page in one call.
const MOST: usize = 10;
/// Days an error stays after it was last seen.
pub const DAYS: i64 = 90;
const CALLS: Limit = Limit::per_minute(20, 200);

/// One error of a page.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PageError {
    name: String,
    message: String,
    stack: String,
    component: String,
    page: String,
    release: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    errors: Vec<PageError>,
}

pub async fn ensure_indexes(records: &Records) -> mongodb::error::Result<()> {
    let week = IndexOptions::builder()
        .expire_after(Duration::from_secs(7 * 86_400))
        .build();
    let old = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(week)
        .build();
    let heard = records.db.collection::<Document>(HEARD);
    heard.create_index(old).await.map(|_| ())
}

/// An error as a log without secrets. The page's address keeps its pattern only: ids in it are of no use here.
fn log(portal: &str, e: PageError, person: &str, platform: &str) -> Option<Kept> {
    let cut = |s: String, max: usize| -> String { s.trim().chars().take(max).collect() };
    let message = cut(e.message, 1000);
    let name = cut(e.name, 120);
    if message.is_empty() && name.is_empty() {
        return None;
    }
    let title = [name.as_str(), message.as_str()];
    let title: Vec<&str> = title.into_iter().filter(|s| !s.is_empty()).collect();
    let values = json!({
        "summary": cut(title.join(": "), 160), "errorName": name, "message": message, "stack": cut(e.stack, 8000), "component": cut(e.component, 200),
        "page": cut(e.page, 300), "appVersion": cut(e.release, 80), "level": "error", "platform": platform, "app": portal, "deviceId": person,
    });
    let mut values: Map<String, Value> = values.as_object().cloned().unwrap_or_default();
    mask::log(&mut values);
    Some((String::new(), values))
}

async fn keep(
    records: &Records,
    portal: &str,
    errors: Vec<PageError>,
    person: &str,
    platform: &str,
) -> ApiResult<usize> {
    let logs: Vec<Kept> = errors
        .into_iter()
        .take(MOST)
        .filter_map(|e| log(portal, e, person, platform))
        .collect();
    let mut same: BTreeMap<String, Vec<&Kept>> = BTreeMap::new();
    for one in &logs {
        same.entry(fingerprint(&one.1)).or_default().push(one);
    }
    for (print, of) in same {
        groups::count(records, OWN, &print, &of).await?;
    }
    Ok(logs.len())
}

/// `POST /api/o/{org}/own-errors`: what went wrong on a page of this portal, from whoever is signed in.
pub async fn report(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(sent): Json<Report>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (user, _) = state.org(&headers, &org).await?;
    let ip = client_ip(&headers);
    state
        .limiter
        .check("own-errors", ip.as_deref(), &org, CALLS)?;
    let saved = keep(
        &state.records,
        "logs",
        sent.errors,
        &token_hash(&user.email),
        "web",
    )
    .await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "saved": saved }))))
}

/// Errors another portal reported, of its pages or its server, by event; the same event twice counts once.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !screen_errors::is_report(&ev.kind, &ev.source) {
        return Ok(());
    }
    let heard = records.db.collection::<Document>(HEARD);
    let row = doc! { "_id": &ev.id, "at": DateTime::now() };
    if let Err(e) = heard.insert_one(row).await {
        let twice =
            matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000);
        return if twice { Ok(()) } else { Err(e.into()) };
    }
    let values = &ev.data["values"];
    let errors: Vec<PageError> =
        serde_json::from_value(values["errors"].clone()).unwrap_or_default();
    let person = values["person"].as_str().unwrap_or_default();
    let server = ev.kind.ends_with(".server-errors.created");
    // The Mobile Apps portal passes on what broke in phone apps, and says on which phones.
    let phone = ["android", "ios"]
        .into_iter()
        .find(|p| values["platform"] == *p);
    let platform = match phone {
        Some(phone) if !server => phone,
        _ if server => "server",
        _ => "web",
    };
    let kept = keep(records, &ev.source, errors, person, platform).await;
    kept.map(|_| ())
}

/// The platform's errors are for platform admins; nobody else learns that they exist.
pub async fn admin(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = state.org(headers, org).await?;
    if user.admin {
        Ok(user.email)
    } else {
        Err(ApiError::forbidden("Only platform admins can do this."))
    }
}
