//! The HTTP routes of the warm-up, all under `/o/{org}/warmup`. Owners and admins only: the warm-up sends mail as
//! the organization's mailboxes and reads what they receive.

use super::settings::PlanInput;
use super::{log, pool, settings};
use crate::desk::{Answer, manager};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::http::AppState;
use serde::Deserialize;
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/warmup/dashboard", get(dashboard))
        .route("/o/{org}/warmup/mailboxes", get(mailboxes).post(add))
        .route(
            "/o/{org}/warmup/mailboxes/{id}",
            axum::routing::put(limits).delete(remove),
        )
        .route("/o/{org}/warmup/mailboxes/{id}/enable", post(enable))
        .route("/o/{org}/warmup/mailboxes/{id}/disable", post(disable))
        .route("/o/{org}/warmup/mailboxes/{id}/run", post(run))
        .route("/o/{org}/warmup/accounts", get(accounts).post(connect_new))
        .route(
            "/o/{org}/warmup/accounts/{connection}/authorize",
            post(authorize),
        )
        .route("/o/{org}/warmup/logs", get(logs))
        .route("/o/{org}/warmup/plan", get(plan).put(save_plan))
        .route("/o/{org}/warmup/plan/tag", post(renew_tag))
        .route("/o/{org}/warmup/domains", get(domains))
        .route("/o/{org}/warmup/domains/check", post(check_domain))
}

type Params = Query<HashMap<String, String>>;

async fn dashboard(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    manager(&s, &headers, &org).await?;
    let days = q
        .get("days")
        .and_then(|d| d.trim().parse().ok())
        .unwrap_or(0);
    Ok(Json(super::dashboard(&s.records, &org, days).await?))
}

async fn mailboxes(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(super::mailboxes(&s.records, &org, &actor).await?))
}

async fn add(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<pool::New>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(super::add(&s.records, &org, &b, &actor).await?))
}

async fn limits(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<pool::Limits>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(
        pool::set_limits(&s.records, &org, &id, &b, &actor).await?,
    ))
}

async fn remove(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(super::remove(&s.records, &org, &id, &actor).await?))
}

async fn enable(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(
        super::switch(&s.records, &org, &id, true, &actor).await?,
    ))
}

async fn disable(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(
        super::switch(&s.records, &org, &id, false, &actor).await?,
    ))
}

async fn run(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    manager(&s, &headers, &org).await?;
    Ok(Json(super::run(&s.records, &org, &id).await?))
}

async fn accounts(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(super::accounts(&s.records, &org, &actor).await?))
}

async fn authorize(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, connection)): Path<(String, String)>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(
        super::authorize(&s.records, &org, &connection, &actor).await?,
    ))
}

async fn connect_new(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<super::NewGmail>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(
        super::connect_new(&s.records, &org, &b, &actor).await?,
    ))
}

async fn logs(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    manager(&s, &headers, &org).await?;
    let query = log::Query::from_params(&q)?;
    Ok(Json(log::list(&s.records, &org, &query).await?))
}

async fn plan(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    manager(&s, &headers, &org).await?;
    Ok(Json(settings::get(&s.records, &org).await?.json()))
}

async fn save_plan(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<PlanInput>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(
        settings::save(&s.records, &org, &b, &actor).await?.json(),
    ))
}

async fn renew_tag(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let actor = manager(&s, &headers, &org).await?;
    Ok(Json(
        settings::renew_tag(&s.records, &org, &actor).await?.json(),
    ))
}

async fn domains(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    manager(&s, &headers, &org).await?;
    Ok(Json(super::domains(&s.records, &org).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DomainBody {
    domain: String,
}

async fn check_domain(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<DomainBody>,
) -> Answer {
    manager(&s, &headers, &org).await?;
    Ok(Json(super::recheck(&s.records, &org, &b.domain).await?))
}
