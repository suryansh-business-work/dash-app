//! The portal's own repeating work, for the platform team: what runs and how often, how every run ended, and running
//! one now. The engine keeps the clock (`_schedules`); this keeps the history.

use crate::period::iso;
use crate::store::{self, int, ms, s};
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
use portal_engine::mcp::ToolCall;
use portal_engine::records::Records;
use portal_engine::schedule::{self, SCHEDULES};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

const RUNS: &str = "_job_runs";
/// Who asked for a job's next run, until that run takes it.
const ASKS: &str = "_job_asks";
/// Runs are kept this long.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const PAGE: u64 = 25;
const TEAM_ONLY: &str = "Background jobs are for the platform team.";

pub struct Job {
    pub key: &'static str,
    title: &'static str,
    about: &'static str,
    pub every: Duration,
    /// The longest one run may take.
    pub lease: Duration,
}

pub const NOTICES: Job = Job {
    key: "analytics.notices",
    title: "Alerts and mails",
    about: "Checks every alert that is due, and sends the mails, reports and target reminders that are due.",
    every: Duration::from_secs(5 * 60),
    lease: Duration::from_secs(15 * 60),
};
pub const SWEEP: Job = Job {
    key: "analytics.sweep",
    title: "Old data",
    about: "Deletes events and visits older than each organization keeps them.",
    every: Duration::from_secs(6 * 60 * 60),
    lease: Duration::from_secs(30 * 60),
};
pub const STORAGE: Job = Job {
    key: "analytics.storage",
    title: "Storage count",
    about: "Counts what each organization stores, and warns the ones that come near their limit.",
    every: Duration::from_secs(24 * 60 * 60),
    lease: Duration::from_secs(60 * 60),
};
pub const STORES: Job = Job {
    key: "analytics.stores",
    title: "App stores",
    about: "Reads the newest ratings of the apps in the App Store and Google Play, for every organization that named its apps.",
    every: Duration::from_secs(24 * 60 * 60),
    lease: Duration::from_secs(60 * 60),
};
const ALL: [&Job; 4] = [&NOTICES, &SWEEP, &STORAGE, &STORES];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/jobs", get(list))
        .route("/o/{org}/analytics/jobs/{key}/runs", get(runs))
        .route("/o/{org}/analytics/jobs/{key}/run", post(run))
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, RUNS)
        .create_indexes([
            store::index(doc! { "job": 1, "startedAt": -1 }, false),
            store::gone_after("startedAt", KEPT),
        ])
        .await
        .map(|_| ())
}

async fn begin(db: &Database, key: &str) -> Result<String, mongodb::error::Error> {
    let asked = store::coll(db, ASKS)
        .find_one_and_delete(doc! { "_id": key })
        .await?;
    let id = store::uuid_like();
    store::coll(db, RUNS)
        .insert_one(doc! {
            "_id": &id, "job": key, "startedAt": DateTime::now(), "finishedAt": Bson::Null, "outcome": "running",
            "detail": "", "by": asked.map(|d| s(&d, "by")).unwrap_or_default(),
        })
        .await?;
    Ok(id)
}

/// Runs `work` as one run of the job, with its outcome in the history. A history that cannot be written never stops
/// the work itself.
pub async fn booked<F>(records: &Records, job: &Job, work: F) -> Result<(), String>
where
    F: Future<Output = Result<String, String>>,
{
    let run = begin(&records.db, job.key).await;
    let done = work.await;
    let (outcome, detail) = match &done {
        Ok(told) => ("done", told),
        Err(why) => ("failed", why),
    };
    let kept = match run {
        Ok(id) => store::coll(&records.db, RUNS)
            .update_one(
                doc! { "_id": id },
                doc! { "$set": { "finishedAt": DateTime::now(), "outcome": outcome, "detail": detail } },
            )
            .await
            .map(|_| ()),
        Err(e) => Err(e),
    };
    if let Err(e) = kept {
        tracing::error!(error = %e, job = job.key, "a job's run was not written down");
    }
    done.map(|_| ())
}

fn job_of(key: &str) -> ApiResult<&'static Job> {
    ALL.into_iter()
        .find(|j| j.key == key)
        .ok_or_else(|| ApiError::not_found("No such job."))
}

fn at(d: &Document, key: &str) -> Option<String> {
    d.get_datetime(key).ok().map(|t| iso(t.timestamp_millis()))
}

/// Whether a run of this schedule is going on.
fn running(schedule: &Document) -> bool {
    ms(schedule, "leaseUntil") > store::now()
}

/// A run as the page shows it: one that never said it ended, while nothing runs, was cut off.
fn run_json(d: &Document, live: bool) -> Value {
    let outcome = match d.get_str("outcome") {
        Ok("running") if !live => "stopped",
        Ok(o) => o,
        Err(_) => "",
    };
    let took = d
        .get_datetime("finishedAt")
        .ok()
        .map(|t| t.timestamp_millis() - ms(d, "startedAt"));
    json!({
        "id": s(d, "_id"), "startedAt": at(d, "startedAt"), "tookMs": took, "outcome": outcome, "detail": s(d, "detail"),
        "by": s(d, "by"),
    })
}

async fn newest(db: &Database, key: &str) -> Result<Option<Document>, mongodb::error::Error> {
    store::coll(db, RUNS)
        .find_one(doc! { "job": key })
        .sort(doc! { "startedAt": -1 })
        .await
}

/// Every job with its clock, its newest run and how many of the kept runs failed.
pub async fn list_of(db: &Database) -> ApiResult<Value> {
    let keys: Vec<&str> = ALL.iter().map(|j| j.key).collect();
    let rows: Vec<Document> = store::coll(db, SCHEDULES)
        .find(doc! { "_id": { "$in": &keys } })
        .await?
        .try_collect()
        .await?;
    let clocks: HashMap<String, Document> = rows.into_iter().map(|d| (s(&d, "_id"), d)).collect();
    let counts: Vec<Document> = store::coll(db, RUNS)
        .aggregate([doc! { "$group": {
            "_id": "$job", "runs": { "$sum": 1_i64 },
            "failed": { "$sum": { "$cond": [{ "$eq": ["$outcome", "failed"] }, 1_i64, 0_i64] } },
        } }])
        .await?
        .try_collect()
        .await?;
    let mut out = Vec::new();
    for job in ALL {
        let clock = clocks.get(job.key).cloned().unwrap_or_default();
        let live = running(&clock);
        let count = counts.iter().find(|c| c.get_str("_id") == Ok(job.key));
        out.push(json!({
            "key": job.key, "title": job.title, "about": job.about, "everySeconds": job.every.as_secs(),
            "running": live, "nextAt": at(&clock, "nextAt"),
            "last": newest(db, job.key).await?.map(|d| run_json(&d, live)),
            "runs": count.map_or(0, |c| int(c, "runs")), "failed": count.map_or(0, |c| int(c, "failed")),
        }));
    }
    Ok(json!({ "jobs": out, "keptDays": KEPT.as_secs() / 86_400 }))
}

/// One page of a job's runs, the newest first.
pub async fn runs_of(db: &Database, key: &str, page: u64) -> ApiResult<Value> {
    let job = job_of(key)?;
    let f = doc! { "job": job.key };
    let total = store::coll(db, RUNS).count_documents(f.clone()).await?;
    let rows: Vec<Document> = store::coll(db, RUNS)
        .find(f)
        .sort(doc! { "startedAt": -1 })
        .skip(page.saturating_sub(1).min(10_000) * PAGE)
        .limit(PAGE as i64)
        .await?
        .try_collect()
        .await?;
    let clock = store::coll(db, SCHEDULES)
        .find_one(doc! { "_id": job.key })
        .await?
        .unwrap_or_default();
    let live = running(&clock);
    Ok(json!({
        "title": job.title, "total": total, "pageSize": PAGE,
        "runs": rows.iter().enumerate().map(|(i, d)| run_json(d, live && page <= 1 && i == 0)).collect::<Vec<_>>(),
    }))
}

/// Makes a job due now: the server that looks next starts it, within a second or two.
pub async fn run_now(records: &Records, by: &str, key: &str) -> ApiResult<Value> {
    let job = job_of(key)?;
    let db = &records.db;
    let clock = store::coll(db, SCHEDULES)
        .find_one(doc! { "_id": job.key })
        .await?
        .ok_or_else(|| ApiError::not_found("This job has not started on any server yet."))?;
    if running(&clock) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This job is running now. Wait until it ends.",
        ));
    }
    store::coll(db, ASKS)
        .update_one(
            doc! { "_id": job.key },
            doc! { "$set": { "by": by, "at": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    schedule::due_now(records, job.key).await?;
    tracing::info!(job = job.key, by, "a job was asked to run now");
    Ok(json!({ "asked": job.title }))
}

/// The caller, when they are of the platform team.
pub async fn team(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    refusal: &str,
) -> ApiResult<User> {
    let (user, _) = state.org(headers, org).await?;
    if user.admin {
        Ok(user)
    } else {
        Err(ApiError::forbidden(refusal))
    }
}

/// The same for an MCP tool: the platform's own operator, or somebody of its team.
pub fn team_call(call: &ToolCall, refusal: &str) -> ApiResult<()> {
    if call.person.as_ref().is_none_or(|p| p.user.admin) {
        Ok(())
    } else {
        Err(ApiError::forbidden(refusal))
    }
}

/// What the tools about jobs ask first.
pub fn for_team(call: &ToolCall) -> ApiResult<()> {
    team_call(call, TEAM_ONLY)
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    team(&state, &headers, &org, TEAM_ONLY).await?;
    Ok(Json(list_of(&state.records.db).await?))
}

#[derive(Deserialize, Default)]
struct PageQuery {
    #[serde(default)]
    page: u64,
}

async fn runs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    team(&state, &headers, &org, TEAM_ONLY).await?;
    Ok(Json(runs_of(&state.records.db, &key, q.page).await?))
}

async fn run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
) -> ApiResult<Response> {
    let user = team(&state, &headers, &org, TEAM_ONLY).await?;
    let asked = run_now(&state.records, &user.email, &key).await?;
    Ok((StatusCode::ACCEPTED, Json(asked)).into_response())
}
