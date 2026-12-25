//! The routes of the status page, monitors, incidents, errors, releases, domains and API keys, under
//! `/api/o/{org}/tech/...`. Members work with them; only owners and admins publish the status page and make keys;
//! only dashapp's platform team sees how its portals are.

use crate::errors::{self, Triage};
use crate::incidents::{self, Step};
use crate::keys::{self, NewKey};
use crate::monitors::{self, MONITORS};
use crate::probe::Net;
use crate::routes::{live_record, manager, member, platform};
use crate::{domains, portals, status};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use serde::Deserialize;
use serde_json::{Value, json};

/// Checks people start by hand, per organization.
const BY_HAND: Limit = Limit::per_minute(u32::MAX, 20);

pub type Answer = ApiResult<Json<Value>>;
type Place = Path<String>;
type Thing = Path<(String, String)>;

pub fn router(net: Net) -> Router<AppState> {
    let t = "/o/{org}/tech";
    Router::new()
        .route(&format!("{t}/status"), get(desk))
        .route(&format!("{t}/status/link"), post(publish).delete(withdraw))
        .route(&format!("{t}/monitors"), get(list_monitors))
        .route(&format!("{t}/monitors/{{id}}"), get(monitor))
        .route(&format!("{t}/monitors/{{id}}/check"), post(check_now))
        .route(
            &format!("{t}/incidents/{{id}}/updates"),
            get(timeline).post(step),
        )
        .route(
            &format!("{t}/incidents/{{id}}/updates/{{update}}"),
            put(reword).delete(unsay),
        )
        .route(&format!("{t}/errors/summary"), get(error_summary))
        .route(&format!("{t}/errors/fix-prompt"), get(fix_prompt))
        .route(&format!("{t}/errors/{{id}}"), get(error).put(triage))
        .route(&format!("{t}/errors/{{id}}/issue"), post(issue))
        .route(&format!("{t}/errors/{{id}}/bug"), post(bug))
        .route(&format!("{t}/releases/compare"), get(compare))
        .route(&format!("{t}/domains/check"), post(check_domains))
        .route(&format!("{t}/keys"), get(list_keys).post(make_key))
        .route(&format!("{t}/keys/{{id}}"), delete(revoke_key))
        .route(&format!("{t}/portals"), get(portal_health))
        .layer(Extension(net))
}

async fn desk(State(s): State<AppState>, h: HeaderMap, Path(org): Place) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let mut v = status::desk(&s.records, &org).await?;
    v["canManage"] = json!(crate::routes::can_manage(&user, &access));
    Ok(Json(v))
}

async fn publish(State(s): State<AppState>, h: HeaderMap, Path(org): Place) -> Answer {
    let user = manager(&s, &h, &org).await?;
    Ok(Json(
        status::PAGE.publish(&s.records, &org, &user.email).await?,
    ))
}

async fn withdraw(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Place,
) -> ApiResult<StatusCode> {
    manager(&s, &h, &org).await?;
    status::PAGE.withdraw(&s.records, &org).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_monitors(State(s): State<AppState>, h: HeaderMap, Path(org): Place) -> Answer {
    member(&s, &h, &org).await?;
    let all = monitors::watched(&s.records, &org).await?;
    let items: Vec<Value> = all.iter().map(monitors::Watched::shown).collect();
    Ok(Json(json!({ "items": items, "max": monitors::MAX })))
}

async fn monitor(State(s): State<AppState>, h: HeaderMap, Path((org, id)): Thing) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(monitors::detail(&s.records, &org, &id).await?))
}

/// One check of one monitor, now; the same for the page and the MCP tool.
pub async fn check_monitor(s: &AppState, net: &Net, org: &str, id: &str) -> ApiResult<Value> {
    s.limiter.check("tech-check", None, org, BY_HAND)?;
    let m = live_record(&s.records, org, MONITORS, id, "Monitor not found").await?;
    monitors::run(&s.records, net, org, &m).await?;
    monitors::detail(&s.records, org, id).await
}

async fn check_now(
    State(s): State<AppState>,
    Extension(net): Extension<Net>,
    h: HeaderMap,
    Path((org, id)): Thing,
) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(check_monitor(&s, &net, &org, &id).await?))
}

async fn timeline(State(s): State<AppState>, h: HeaderMap, Path((org, id)): Thing) -> Answer {
    member(&s, &h, &org).await?;
    let incident = live_record(
        &s.records,
        &org,
        incidents::INCIDENTS,
        &id,
        "Incident not found",
    )
    .await?;
    let updates = incidents::timeline(&s.records, &org, &id).await?;
    Ok(Json(json!({ "incident": incident, "updates": updates })))
}

async fn step(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Thing,
    Json(step): Json<Step>,
) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    Ok(Json(
        incidents::post(&s.records, &org, &id, &step, &user.email).await?,
    ))
}

#[derive(Deserialize)]
struct Words {
    message: String,
}

async fn reword(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, update)): Path<(String, String, String)>,
    Json(words): Json<Words>,
) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(
        incidents::reword(&s.records, &org, &id, &update, &words.message).await?,
    ))
}

async fn unsay(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, update)): Path<(String, String, String)>,
) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(
        incidents::remove(&s.records, &org, &id, &update).await?,
    ))
}

async fn error_summary(State(s): State<AppState>, h: HeaderMap, Path(org): Place) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(errors::summary(&s.records, &org).await?))
}

#[derive(serde::Deserialize)]
struct Which {
    id: Option<String>,
}

async fn fix_prompt(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Place,
    axum::extract::Query(q): axum::extract::Query<Which>,
) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(
        errors::fix_prompt(&s.records, &org, q.id.as_deref()).await?,
    ))
}

async fn error(State(s): State<AppState>, h: HeaderMap, Path((org, id)): Thing) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(errors::detail(&s.records, &org, &id).await?))
}

async fn triage(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Thing,
    Json(t): Json<Triage>,
) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    let saved = errors::triage(&s.records, &org, &id, &t, &user.email).await?;
    Ok(Json(json!({ "error": saved })))
}

async fn issue(State(s): State<AppState>, h: HeaderMap, Path((org, id)): Thing) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    Ok(Json(
        errors::issue(&s.records, &org, &id, &user.email).await?,
    ))
}

async fn bug(State(s): State<AppState>, h: HeaderMap, Path((org, id)): Thing) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    Ok(Json(errors::bug(&s.records, &org, &id, &user.email).await?))
}

async fn compare(State(s): State<AppState>, h: HeaderMap, Path(org): Place) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(errors::releases(&s.records, &org).await?))
}

/// Asks the internet about every domain, at most once a minute.
pub async fn ask_domains(s: &AppState, net: &Net, org: &str) -> ApiResult<Value> {
    if domains::just_asked(&s.records, org).await? {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "The domains were checked a moment ago. Try again in a minute.",
        ));
    }
    Ok(json!({ "checked": domains::check_all(&s.records, net, org).await? }))
}

async fn check_domains(
    State(s): State<AppState>,
    Extension(net): Extension<Net>,
    h: HeaderMap,
    Path(org): Place,
) -> Answer {
    member(&s, &h, &org).await?;
    Ok(Json(ask_domains(&s, &net, &org).await?))
}

async fn list_keys(State(s): State<AppState>, h: HeaderMap, Path(org): Place) -> Answer {
    let (user, access) = member(&s, &h, &org).await?;
    let items = keys::list(&s.records, &org).await?;
    Ok(Json(
        json!({ "items": items, "canManage": crate::routes::can_manage(&user, &access) }),
    ))
}

async fn make_key(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Place,
    Json(new): Json<NewKey>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = manager(&s, &h, &org).await?;
    let made = keys::create(&s.records, &org, &new, &user.email, user.admin).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn revoke_key(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Thing,
) -> ApiResult<StatusCode> {
    let user = manager(&s, &h, &org).await?;
    keys::revoke(&s.records, &org, &id, &user.email).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn portal_health(State(s): State<AppState>, h: HeaderMap, Path(org): Place) -> Answer {
    platform(&s, &h, &org).await?;
    Ok(Json(portals::all(&s).await))
}
