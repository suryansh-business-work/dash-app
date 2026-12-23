//! The Analytics API (under /api, behind the engine's write guard).
//!
//! `POST /api/analytics/ingest` takes events from an organization's own apps and servers, signed with an ingestion
//! key. Everything else is read by the portal's pages: the product views (computed from stored events and sessions),
//! the business dashboards, ingestion keys, alert checks and the mail schedule.

use crate::access::{self, Right, holder};
use crate::alerts;
use crate::audit;
use crate::boards;
use crate::bulk;
use crate::dashboards;
use crate::departments;
use crate::erase;
use crate::explain;
use crate::explorer;
use crate::google;
use crate::habits;
use crate::health;
use crate::ingest::{self, PLATFORMS};
use crate::insights;
use crate::installs;
use crate::intake;
use crate::jobs;
use crate::known;
use crate::live;
use crate::mails::{self, Schedule};
use crate::metrics::Viewer;
use crate::notes;
use crate::paths;
use crate::period::{self, PeriodQuery, Window, day_key, iso};
use crate::plan;
use crate::planner;
use crate::predictions;
use crate::product::{self, Ev};
use crate::readers;
use crate::reports;
use crate::settings::{self, Settings};
use crate::storage;
use crate::store::{self, EVENTS, KEYS, Narrow, SESSIONS};
use crate::targets;
use crate::team_targets;
use crate::technical;
use crate::traffic;
use crate::{components, heatmap};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::tenancy::OrgAccess;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// What the right to people lets somebody do, for a refusal.
pub const PEOPLE: &str = "single people, their visits and events";

pub const KEY_PREFIX: &str = "pak_";

/// Ingestion, called by browsers and apps on the organization's own sites: exempt from the write guard, with CORS
/// (the engine's `Extension::public_routes`), because the key in `x-analytics-key` is what authenticates it.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/analytics/ingest", post(intake::ingest_batch))
        .route("/analytics/site", get(google::site))
        .merge(installs::public_router())
        .merge(crate::recordings::public_router())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/keys", get(keys).post(create_key))
        .route("/o/{org}/analytics/keys/{id}/revoke", post(revoke_key))
        .route(
            "/o/{org}/analytics/settings",
            get(tracking_settings).put(save_tracking_settings),
        )
        .route("/o/{org}/analytics/traffic", get(traffic_report))
        .route("/o/{org}/analytics/live", get(live_view))
        .route("/o/{org}/analytics/product", get(product_overview))
        .route("/o/{org}/analytics/events", get(events))
        .route("/o/{org}/analytics/sessions", get(sessions))
        .route("/o/{org}/analytics/sessions/{id}", get(session))
        .route("/o/{org}/analytics/screens", get(screens))
        .route("/o/{org}/analytics/elements", get(elements))
        .route("/o/{org}/analytics/funnel", post(funnel))
        .route("/o/{org}/analytics/funnel-steps", get(funnel_steps))
        .route("/o/{org}/analytics/retention", get(retention))
        .route("/o/{org}/analytics/time-spent", get(time_spent))
        .route("/o/{org}/analytics/users", get(users))
        .route("/o/{org}/analytics/users/{actor}", get(user_profile))
        .route("/o/{org}/analytics/board/{area}", get(board))
        .route("/o/{org}/analytics/alerts/state", get(alert_state))
        .route("/o/{org}/analytics/alerts/{id}/check", post(check_alert))
        .route(
            "/o/{org}/analytics/mail-settings",
            get(mail_settings).put(save_mail_settings),
        )
        .route("/o/{org}/analytics/mail-state", get(mail_state))
        .route(
            "/o/{org}/analytics/mail-subscribers/{id}/send",
            post(send_mail),
        )
        .merge(access::router())
        .merge(readers::router())
        .merge(jobs::router())
        .merge(storage::router())
        .merge(bulk::router())
        .merge(installs::router())
        .merge(plan::router())
        .merge(predictions::router())
        .merge(explorer::router())
        .merge(paths::router())
        .merge(health::router())
        .merge(heatmap::router())
        .merge(components::router())
        .merge(erase::router())
        .merge(targets::router())
        .merge(team_targets::router())
        .merge(planner::router())
        .merge(reports::router())
        .merge(dashboards::router())
        .merge(insights::router())
        .merge(explain::router())
        .merge(notes::router())
        .merge(crate::outside::router())
        .merge(crate::own_use::router())
        .merge(crate::recordings::router())
}

pub fn can_manage(user: &User, access: &OrgAccess) -> bool {
    user.admin || matches!(access.role.as_str(), "owner" | "admin")
}

/// Whether the caller may look at single people here (access.rs).
async fn sees_people(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<bool> {
    let (user, access) = state.org(headers, org).await?;
    access::people(&state.records.db, org, &user, &access).await
}

/// An answer without its lists of people: a list whose rows say who they are about is emptied.
fn without_people(mut v: Value) -> Value {
    match &mut v {
        Value::Array(rows) if rows.iter().any(|r| r.get("actor").is_some()) => rows.clear(),
        Value::Array(rows) => {
            for r in rows {
                *r = without_people(r.take());
            }
        }
        Value::Object(of) => {
            for (key, r) in of.iter_mut() {
                // Who pressed an element, as counts by person.
                *r = match r.take() {
                    Value::Array(_) if key == "people" => json!([]),
                    other => without_people(other),
                };
            }
        }
        _ => {}
    }
    v
}

/// The caller, when they are an owner or admin; else a refusal that says what only those can do.
pub async fn manager(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    what: &str,
) -> ApiResult<User> {
    let (user, access) = state.org(headers, org).await?;
    if !can_manage(&user, &access) {
        return Err(ApiError::forbidden(format!(
            "Only the organization's owners and admins can {what}."
        )));
    }
    Ok(user)
}

pub fn hash_key(key: &str) -> String {
    hex::encode(Sha256::digest(key.as_bytes()))
}

/// A new ingestion key: shown once, stored only as its hash.
pub fn new_key() -> String {
    format!(
        "{KEY_PREFIX}{}{}",
        store::uuid_like(),
        &store::uuid_like()[..8]
    )
}

pub fn window_json(w: &Window) -> Value {
    json!({ "from": iso(w.from), "to": iso(w.to), "days": w.days, "granularity": w.granularity.name(), "buckets": w.buckets, "offset": w.offset, "compare": if w.year_before { "year" } else { "previous" } })
}

/// The period and narrowing a page asked for, its days cut in the organization's time zone when it chose one.
pub async fn scope(db: &Database, org: &str, q: &PeriodQuery) -> ApiResult<(Window, Narrow)> {
    let mut q = q.clone();
    if let Some(own) = settings::load(db, org).await?.utc_offset_minutes {
        q.offset = Some(own);
    }
    scope_at(&q, store::now())
}

fn scope_at(q: &PeriodQuery, now: i64) -> ApiResult<(Window, Narrow)> {
    let w = period::resolve(q, now).map_err(ApiError::bad_request)?;
    let platform = q.platform.clone().filter(|p| !p.is_empty() && p != "all");
    if let Some(p) = &platform
        && !PLATFORMS.contains(&p.as_str())
    {
        return Err(ApiError::bad_request(
            "Choose a platform: web, mweb, ios, android, desktop or server.",
        ));
    }
    let app_version = q.app_version.clone().filter(|v| !v.trim().is_empty());
    Ok((
        w,
        Narrow {
            platform,
            app_version,
        },
    ))
}

// ---- Keys ----

fn key_json(d: &Document) -> Value {
    let at = |k: &str| {
        d.get_datetime(k)
            .ok()
            .and_then(|t| t.try_to_rfc3339_string().ok())
    };
    json!({
        "id": d.get_str("_id").unwrap_or_default(),
        "sourceId": d.get_str("sourceId").unwrap_or_default(),
        "prefix": d.get_str("prefix").unwrap_or_default(),
        "createdBy": d.get_str("createdBy").unwrap_or_default(),
        "createdAt": at("createdAt"),
        "lastUsedAt": at("lastUsedAt"),
        "revokedAt": at("revokedAt"),
    })
}

async fn keys(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, "see ingestion keys").await?;
    let rows: Vec<Document> = store::coll(&state.records.db, KEYS)
        .find(doc! { "orgId": &org })
        .sort(doc! { "createdAt": -1 })
        .await?
        .try_collect()
        .await?;
    Ok(Json(
        json!({ "keys": rows.iter().map(key_json).collect::<Vec<_>>() }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyBody {
    #[serde(default)]
    source_id: String,
}

async fn create_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<KeyBody>,
) -> ApiResult<Response> {
    let user = manager(&state, &headers, &org, "create ingestion keys").await?;
    let source = body.source_id.trim();
    let live = if source.is_empty() {
        None
    } else {
        state
            .records
            .get(&org, "sources", source)
            .await?
            .filter(|s| s.deleted_at.is_none())
    };
    if live.is_none() {
        let mut e = FieldErrors::new();
        e.insert("sourceId".into(), "Choose a source.".into());
        return Err(ApiError::invalid(e));
    }
    let key = new_key();
    let id = store::uuid_like();
    let d = doc! {
        "_id": &id, "orgId": &org, "sourceId": source, "prefix": &key[..12], "hash": hash_key(&key),
        "createdAt": DateTime::now(), "createdBy": &user.email, "revokedAt": Bson::Null, "lastUsedAt": Bson::Null,
    };
    store::coll(&state.records.db, KEYS).insert_one(&d).await?;
    let told = json!({ "source": source, "prefix": &key[..12] });
    audit_key(&state, &org, &user, "created", &id, told).await;
    let mut out = key_json(&d);
    out["key"] = Value::String(key);
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

async fn audit_key(state: &AppState, org: &str, by: &User, did: &str, id: &str, told: Value) {
    let what = format!("ingestion-keys.{did}");
    let about = (id, "Ingestion key");
    audit::publish(&state.records, org, &by.email, &what, about, told).await;
}

async fn revoke_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, "revoke ingestion keys").await?;
    let r = store::coll(&state.records.db, KEYS)
        .update_one(
            doc! { "_id": &id, "orgId": &org, "revokedAt": Bson::Null },
            doc! { "$set": { "revokedAt": DateTime::now() } },
        )
        .await?;
    if r.matched_count == 0 {
        return Err(ApiError::not_found(
            "No such key, or it is already revoked.",
        ));
    }
    audit_key(&state, &org, &user, "revoked", &id, json!({})).await;
    Ok(Json(json!({ "revoked": true })))
}

// ---- Tracking settings ----

async fn tracking_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Settings>> {
    state.org(&headers, &org).await?;
    Ok(Json(settings::load(&state.records.db, &org).await?))
}

async fn save_tracking_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    let user = holder(&state, &headers, &org, Right::Settings, plan::CHANGE).await?;
    Ok(Json(
        settings::save(&state.records, &org, &user.email, body).await?,
    ))
}

// ---- Visitors ----

/// The traffic report's own choices; every other name in the query is a filter (`country=IN`).
pub async fn traffic_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    credit: &str,
    filters: &traffic::Filters,
) -> ApiResult<Value> {
    let first_touch = match credit {
        "" | "last" => false,
        "first" => true,
        _ => {
            return Err(ApiError::bad_request(
                "Credit goals to the first or last visit.",
            ));
        }
    };
    traffic::check_filters(filters)?;
    let (w, narrow) = scope(db, org, q).await?;
    let goal_events = settings::load(db, org).await?.goal_events;
    let ask = traffic::Ask {
        narrow: &narrow,
        filters,
        goal_events: &goal_events,
        first_touch,
    };
    let mut out = traffic::report(db, org, &w, &ask).await?;
    out["window"] = window_json(&w);
    Ok(out)
}

#[derive(Deserialize, Default)]
struct CreditQuery {
    #[serde(default)]
    credit: String,
}

async fn traffic_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(c): Query<CreditQuery>,
    Query(all): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    let filters = all
        .into_iter()
        .filter(|(k, _)| traffic::DIMENSIONS.iter().any(|(d, _)| d == k))
        .collect();
    let db = &state.records.db;
    Ok(Json(traffic_of(db, &org, &q, &c.credit, &filters).await?))
}

async fn live_view(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<Value>> {
    let people = sees_people(&state, &headers, &org).await?;
    let db = &state.records.db;
    let (_, narrow) = scope(db, &org, &q).await?;
    let all = live::now_active(db, &org, &narrow, store::now()).await?;
    Ok(Json(if people { all } else { without_people(all) }))
}

// ---- Product ----

async fn product_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(
        product_overview_of(&state.records.db, &org, &q).await?,
    ))
}

pub async fn product_overview_of(db: &Database, org: &str, q: &PeriodQuery) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let (_, evs, sessions, owners, truncated) =
        boards::product_figures(db, org, w.from, w.to, &narrow).await?;
    let (before, ..) = boards::product_figures(db, org, w.prev_from, w.prev_to, &narrow).await?;
    let overview = product::overview(&evs, &sessions, before.clone(), &owners, &w);
    let people: Vec<String> = evs
        .iter()
        .map(|e| product::actor(e, &owners))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let returning = store::seen_before(db, org, &people, w.from).await?.len();
    let goals = settings::load(db, org).await?.goal_events;
    let (rhythm, capped) = habits::load(db, org, &w, &narrow, &goals).await?;
    let set = targets::of_org(db, org).await?;
    let mut tiles = json!(boards::product_tiles(&overview.now, &before));
    let mut habits = json!(rhythm);
    targets::attach(&mut tiles, &set, w.days);
    targets::attach(&mut habits, &set, w.days);
    let truncated = truncated || capped;
    Ok(json!({
        "window": window_json(&w),
        "overview": overview,
        "tiles": tiles,
        "habits": habits,
        "newUsers": people.len() - returning,
        "returningUsers": returning,
        "truncated": truncated,
    }))
}

#[derive(Deserialize, Default)]
struct NameQuery {
    #[serde(default)]
    name: Option<String>,
}

async fn events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(n): Query<NameQuery>,
) -> ApiResult<Json<Value>> {
    let people = sees_people(&state, &headers, &org).await?;
    let all = events_of(&state.records.db, &org, &q, n.name).await?;
    Ok(Json(if people { all } else { without_people(all) }))
}

pub async fn events_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    name: Option<String>,
) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let (evs, truncated) =
        store::events_between(db, org, w.from, w.to, &narrow, Document::new()).await?;
    let owners = store::owners_for(db, org, &evs).await?;
    let mut rows: HashMap<&str, (i64, HashSet<String>, i64)> = HashMap::new();
    for e in &evs {
        let r = rows.entry(e.name.as_str()).or_default();
        r.0 += 1;
        r.1.insert(product::actor(e, &owners));
        r.2 = r.2.max(e.at);
    }
    let everyone = evs
        .iter()
        .map(|e| product::actor(e, &owners))
        .collect::<HashSet<_>>()
        .len();
    // The share of the period's people who did it: how much a feature is used.
    let mut list: Vec<Value> = rows
        .into_iter()
        .map(|(name, (count, people, last))| {
            json!({ "name": name, "count": count, "people": people.len(), "lastAt": iso(last),
                "adoption": period::rate(people.len() as f64, everyone as f64) })
        })
        .collect();
    list.sort_by(|a, b| {
        b["count"]
            .as_i64()
            .cmp(&a["count"].as_i64())
            .then(a["name"].as_str().cmp(&b["name"].as_str()))
    });
    let selected = name.filter(|s| !s.is_empty());
    let series = selected
        .as_ref()
        .map(|name| product::count_series(evs.iter().filter(|e| &e.name == name), &owners, &w));
    let recent: Vec<Value> = selected
        .as_ref()
        .map(|name| {
            evs.iter()
                .rev()
                .filter(|e| &e.name == name)
                .take(50)
                .map(|e| ev_json(e, &owners))
                .collect()
        })
        .unwrap_or_default();
    Ok(
        json!({ "window": window_json(&w), "events": list, "people": everyone, "series": series, "recent": recent, "truncated": truncated }),
    )
}

pub fn ev_json(e: &Ev, owners: &HashMap<String, String>) -> Value {
    json!({
        "name": e.name, "at": iso(e.at), "actor": product::actor(e, owners), "userId": e.user, "deviceId": e.device,
        "sessionId": e.session, "platform": e.platform, "appVersion": e.app_version, "screenName": e.screen,
        "previousScreen": e.previous, "elementId": e.element_id, "elementName": e.element_name, "elementType": e.element_type,
        "durationMs": e.duration,
    })
}

pub fn sess_json(s: &product::Sess, owners: &HashMap<String, String>) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
    v["startedAt"] = json!(iso(s.started));
    v["endedAt"] = json!(iso(s.ended));
    v["timeMs"] = json!(s.time());
    v["actor"] = json!(product::actor_of(s.user.as_deref(), &s.device, owners));
    v
}

/// Which sessions the list shows, a page at a time.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionQuery {
    /// errors, frustration or any: only the visits with that problem.
    pub problem: Option<String>,
    /// A person's id, or a visitor (`d:<device>`).
    pub person: Option<String>,
    pub page: Option<u64>,
    pub page_size: Option<i64>,
}

async fn sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(s): Query<SessionQuery>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::People, PEOPLE).await?;
    Ok(Json(sessions_of(&state.records.db, &org, &q, &s).await?))
}

/// The visits of one person: theirs, or a signed-out device's own.
pub fn person_filter(actor: &str) -> Document {
    if product::is_visitor(actor) {
        doc! { "deviceId": &actor[2..], "userId": Bson::Null }
    } else {
        doc! { "userId": actor }
    }
}

/// Which visits a period, a person and a kind of problem mean: the period and the filter.
pub async fn sessions_filter(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    person: Option<&str>,
    problem: Option<&str>,
) -> ApiResult<(Value, Document)> {
    let (w, narrow) = scope(db, org, q).await?;
    let mut f = doc! { "orgId": org, "startedAt": { "$gte": DateTime::from_millis(w.from), "$lt": DateTime::from_millis(w.to) } };
    narrow.apply(&mut f);
    if let Some(who) = person.filter(|p| !p.is_empty()) {
        f.extend(person_filter(who));
    }
    let (errors, frustrated) = (
        doc! { "errorCount": { "$gt": 0 } },
        doc! { "frustrationCount": { "$gt": 0 } },
    );
    match problem.unwrap_or_default() {
        "" => {}
        "errors" => f.extend(errors),
        "frustration" => f.extend(frustrated),
        "any" => {
            f.insert("$or", vec![errors, frustrated]);
        }
        _ => {
            return Err(ApiError::bad_request(
                "Choose a problem: errors, frustration or any.",
            ));
        }
    }
    Ok((window_json(&w), f))
}

pub async fn sessions_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    s: &SessionQuery,
) -> ApiResult<Value> {
    let (window, f) =
        sessions_filter(db, org, q, s.person.as_deref(), s.problem.as_deref()).await?;
    let page = s.page.unwrap_or(1).clamp(1, 100_000);
    let size = s.page_size.unwrap_or(25).clamp(1, 100);
    let c = store::coll(db, SESSIONS);
    let total = c.count_documents(f.clone()).await?;
    let rows: Vec<Document> = c
        .find(f)
        .sort(doc! { "startedAt": -1, "_id": -1 })
        .skip((page - 1) * size.unsigned_abs())
        .limit(size)
        .await?
        .try_collect()
        .await?;
    let list: Vec<product::Sess> = rows.iter().map(store::sess_of).collect();
    let owners = store::session_owners(db, org, &list).await?;
    Ok(json!({
        "window": window,
        "total": total,
        "sessions": list.iter().map(|s| sess_json(s, &owners)).collect::<Vec<_>>(),
    }))
}

async fn session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::People, PEOPLE).await?;
    let db = &state.records.db;
    let found = store::coll(db, SESSIONS)
        .find_one(doc! { "orgId": &org, "sessionId": &id })
        .await?;
    let Some(found) = found else {
        return Err(ApiError::not_found("No such session."));
    };
    let s = store::sess_of(&found);
    let rows: Vec<Document> = store::coll(db, EVENTS)
        .find(doc! { "orgId": &org, "sessionId": &id })
        .sort(doc! { "occurredAt": 1 })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    let evs: Vec<Ev> = rows.iter().map(store::ev_of).collect();
    let owners = store::owners_for(db, &org, &evs).await?;
    Ok(Json(json!({
        "session": sess_json(&s, &owners),
        "events": evs.iter().map(|e| ev_json(e, &owners)).collect::<Vec<_>>(),
    })))
}

async fn screens(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(n): Query<NameQuery>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(screens_of(&state.records.db, &org, &q, n.name).await?))
}

pub async fn screens_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    name: Option<String>,
) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let (evs, truncated) =
        store::events_between(db, org, w.from, w.to, &narrow, Document::new()).await?;
    let (sessions, capped) =
        store::sessions_between(db, org, w.from, w.to, &narrow, Document::new()).await?;
    let truncated = truncated || capped;
    let owners = store::owners_for(db, org, &evs).await?;
    let detail = name
        .filter(|s| !s.is_empty())
        .map(|name| product::screen_detail(&name, &evs, &owners, &w));
    Ok(json!({
        "window": window_json(&w),
        "screens": product::screen_rows(&evs, &sessions, &owners),
        "detail": detail,
        "truncated": truncated,
    }))
}

/// One element to open: its key (id or label) and the screen it is on.
#[derive(Debug, Deserialize, Default)]
pub struct ElementQuery {
    #[serde(default)]
    pub element: Option<String>,
    #[serde(default)]
    pub screen: Option<String>,
}

async fn elements(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(e): Query<ElementQuery>,
) -> ApiResult<Json<Value>> {
    let people = sees_people(&state, &headers, &org).await?;
    let all = elements_of(&state.records.db, &org, &q, Some(e)).await?;
    Ok(Json(if people { all } else { without_people(all) }))
}

pub async fn elements_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    one: Option<ElementQuery>,
) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let (evs, truncated) =
        store::events_between(db, org, w.from, w.to, &narrow, Document::new()).await?;
    let owners = store::owners_for(db, org, &evs).await?;
    let clicks = evs.iter().filter(|e| e.name == ingest::ELEMENT_CLICK);
    let detail = one.and_then(|o| {
        let key = o.element.filter(|k| !k.is_empty())?;
        let screen = o.screen.unwrap_or_default();
        Some(product::element_detail((&key, &screen), &evs, &owners, &w))
    });
    Ok(json!({
        "detail": detail,
        "window": window_json(&w),
        "elements": product::element_rows(&evs, &owners),
        "series": product::count_series(clicks, &owners, &w),
        "truncated": truncated,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunnelBody {
    #[serde(default)]
    pub steps: String,
    #[serde(default)]
    pub window_days: Option<f64>,
}

async fn funnel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Json(body): Json<FunnelBody>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(funnel_of(&state.records.db, &org, &q, &body).await?))
}

pub async fn funnel_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    body: &FunnelBody,
) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let steps = product::parse_steps(&body.steps);
    if let Err(message) = product::check_steps(&steps) {
        let mut e = FieldErrors::new();
        e.insert("steps".into(), message);
        return Err(ApiError::invalid(e));
    }
    let days = body.window_days.unwrap_or(7.0);
    if !(days > 0.0 && days <= 30.0) {
        let mut e = FieldErrors::new();
        e.insert("windowDays".into(), "Allow 1 to 30 days to finish.".into());
        return Err(ApiError::invalid(e));
    }
    let window_ms = (days * period::DAY_MS as f64) as i64;
    // A journey begun in the period may finish after it.
    let until = (w.to + window_ms).min(store::now());
    let (evs, truncated) =
        store::events_between(db, org, w.from, until, &narrow, Document::new()).await?;
    let owners = store::owners_for(db, org, &evs).await?;
    let people = product::times_by_person(&evs, &steps, &owners);
    let result = product::compute_funnel(people.values(), steps.len(), w.from, w.to, window_ms);
    let span = (w.from, w.to, window_ms);
    let after = paths::after_stopping(&evs, &steps, &people, &owners, span);
    Ok(json!({
        "window": window_json(&w), "steps": steps, "result": result,
        // Per step: where the people who stopped there went next, "" for nowhere.
        "afterStopping": after,
        "truncated": truncated,
    }))
}

/// The days a step is looked for in.
const STEP_DAYS: i64 = 30;

/// What a funnel can be made of: every event, screen and element of the last 30 days, the most used first, and
/// funnels that need no making, from the organization's own goals.
pub async fn funnel_steps_of(db: &Database, org: &str) -> ApiResult<Value> {
    let since = DateTime::from_millis(store::now() - STEP_DAYS * period::DAY_MS);
    let top =
        async |filter: Document, by: Document| -> Result<Vec<Document>, mongodb::error::Error> {
            let mut f = doc! { "orgId": org, "occurredAt": { "$gte": since } };
            f.extend(filter);
            store::coll(db, EVENTS)
                .aggregate([
                    doc! { "$match": f },
                    doc! { "$group": { "_id": by, "count": { "$sum": 1 } } },
                    doc! { "$sort": { "count": -1, "_id": 1 } },
                    doc! { "$limit": 200 },
                ])
                .await?
                .try_collect()
                .await
        };
    let events = top(doc! {}, doc! { "v": "$eventName" }).await?;
    let screens = top(
        doc! { "eventName": ingest::SCREEN_VIEW, "screenName": { "$gt": "" } },
        doc! { "v": "$screenName" },
    )
    .await?;
    let clicks = top(
        doc! { "eventName": ingest::ELEMENT_CLICK },
        doc! { "s": "$screenName", "i": "$elementId", "n": "$elementName", "t": "$elementType" },
    )
    .await?;
    let named = |rows: &[Document], kind: &str| -> Vec<Value> {
        rows.iter()
            .filter_map(|r| {
                let v = r.get_document("_id").ok()?.get_str("v").ok()?;
                Some(json!({ "step": format!("{kind}:{v}"), "label": v, "count": store::int(r, "count") }))
            })
            .collect()
    };
    let pressed: Vec<Value> = clicks
        .iter()
        .filter_map(|r| {
            let id = r.get_document("_id").ok()?;
            let e = Ev {
                element_id: store::s(id, "i"),
                element_name: store::s(id, "n"),
                element_type: store::s(id, "t"),
                ..Ev::default()
            };
            let (screen, key) = (store::s(id, "s"), e.element_key());
            if key.is_empty() {
                return None;
            }
            let label = if e.element_name.is_empty() { key } else { &e.element_name };
            Some(json!({ "step": format!("element:{screen}|{key}"), "label": format!("{label} ({screen})"), "count": store::int(r, "count") }))
        })
        .collect();
    let goals = settings::load(db, org).await?.goal_events;
    let visit = format!("event:{}", ingest::SCREEN_VIEW);
    let mut ready: Vec<Value> = goals
        .iter()
        .map(|g| json!({ "name": format!("A visit to {}", g.replace('_', " ")), "steps": [&visit, format!("event:{g}")] }))
        .collect();
    if goals.len() > 1 {
        let all: Vec<String> = std::iter::once(visit.clone())
            .chain(goals.iter().map(|g| format!("event:{g}")))
            .take(product::MAX_STEPS)
            .collect();
        ready.push(json!({ "name": "A visit through every goal", "steps": all }));
    }
    Ok(json!({
        "events": named(&events, "event"), "screens": named(&screens, "screen"), "elements": pressed, "ready": ready,
    }))
}

async fn funnel_steps(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(funnel_steps_of(&state.records.db, &org).await?))
}

#[derive(Deserialize, Default)]
pub struct RetentionQuery {
    #[serde(default)]
    pub basis: Option<String>,
    #[serde(default)]
    pub weekly: Option<bool>,
}

async fn retention(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(r): Query<RetentionQuery>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(retention_of(&state.records.db, &org, &q, &r).await?))
}

pub async fn retention_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    r: &RetentionQuery,
) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let now = store::now();
    let weekly = r.weekly.unwrap_or(false);
    let signed_up = r.basis.as_deref() == Some("signed-up");
    // Cohorts start in the period; their return is read up to today.
    let (evs, truncated) =
        store::events_between(db, org, w.from, now + 1, &narrow, Document::new()).await?;
    let owners = store::owners_for(db, org, &evs).await?;
    let activity = product::actor_days(&evs, &owners, w.offset);
    let (first, last) = (day_key(w.from, w.offset), day_key(w.to - 1, w.offset));
    let starts: HashMap<String, String> = if signed_up {
        let mut s: HashMap<String, String> = HashMap::new();
        for e in evs
            .iter()
            .filter(|e| e.name == boards::SIGN_UP && e.at < w.to)
        {
            if let Some(u) = &e.user {
                s.entry(u.clone())
                    .or_insert_with(|| day_key(e.at, w.offset));
            }
        }
        s
    } else {
        let seen = product::first_seen(&activity, &first, &last);
        let actors: Vec<String> = seen.keys().cloned().collect();
        let earlier = store::seen_before(db, org, &actors, w.from).await?;
        seen.into_iter()
            .filter(|(a, _)| !earlier.contains(a))
            .collect()
    };
    let table = product::compute_retention(&starts, &activity, weekly, &day_key(now, w.offset));
    Ok(json!({ "window": window_json(&w), "retention": table, "truncated": truncated }))
}

async fn time_spent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<Value>> {
    let people = sees_people(&state, &headers, &org).await?;
    let all = time_spent_of(&state.records.db, &org, &q).await?;
    Ok(Json(if people { all } else { without_people(all) }))
}

pub async fn time_spent_of(db: &Database, org: &str, q: &PeriodQuery) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let (sessions, _) =
        store::sessions_between(db, org, w.from, w.to, &narrow, Document::new()).await?;
    let owners = store::session_owners(db, org, &sessions).await?;
    Ok(
        json!({ "window": window_json(&w), "timeSpent": product::time_spent(&sessions, &owners, &w) }),
    )
}

#[derive(Deserialize, Default)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: Option<String>,
}

async fn users(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(s): Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::People, PEOPLE).await?;
    Ok(Json(users_of(&state.records.db, &org, &q, s).await?))
}

pub async fn users_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    s: SearchQuery,
) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let (evs, truncated) =
        store::events_between(db, org, w.from, w.to, &narrow, Document::new()).await?;
    let owners = store::owners_for(db, org, &evs).await?;
    let needle = s.q.unwrap_or_default().trim().to_lowercase();
    let named = known::find(db, org, &needle).await?;
    let mut people: HashMap<String, (i64, HashSet<&str>, i64, i64, &str)> = HashMap::new();
    for e in &evs {
        let a = product::actor(e, &owners);
        let found = needle.is_empty() || named.contains(&a) || a.to_lowercase().contains(&needle);
        if !found {
            continue;
        }
        let p = people
            .entry(a)
            .or_insert((0, HashSet::new(), i64::MAX, 0, ""));
        p.0 += 1;
        p.1.insert(e.session.as_str());
        p.2 = p.2.min(e.at);
        if e.at >= p.3 {
            p.3 = e.at;
            p.4 = e.platform.as_str();
        }
    }
    let mut list: Vec<Value> = people
        .into_iter()
        .map(|(actor, (events, sessions, first, last, platform))| {
            json!({ "actor": actor, "signedIn": !product::is_visitor(&actor), "events": events, "sessions": sessions.len(),
                "firstSeenAt": iso(first), "lastSeenAt": iso(last), "lastPlatform": platform })
        })
        .collect();
    list.sort_by(|a, b| b["lastSeenAt"].as_str().cmp(&a["lastSeenAt"].as_str()));
    let total = list.len();
    list.truncate(200);
    let shown: Vec<String> = list
        .iter()
        .filter_map(|u| u["actor"].as_str().map(str::to_owned))
        .collect();
    let known = known::of(db, org, &shown).await?;
    for u in &mut list {
        u["known"] = json!(u["actor"].as_str().and_then(|a| known.get(a)));
    }
    Ok(json!({ "window": window_json(&w), "total": total, "users": list, "truncated": truncated }))
}

async fn user_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, actor)): Path<(String, String)>,
    Query(q): Query<PeriodQuery>,
    Query(why): Query<access::Why>,
) -> ApiResult<Json<Value>> {
    let user = holder(&state, &headers, &org, Right::People, PEOPLE).await?;
    let db = &state.records.db;
    let reason = access::asked_why(db, &org, &why).await?;
    let profile = profile_of(db, &org, &actor, &q).await?;
    if let Some(reason) = reason {
        let about = (actor.as_str(), "Tracking data of one person");
        let told = json!({ "person": actor, "reason": reason });
        audit::publish(
            &state.records,
            &org,
            &user.email,
            "person-data.opened",
            about,
            told,
        )
        .await;
    }
    Ok(Json(profile))
}

pub async fn profile_of(
    db: &Database,
    org: &str,
    actor: &str,
    q: &PeriodQuery,
) -> ApiResult<Value> {
    let (w, _) = scope(db, org, q).await?;
    let offset = w.offset;
    let now = store::now();
    let who = person_filter(actor);
    // The calendar the profile reads: a year of months, and every day of the last month.
    let from = now - 400 * period::DAY_MS;
    let (list, _) =
        store::sessions_between(db, org, from, now + 1, &Narrow::default(), who.clone()).await?;
    let rows = product::day_rows(&list, offset);
    let app_time = product::member_app_time(&rows, &day_key(now, offset));
    let mut recent = store::coll(db, EVENTS)
        .find({
            let mut f = doc! { "orgId": org };
            f.extend(who);
            f
        })
        .sort(doc! { "occurredAt": -1 })
        .limit(100)
        .await?;
    let mut evs = Vec::new();
    while let Some(d) = recent.try_next().await? {
        evs.push(store::ev_of(&d));
    }
    if list.is_empty() && evs.is_empty() {
        return Err(ApiError::not_found("Nobody by that id has been seen."));
    }
    let owners = HashMap::new();
    let facts = product::facts(&list).map(|f| {
        let mut v = json!(f);
        v["firstSeen"] = json!(iso(f.first_seen));
        v["lastSeen"] = json!(iso(f.last_seen));
        v
    });
    let known = known::of(db, org, &[actor.to_owned()]).await?;
    Ok(json!({
        "actor": actor,
        "known": known.get(actor),
        "signedIn": !product::is_visitor(actor),
        "facts": facts,
        "appTime": app_time,
        "sessions": list.iter().take(20).map(|s| sess_json(s, &owners)).collect::<Vec<_>>(),
        "events": evs.iter().map(|e| ev_json(e, &owners)).collect::<Vec<_>>(),
    }))
}

// ---- Business dashboards ----

#[derive(Deserialize, Default)]
struct SuiteQuery {
    #[serde(default)]
    suite: Option<String>,
}

async fn board(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, area)): Path<(String, String)>,
    Query(q): Query<PeriodQuery>,
    Query(s): Query<SuiteQuery>,
) -> ApiResult<Json<Value>> {
    if technical::is_technical(&area) {
        jobs::team(&state, &headers, &org, technical::REFUSAL).await?;
        return technical::board_of(&state.records.db, &org, &area, &q)
            .await
            .map(Json);
    }
    let (user, access) = state.org(&headers, &org).await?;
    readers::allow(&state.records.db, &org, &Viewer::of(&user, &access), &area).await?;
    if area == "testing" && !user.admin {
        return Err(ApiError::forbidden(
            "Test runs are for dashapp's platform team.",
        ));
    }
    Ok(Json(
        board_of(&state.records.db, &org, &area, &q, s.suite).await?,
    ))
}

/// One dashboard; who may read `testing` is the caller's to check.
pub async fn board_of(
    db: &Database,
    org: &str,
    area: &str,
    q: &PeriodQuery,
    suite: Option<String>,
) -> ApiResult<Value> {
    let (w, _) = scope(db, org, q).await?;
    let now = store::now();
    let suite = suite.filter(|x| !x.is_empty() && x != "all");
    if let Some(x) = &suite
        && !["unit", "e2e", "stress"].contains(&x.as_str())
    {
        return Err(ApiError::bad_request(
            "Choose a suite: unit, e2e or stress.",
        ));
    }
    let b = match area {
        "testing" => boards::testing(db, org, &w, suite.as_deref()).await?,
        other => boards::load(db, org, other, &w, now)
            .await?
            .ok_or_else(|| ApiError::not_found("No such dashboard."))?,
    };
    let mut board = json!(b);
    let set = targets::of_org(db, org).await?;
    targets::attach(&mut board["tiles"], &set, w.days);
    // Where the numbers are other portals' records, they are known only from when Analytics listened.
    let since = departments::since(db, org, area).await?.map(iso);
    Ok(json!({ "window": window_json(&w), "board": board, "since": since }))
}

// ---- Alerts ----

fn state_json(d: &Document) -> (String, Value) {
    let at = |k: &str| {
        d.get_datetime(k)
            .ok()
            .and_then(|t| t.try_to_rfc3339_string().ok())
    };
    let num = |k: &str| d.get_f64(k).ok();
    (
        d.get_str("recordId").unwrap_or_default().to_owned(),
        json!({
            "checkedAt": at("checkedAt"), "notifiedAt": at("notifiedAt"), "status": d.get_str("status").ok(),
            "value": num("value"), "change": num("change"), "error": d.get_str("error").ok(),
        }),
    )
}

async fn alert_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let mut rows = alerts::state_of(&state.records.db, &org).await?;
    if !can_manage(&user, &access) {
        // An alert may watch a dashboard or a portal this person does not open: they see that it tripped, not the
        // number.
        let viewer = Viewer::of(&user, &access);
        let hidden = readers::hidden_alerts(&state.records, &org, &viewer).await?;
        for d in &mut rows {
            if d.get("recordId").is_some_and(|id| hidden.contains(id)) {
                d.insert("value", Bson::Null);
                d.insert("change", Bson::Null);
            }
        }
    }
    Ok(Json(Value::Object(rows.iter().map(state_json).collect())))
}

async fn check_alert(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, "check alerts").await?;
    let alert = state
        .records
        .get(&org, "alerts", &id)
        .await?
        .filter(|a| a.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such alert."))?;
    let link = portal_link(&state, &org);
    let how = (store::now(), true);
    let result = alerts::check(&state.records, &org, &alert, how, &link).await;
    Ok(Json(serde_json::to_value(result).unwrap_or(Value::Null)))
}

// ---- Mails ----

async fn mail_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Schedule>> {
    state.org(&headers, &org).await?;
    Ok(Json(mails::schedule_of(&state.records.db, &org).await?))
}

async fn save_mail_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Schedule>,
) -> ApiResult<Json<Schedule>> {
    let user = manager(&state, &headers, &org, "change the mail schedule").await?;
    mails::save_schedule(&state.records.db, &org, &body).await?;
    let about = ("mails", "Mail schedule");
    let what = "mail-settings.updated";
    audit::publish(&state.records, &org, &user.email, what, about, json!(body)).await;
    Ok(Json(body))
}

async fn mail_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(
        mails::states(&state.records, &org, store::now()).await?,
    ))
}

pub fn portal_link(state: &AppState, org: &str) -> String {
    format!("{}/o/{org}", state.cfg.public_origin.trim_end_matches('/'))
}

async fn send_mail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    manager(&state, &headers, &org, "send analytics mails").await?;
    let sub = state
        .records
        .get(&org, "mail-subscribers", &id)
        .await?
        .filter(|s| s.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such subscriber."))?;
    let delivery = mails::send(
        &state.records,
        &org,
        &sub,
        store::now(),
        &portal_link(&state, &org),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "delivery": delivery }))).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_long_random_and_stored_as_a_hash() {
        let (a, b) = (new_key(), new_key());
        assert!(a.starts_with(KEY_PREFIX));
        assert_eq!(a.len(), KEY_PREFIX.len() + 40);
        assert_ne!(a, b);
        assert_eq!(hash_key(&a).len(), 64);
        assert_eq!(hash_key("pak_x"), hash_key("pak_x"));
        assert_ne!(hash_key(&a), hash_key(&b));
    }

    #[test]
    fn reads_a_scope() {
        let q = PeriodQuery {
            days: Some(7),
            platform: Some("ios".into()),
            ..PeriodQuery::default()
        };
        let (w, n) = scope_at(&q, store::now()).unwrap();
        assert_eq!((w.days, n.platform.as_deref()), (7, Some("ios")));
        let all = PeriodQuery {
            platform: Some("all".into()),
            ..PeriodQuery::default()
        };
        assert_eq!(scope_at(&all, store::now()).unwrap().1.platform, None);
        let bad = PeriodQuery {
            platform: Some("tv".into()),
            ..PeriodQuery::default()
        };
        assert!(scope_at(&bad, store::now()).is_err());
    }
}
