//! Careers beyond a job's own fields: saving and deleting a post, its picture, its views day by day, how many applied
//! and where they stand, and where the post lives on the organization's site.

use crate::routes::{NO_APPLICATION, career_settings, job_values, live, member, merge, view};
use crate::rules::{self, text};
use crate::{mail, seo};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const PICTURES: &str = "_job_pictures";
const DAYS: &str = "_job_days";
const DAY_MS: i64 = 24 * 3_600_000;
/// Days the numbers of a post show.
const SHOWN_DAYS: i64 = 30;
const KEEP_DAYS: i64 = 400;
const NO_JOB: &str = "Job not found";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/careers/jobs", get(jobs).post(create))
        .route("/o/{org}/careers/jobs/{id}", put(update).delete(remove))
        .route("/o/{org}/careers/jobs/{id}/stats", get(numbers))
        .route("/o/{org}/careers/applications/totals", get(all_totals))
        .route(
            "/o/{org}/careers/applications/{id}/status",
            post(set_status),
        )
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let days = db.collection::<Document>(DAYS);
    crate::banners::expire_by_date(&days).await?;
    days.create_index(
        IndexModel::builder()
            .keys(doc! { "org": 1, "job": 1 })
            .build(),
    )
    .await?;
    pictures_of(db)
        .create_index(IndexModel::builder().keys(doc! { "org": 1 }).build())
        .await?;
    Ok(())
}

// ---- Pictures ----

fn pictures_of(db: &Database) -> Collection<Document> {
    db.collection(PICTURES)
}

/// The address of each job's picture, by job id.
pub async fn pictures(records: &Records, org: &str) -> ApiResult<HashMap<String, String>> {
    let docs: Vec<Document> = pictures_of(&records.db)
        .find(doc! { "org": org })
        .await?
        .try_collect()
        .await?;
    let of = |d: &Document, key: &str| d.get_str(key).ok().map(str::to_owned);
    Ok(docs
        .iter()
        .filter_map(|d| Some((of(d, "job")?, of(d, "url")?)))
        .collect())
}

async fn set_picture(records: &Records, org: &str, job: &str, url: &str) -> ApiResult<()> {
    let id = format!("{org}:{job}");
    if url.is_empty() {
        pictures_of(&records.db)
            .delete_one(doc! { "_id": id })
            .await?;
    } else {
        pictures_of(&records.db)
            .replace_one(
                doc! { "_id": &id },
                doc! { "org": org, "job": job, "url": url },
            )
            .upsert(true)
            .await?;
    }
    Ok(())
}

// ---- Views ----

/// Adds one view to a job's day.
pub async fn count_view(records: &Records, org: &str, job: &str, first: bool) -> ApiResult<()> {
    let now = rules::now_millis();
    let day: String = rules::rfc3339(now).chars().take(10).collect();
    records
        .db
        .collection::<Document>(DAYS)
        .update_one(
            doc! { "_id": format!("{org}:{job}:{day}") },
            doc! {
                "$inc": { "views": 1_i64, "unique": i64::from(first) },
                "$setOnInsert": { "org": org, "job": job, "day": &day, "expireAt": DateTime::from_millis(now + KEEP_DAYS * DAY_MS) },
            },
        )
        .upsert(true)
        .await?;
    Ok(())
}

// ---- Jobs ----

async fn jobs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let records = &state.records;
    let (settings, _) = career_settings(records, &org).await?;
    let apps = records.all(&org, "applications", &Map::new()).await?;
    let counts = rules::application_counts(apps.iter().map(|a| &a.values));
    let images = pictures(records, &org).await?;
    let now = rules::now_millis();
    let mut list = records.all(&org, "jobs", &Map::new()).await?;
    list.sort_by(|a, b| {
        let order = |r: &RecordView| rules::number(&r.values, "sortOrder").unwrap_or(0.0);
        order(a)
            .total_cmp(&order(b))
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    let rows: Vec<Value> = list
        .iter()
        .map(|j| {
            let c = counts.get(&j.id).copied().unwrap_or_default();
            json!({
                "job": view(j),
                "status": rules::status_of(&j.values, now).as_str(),
                "imageUrl": images.get(&j.id),
                "applications": c.applications,
                "applicants": c.applicants,
                "newApplications": c.new_applications,
                "hrEmail": text(&j.values, "hrEmail").unwrap_or_else(|| settings.hr_email.clone()),
            })
        })
        .collect();
    let base = seo::careers_address(records, &org).await?;
    Ok(Json(
        json!({ "rows": rows, "settings": settings.json(), "careersUrl": base }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobBody {
    values: Map<String, Value>,
    #[serde(default)]
    version: Option<i64>,
    /// Left out keeps the picture; blank takes it off.
    #[serde(default)]
    image_url: Option<String>,
}

/// Saves a job post: a new one without `id`. `image` is its picture's address, blank takes it off.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    values: &Map<String, Value>,
    version: Option<i64>,
    image: Option<&str>,
    by: &str,
) -> ApiResult<Value> {
    let image = image.map(str::trim);
    if image.is_some_and(|i| !i.is_empty() && (i.len() > 1000 || !rules::is_web_link(i))) {
        let e = [(
            "imageUrl".to_owned(),
            "Use an http(s) link to a picture".to_owned(),
        )];
        return Err(ApiError::invalid(e.into()));
    }
    let actor = Actor::person(by);
    let saved = match id {
        None => {
            let values = job_values(values, None)?;
            records.create(org, "jobs", &values, None, &actor).await?
        }
        Some(id) => {
            let current = live(records, org, "jobs", id, NO_JOB).await?;
            let values = job_values(values, Some(&current))?;
            let version = version.unwrap_or(current.version);
            match records
                .update(org, "jobs", id, &values, version, &actor)
                .await?
            {
                Outcome::Done(v) => v,
                Outcome::Conflict(c) => return Err(ApiError::conflict(view(&c))),
                Outcome::NotFound => return Err(ApiError::not_found(NO_JOB)),
            }
        }
    };
    if let Some(url) = image {
        set_picture(records, org, &saved.id, url).await?;
    }
    let image = pictures(records, org).await?.remove(&saved.id);
    Ok(json!({ "job": view(&saved), "imageUrl": image }))
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<JobBody>,
) -> ApiResult<Response> {
    let (user, _) = member(&state, &headers, &org).await?;
    let image = b.image_url.as_deref();
    let made = save(
        &state.records,
        &org,
        None,
        &b.values,
        None,
        image,
        &user.email,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<JobBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let image = b.image_url.as_deref();
    let saved = save(
        &state.records,
        &org,
        Some(&id),
        &b.values,
        b.version,
        image,
        &user.email,
    );
    Ok(Json(saved.await?))
}

#[derive(Deserialize)]
struct VersionQuery {
    version: Option<i64>,
}

async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    delete(&state.records, &org, &id, q.version, &user.email).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Deletes a job post. The applications it got stay, with the role they were for.
pub async fn delete(
    records: &Records,
    org: &str,
    id: &str,
    version: Option<i64>,
    by: &str,
) -> ApiResult<()> {
    live(records, org, "jobs", id, NO_JOB).await?;
    match records
        .set_deleted(org, "jobs", id, true, version, &Actor::person(by))
        .await?
    {
        Outcome::Done(_) => set_picture(records, org, id, "").await,
        Outcome::Conflict(c) => Err(ApiError::conflict(view(&c))),
        Outcome::NotFound => Err(ApiError::not_found(NO_JOB)),
    }
}

// ---- Numbers ----

/// How many applications there are and where they stand, for one job or all of them.
pub async fn totals(records: &Records, org: &str, job: Option<&str>) -> ApiResult<Value> {
    let mut filter = Map::new();
    if let Some(job) = job.filter(|j| !j.is_empty()) {
        filter.insert("job".into(), json!(job));
    }
    let apps = records.all(org, "applications", &filter).await?;
    Ok(sums(&apps))
}

fn sums(apps: &[RecordView]) -> Value {
    let mut by_status: HashMap<String, usize> = HashMap::new();
    let mut people = std::collections::HashSet::new();
    for a in apps {
        *by_status
            .entry(text(&a.values, "status").unwrap_or_else(|| "new".into()))
            .or_default() += 1;
        people.extend(text(&a.values, "email").map(|e| e.to_lowercase()));
    }
    json!({ "applications": apps.len(), "applicants": people.len(), "byStatus": by_status })
}

#[derive(Deserialize)]
struct TotalsQuery {
    job: Option<String>,
}

async fn all_totals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<TotalsQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(totals(&state.records, &org, q.job.as_deref()).await?))
}

/// A job's views and applications: all of them, and day by day for the last 30 days.
pub async fn stats(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let job = live(records, org, "jobs", id, NO_JOB).await?;
    let mut of_job = Map::new();
    of_job.insert("job".into(), json!(id));
    let apps = records.all(org, "applications", &of_job).await?;
    let seen: Vec<Document> = records
        .db
        .collection::<Document>(DAYS)
        .find(doc! { "org": org, "job": id })
        .await?
        .try_collect()
        .await?;
    let today = rules::now_millis();
    let days: Vec<Value> = (0..SHOWN_DAYS)
        .rev()
        .map(|back| {
            let day: String = rules::rfc3339(today - back * DAY_MS)
                .chars()
                .take(10)
                .collect();
            let views = seen
                .iter()
                .find(|d| d.get("day") == Some(&Bson::from(day.as_str())))
                .and_then(|d| d.get_i64("views").ok())
                .unwrap_or(0);
            let got = apps
                .iter()
                .filter(|a| a.created_at.starts_with(&day))
                .count();
            json!({ "day": day, "views": views, "applications": got })
        })
        .collect();
    let mut out = sums(&apps);
    out["views"] = json!(rules::number(&job.values, "viewCount").unwrap_or(0.0));
    out["uniqueViews"] = json!(rules::number(&job.values, "uniqueViewCount").unwrap_or(0.0));
    out["days"] = json!(days);
    Ok(out)
}

async fn numbers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(stats(&state.records, &org, &id).await?))
}

// ---- Applications ----

#[derive(Deserialize)]
struct StatusBody {
    status: String,
    /// Also email the applicant.
    #[serde(default)]
    tell: bool,
    /// HR's own words for that email; blank sends the standard text.
    #[serde(default)]
    message: String,
    #[serde(default)]
    version: Option<i64>,
}

async fn set_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<StatusBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let records = &state.records;
    let current = live(records, &org, "applications", &id, NO_APPLICATION).await?;
    if body.version.is_some_and(|v| v != current.version) {
        return Err(ApiError::conflict(view(&current)));
    }
    let tell = body.tell.then_some(body.message.as_str());
    let saved = move_to(records, &org, &id, &body.status, tell, &user.email).await?;
    Ok(Json(view(&saved)))
}

/// Moves an application to `status`. With `tell` the applicant also gets an email: those words, or the standard
/// text of that status when they are blank.
pub async fn move_to(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    tell: Option<&str>,
    by: &str,
) -> ApiResult<RecordView> {
    if tell.is_some_and(|t| t.chars().count() > 4000) {
        let field = "message".to_owned();
        let e = [(field, "Use 4000 characters or fewer".to_owned())];
        return Err(ApiError::invalid(e.into()));
    }
    let mut set = Map::new();
    set.insert("status".into(), Value::String(status.to_owned()));
    let saved = merge(records, org, "applications", id, set, by).await?;
    if let Some(message) = tell {
        mail::application_news(records, org, &saved, status, message, by).await?;
    }
    Ok(saved)
}
