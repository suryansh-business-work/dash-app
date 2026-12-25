//! The API behind DashApp sign-in (`/api/o/{org}/mobile/…`). Owners and admins make apps and decide about releases; members
//! see everything and may ask for a release.

use crate::builds::{self, NewBuild};
use crate::kit::{Desk, find, listing};
use crate::releases::{self, NewRelease};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/mobile/{path}");
    Router::new()
        .route(&at("studio"), get(studio))
        .route(&at("builds"), post(build))
        .route(&at("builds/{id}/cancel"), post(cancel))
        .route(&at("builds/{id}/link/{kind}"), post(link))
        .route(&at("releases"), post(release))
        .route(&at("releases/{id}/decide"), post(decide))
        .route(&at("releases/{id}/percent"), post(percent))
}

/// Apps, their latest builds and releases, newest first.
pub async fn overview(records: &Records, org: &str) -> ApiResult<Value> {
    let apps = find(records, org, "apps", json!({ "active": { "$ne": false } })).await?;
    let mut builds = find(records, org, "builds", json!({})).await?;
    let mut sent = find(records, org, "releases", json!({})).await?;
    for all in [&mut builds, &mut sent] {
        all.reverse();
        all.truncate(50);
    }
    Ok(
        json!({ "apps": listing(&apps)["items"], "builds": listing(&builds)["items"], "releases": listing(&sent)["items"] }),
    )
}

async fn studio(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(overview(&st.records, &org).await?))
}

async fn build(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewBuild>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("make an app")?;
    Ok(Json(listing(
        &builds::start(&st.records, &org, &n, &d.who, &d.email).await?,
    )))
}

async fn cancel(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("cancel a build")?;
    Ok(Json(
        builds::cancel(&st.records, &org, &id, &d.who).await?.json(),
    ))
}

async fn link(
    State(st): St,
    h: HeaderMap,
    Path((org, id, kind)): Path<(String, String, String)>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(builds::link(&st.records, &org, &id, &kind).await?))
}

async fn release(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewRelease>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        releases::ask(&st.records, &org, &n, &d.who, &d.email)
            .await?
            .json(),
    ))
}

#[derive(Deserialize)]
struct Yes {
    yes: bool,
    #[serde(default)]
    why: String,
}

async fn decide(State(st): St, h: HeaderMap, Path((org, id)): One, Json(y): Json<Yes>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        releases::decide(&st.records, &org, &id, y.yes, &y.why, &d)
            .await?
            .json(),
    ))
}

#[derive(Deserialize)]
struct Part {
    /// 0 halts it.
    percent: u8,
}

async fn percent(State(st): St, h: HeaderMap, Path((org, id)): One, Json(p): Json<Part>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        releases::change(&st.records, &org, &id, p.percent, &d)
            .await?
            .json(),
    ))
}
