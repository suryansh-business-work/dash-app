//! Research that repeats: a discovery saved with how often it runs again (every 7, 14, 30 or 90 days). Each one is
//! started for the person who set it up, and only while that person is still a member who may open the CRM: losing
//! access stops their repeats without anybody having to remember them. A minute's sweep starts what is due, moving
//! its next date first so two replicas never start it twice, and keeps the discovery it started or why it could not.

use super::discovery::{self, Request};
use super::service;
use super::{Res, who};
use crate::Crm;
use crate::store;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc, oid::ObjectId};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

pub const REPEATS: &str = "crm_research_repeats";
/// How often a research may repeat, in days.
pub const EVERY_DAYS: [i64; 4] = [7, 14, 30, 90];
/// Repeats an organization may keep.
pub const MOST: u64 = 20;
/// Repeats started by one sweep.
const PER_SWEEP: i64 = 5;
const DAY_MS: i64 = 86_400_000;
const ERROR_MAX: usize = 300;

/// What a person saves: the discovery and how often it runs.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepeatBody {
    pub request: Request,
    #[serde(alias = "every_days")]
    pub every_days: i64,
}

/// A change: how often, paused or not.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChangeBody {
    #[serde(alias = "every_days")]
    pub every_days: Option<i64>,
    pub paused: Option<bool>,
}

fn coll(records: &Records) -> mongodb::Collection<Document> {
    store::coll(&records.db, REPEATS)
}

fn iso(d: Option<DateTime>) -> Value {
    d.and_then(|d| d.try_to_rfc3339_string().ok())
        .map_or(Value::Null, Value::String)
}

fn bad(field: &str, message: &str) -> ApiError {
    ApiError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        message: format!("{message}."),
        extra: Some(("fields", json!({ field: message }))),
    }
}

fn days_ok(days: i64) -> ApiResult<i64> {
    if EVERY_DAYS.contains(&days) {
        Ok(days)
    } else {
        Err(bad("everyDays", "Repeat every 7, 14, 30 or 90 days"))
    }
}

/// A repeat as the page and the tools show it.
pub fn view(d: &Document) -> Value {
    let request: Value = d
        .get_str("request")
        .ok()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let paused = d.get_bool("paused").unwrap_or(false);
    json!({
        "id": d.get_object_id("_id").map(|o| o.to_hex()).unwrap_or_default(),
        "label": d.get_str("label").unwrap_or_default(),
        "request": request,
        "everyDays": d.get_i64("everyDays").unwrap_or(0),
        "paused": paused,
        "nextRunAt": if paused { Value::Null } else { iso(d.get_datetime("nextRunAt").ok().copied()) },
        "lastRunAt": iso(d.get_datetime("lastRunAt").ok().copied()),
        "lastJob": d.get_str("lastJob").ok(),
        "lastError": d.get_str("lastError").unwrap_or_default(),
        "createdBy": d.get_str("createdBy").unwrap_or_default(),
        "createdAt": iso(d.get_datetime("createdAt").ok().copied()),
    })
}

/// Every repeat of the organization, the next one due first.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = coll(records)
        .find(doc! { "org": org })
        .sort(doc! { "paused": 1, "nextRunAt": 1 })
        .limit(i64::try_from(MOST).unwrap_or(20))
        .await?
        .try_collect()
        .await?;
    Ok(
        json!({ "repeats": rows.iter().map(view).collect::<Vec<_>>(), "everyDays": EVERY_DAYS, "most": MOST }),
    )
}

/// Whether `email` may still start research in the organization: a member with the CRM among their portals.
pub async fn may_start(records: &Records, org: &str, email: &str) -> ApiResult<bool> {
    let members = tenancy::members(&records.db, org).await?;
    Ok(members.iter().any(|m| {
        m.email.eq_ignore_ascii_case(email)
            && (matches!(m.role.as_str(), "owner" | "admin")
                || m.portals.iter().any(|p| p == "crm"))
    }))
}

/// Saves a repeat of a discovery. The request is checked like a discovery's; the first run is one period away.
pub async fn create(records: &Records, org: &str, by: &str, b: RepeatBody) -> ApiResult<Value> {
    let days = days_ok(b.every_days)?;
    let mut r = b.request;
    let types = service::lead_types(records, org);
    if let Some((field, message)) = discovery::check(&r, &types).into_iter().next() {
        return Err(bad(field, &message));
    }
    if !may_start(records, org, by).await? {
        return Err(ApiError::forbidden(
            "Only a member of the organization can repeat research: it runs as the person who sets it up.",
        ));
    }
    if coll(records).count_documents(doc! { "org": org }).await? >= MOST {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("An organization keeps at most {MOST} repeating researches. Delete one first."),
        ));
    }
    if r.lead_type.is_empty() {
        r.lead_type = types.first().map(|(v, _)| v.clone()).unwrap_or_default();
    }
    let word = service::type_label(records, org, &r.lead_type);
    let target = r.target_count.unwrap_or(discovery::TARGET_DEFAULT);
    let id = ObjectId::new();
    let now = store::now_ms();
    let row = doc! {
        "_id": id, "org": org, "label": discovery::label(target, &word, &r),
        "request": serde_json::to_string(&r).map_err(|e| ApiError::internal(&e))?,
        "everyDays": days, "paused": false, "nextRunAt": DateTime::from_millis(now + days * DAY_MS),
        "lastError": "", "createdBy": by, "createdAt": DateTime::from_millis(now),
    };
    coll(records).insert_one(row.clone()).await?;
    Ok(view(&row))
}

async fn mine(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    let oid =
        ObjectId::parse_str(id).map_err(|_| ApiError::not_found("No such repeating research."))?;
    coll(records)
        .find_one(doc! { "_id": oid, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("No such repeating research."))
}

fn owner_or_manager(d: &Document, email: &str, manager: bool) -> ApiResult<()> {
    if manager
        || d.get_str("createdBy")
            .is_ok_and(|c| c.eq_ignore_ascii_case(email))
    {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "Only the person who set this up, or an owner or admin, can change it.",
        ))
    }
}

/// Changes how often a repeat runs, or pauses and resumes it. A new period or a resume counts from now.
pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
    manager: bool,
    b: ChangeBody,
) -> ApiResult<Value> {
    let d = mine(records, org, id).await?;
    owner_or_manager(&d, email, manager)?;
    let mut set = Document::new();
    let days = match b.every_days {
        Some(n) => {
            set.insert("everyDays", days_ok(n)?);
            Some(n)
        }
        None => None,
    };
    if let Some(p) = b.paused {
        set.insert("paused", p);
    }
    if days.is_some() || b.paused == Some(false) {
        let every = days.unwrap_or_else(|| d.get_i64("everyDays").unwrap_or(7));
        set.insert(
            "nextRunAt",
            DateTime::from_millis(store::now_ms() + every * DAY_MS),
        );
    }
    if set.is_empty() {
        return Ok(view(&d));
    }
    coll(records)
        .update_one(
            doc! { "_id": d.get("_id").cloned(), "org": org },
            doc! { "$set": set },
        )
        .await?;
    Ok(view(&mine(records, org, id).await?))
}

/// Deletes a repeat; the discoveries it started stay.
pub async fn delete(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
    manager: bool,
) -> ApiResult<Value> {
    let d = mine(records, org, id).await?;
    owner_or_manager(&d, email, manager)?;
    coll(records)
        .delete_one(doc! { "_id": d.get("_id").cloned(), "org": org })
        .await?;
    Ok(json!({ "deleted": true }))
}

/// Starts one repeat now: what to keep of it.
async fn run_one(crm: &Crm, records: &Records, d: &Document) -> Document {
    let org = d.get_str("org").unwrap_or_default();
    let by = d.get_str("createdBy").unwrap_or_default();
    let r: Option<Request> = d
        .get_str("request")
        .ok()
        .and_then(|s| serde_json::from_str(s).ok());
    let started = async {
        if !may_start(records, org, by).await? {
            return Err(ApiError::forbidden(
                "The person who set this up can no longer open the CRM here. Set it up again to carry on.",
            ));
        }
        let r = r.ok_or_else(|| ApiError::bad_request("The saved research could not be read. Set it up again."))?;
        discovery::start(crm, records, org, by, r).await
    }
    .await;
    let now = DateTime::from_millis(store::now_ms());
    match started {
        Ok(v) => {
            doc! { "lastRunAt": now, "lastError": "", "lastJob": v["job"]["id"].as_str().unwrap_or_default() }
        }
        Err(e) => {
            doc! { "lastRunAt": now, "lastError": e.message.chars().take(ERROR_MAX).collect::<String>() }
        }
    }
}

/// Starts every repeat that is due (at most five a sweep). Its next date moves first, so it never starts twice.
pub async fn sweep(crm: &Crm, records: &Records, now: i64) -> ApiResult<usize> {
    let due: Vec<Document> = coll(records)
        .find(doc! { "paused": false, "nextRunAt": { "$lte": DateTime::from_millis(now) } })
        .sort(doc! { "nextRunAt": 1 })
        .limit(PER_SWEEP)
        .await?
        .try_collect()
        .await?;
    let mut started = 0;
    for d in &due {
        let every = d.get_i64("everyDays").unwrap_or(7);
        let claimed = coll(records)
            .update_one(
                doc! { "_id": d.get("_id").cloned(), "nextRunAt": d.get("nextRunAt").cloned() },
                doc! { "$set": { "nextRunAt": DateTime::from_millis(now + every * DAY_MS) } },
            )
            .await?;
        if claimed.modified_count == 0 {
            continue;
        }
        let kept = run_one(crm, records, d).await;
        coll(records)
            .update_one(doc! { "_id": d.get("_id").cloned() }, doc! { "$set": kept })
            .await?;
        started += 1;
    }
    Ok(started)
}

pub fn schedule(crm: Arc<Crm>) -> Schedule {
    Schedule::every(
        "crm.research-repeats",
        Duration::from_secs(60),
        move |records| {
            let crm = crm.clone();
            async move {
                sweep(&crm, &records, store::now_ms())
                    .await
                    .map(|_| ())
                    .map_err(|e| e.message)
            }
        },
    )
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/crm/research/repeats",
            get(list_route).post(create_route),
        )
        .route(
            "/o/{org}/crm/research/repeats/{id}",
            put(change_route).delete(delete_route),
        )
}

async fn list_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(list(&state.records, &org).await?))
}

async fn create_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<RepeatBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(create(&state.records, &org, &w.email, b).await?))
}

async fn change_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ChangeBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        change(&state.records, &org, &id, &w.email, w.manager, b).await?,
    ))
}

async fn delete_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        delete(&state.records, &org, &id, &w.email, w.manager).await?,
    ))
}
