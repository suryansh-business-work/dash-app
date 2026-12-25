//! Deleting many records at once (README "Deleting many records"). Whoever may delete one record may delete the ones
//! they ticked, a range of rows or everything a search found: a background job every portal has takes them one by one,
//! under the same rules as a single delete, and shows its progress in the header. For [`UNDO_MINUTES`] after it ends
//! the job can be undone, which brings back exactly what it deleted and nobody touched since.

use crate::error::{ApiError, ApiResult};
use crate::extension::{Draft, Via, WriteKind};
use crate::http::{AppState, generic_write, list_query};
use crate::jobs::{Job, JobCtx, JobKind, NewJob, RUNNING, Step};
use crate::records::{ListQuery, Outcome, Records};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{self, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub const DELETE: &str = "bulk-delete";
pub const RESTORE: &str = "bulk-restore";
/// Records of one job at most.
pub const MOST: usize = 10_000;
/// How long after it ended a delete can be undone as a whole. One by one, deleted records come back any time.
pub const UNDO_MINUTES: i64 = 30;
/// What each job works on; the rows go after two days.
const BATCHES: &str = "_bulk";
const AT_ONCE: usize = 25;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct One {
    id: String,
    /// The version the record must have: of the delete it undoes.
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
    batch: String,
    module: String,
    /// Set when the person may only touch their own records.
    owner: Option<String>,
}

pub(crate) fn kinds() -> Vec<JobKind> {
    let step = |ctx: JobCtx| async move { work(ctx).await.map_err(|e| e.message) };
    [DELETE, RESTORE]
        .map(|kind| JobKind::new(kind, step).max_running_per_person(2))
        .into()
}

pub(crate) async fn ensure_indexes(db: &mongodb::Database) -> mongodb::error::Result<()> {
    kept_two_days(db, BATCHES).await
}

/// Rows of `collection` go two days after their `at`.
pub(crate) async fn kept_two_days(
    db: &mongodb::Database,
    collection: &str,
) -> mongodb::error::Result<()> {
    let days = IndexOptions::builder()
        .expire_after(Duration::from_secs(2 * 86_400))
        .build();
    let old = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(days)
        .build();
    let all = db.collection::<Document>(collection);
    all.create_index(old).await.map(|_| ())
}

/// Which records: the ticked ones, or what a list shows (`view`, the list's own query), all of it or rows `from` to
/// `to`. `count` is how many the person saw; when the list changed since, nothing is deleted.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Which {
    pub ids: Vec<String>,
    pub view: Option<HashMap<String, String>>,
    pub from: Option<u64>,
    pub to: Option<u64>,
    pub count: Option<u64>,
}

impl Which {
    fn window(&self) -> ApiResult<(u64, u64)> {
        let from = self.from.unwrap_or(1);
        let to = self.to.unwrap_or(u64::MAX);
        if from < 1 || to < from {
            return Err(ApiError::bad_request(
                "Rows go from 1, the first before the last.",
            ));
        }
        Ok((from - 1, (to - from).saturating_add(1)))
    }
}

fn batches(records: &Records) -> Collection<Document> {
    records.db.collection(BATCHES)
}

async fn found(
    records: &Records,
    org: &str,
    module: &str,
    owner: Option<&str>,
    which: &Which,
) -> ApiResult<Vec<One>> {
    let def = records.def_for(org);
    let m = crate::records::module_of(&def, module)?;
    let (mut q, skip, limit) = if let Some(view) = &which.view {
        let (skip, limit) = which.window()?;
        (list_query(view)?, skip, limit.min(MOST as u64 + 1))
    } else {
        (ListQuery::default(), 0, MOST as u64 + 1)
    };
    q.owner = owner.map(str::to_owned);
    q.deleted = false;
    let mut filter = Records::list_filter(m, org, &q)?;
    if which.view.is_none() {
        let ids: Vec<&String> = which.ids.iter().take(MOST + 1).collect();
        filter.insert("_id", doc! { "$in": ids });
    }
    let rows: Vec<Document> = records
        .coll(&m.id)
        .find(filter)
        .sort(Records::sort_doc(m, &q)?)
        .projection(doc! { "_id": 1 })
        .skip(skip)
        .limit(i64::try_from(limit).unwrap_or(i64::MAX))
        .await?
        .try_collect()
        .await?;
    let id = |d: &Document| d.get_str("_id").unwrap_or_default().to_owned();
    Ok(rows
        .iter()
        .map(|d| One {
            id: id(d),
            version: None,
        })
        .collect())
}

/// Starts deleting; the job shows how far it is.
pub async fn delete(
    records: &Records,
    org: &str,
    module: &str,
    owner: Option<String>,
    which: &Which,
    by: &str,
) -> ApiResult<Job> {
    generic_write(records, module)?;
    let all = found(records, org, module, owner.as_deref(), which).await?;
    if all.is_empty() {
        return Err(ApiError::bad_request("There is nothing to delete."));
    }
    if all.len() > MOST {
        return Err(ApiError::bad_request(format!(
            "Delete at most {MOST} at once. Choose fewer rows."
        )));
    }
    if which.count.is_some_and(|n| n != all.len() as u64) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "The list changed since you opened it. Reload it and choose again.",
        ));
    }
    start(records, org, (DELETE, "Delete"), module, owner, all, by).await
}

async fn start(
    records: &Records,
    org: &str,
    (kind, verb): (&str, &str),
    module: &str,
    owner: Option<String>,
    all: Vec<One>,
    by: &str,
) -> ApiResult<Job> {
    let def = records.def_for(org);
    let m = crate::records::module_of(&def, module)?;
    let n = all.len();
    let what = if n == 1 { &m.singular } else { &m.name };
    let batch = uuid::Uuid::new_v4().simple().to_string();
    let rows = bson::to_bson(&all).map_err(|e| ApiError::internal(&e))?;
    let row = doc! { "_id": &batch, "orgId": org, "at": DateTime::now(), "todo": rows, "done": [] };
    batches(records).insert_one(row).await?;
    let params = Params {
        batch,
        module: m.id.clone(),
        owner,
    };
    let job = NewJob::new(kind, &format!("{verb} {n} {}", what.to_lowercase()), by)
        .params(json!(params))
        .total(n as u64);
    records.jobs().start(org, job).await
}

/// One slice of a job. Each record goes through the portal's own rules, and one that changed meanwhile stays.
async fn work(ctx: JobCtx) -> ApiResult<Step> {
    let gone = || ApiError::bad_request("This is too long ago to run again.");
    let p: Params = serde_json::from_value(ctx.params.clone()).map_err(|_| gone())?;
    let row = batches(&ctx.records)
        .find_one(doc! { "_id": &p.batch, "orgId": &ctx.org })
        .await?
        .ok_or_else(gone)?;
    let todo: Vec<One> = row
        .get("todo")
        .and_then(|t| bson::from_bson(t.clone()).ok())
        .unwrap_or_default();
    let first = ctx.cursor.as_ref().and_then(Value::as_u64).unwrap_or(0);
    let first = usize::try_from(first).unwrap_or(0);
    let mut step = Step::progress();
    let mut done: Vec<One> = Vec::new();
    let next = todo.len().min(first + AT_ONCE);
    for one in todo.get(first..next).unwrap_or_default() {
        match change(&ctx, &p, one).await {
            Ok(Some(version)) => done.push(One {
                id: one.id.clone(),
                version: Some(version),
            }),
            // Already as it should be: somebody else was quicker, or the slice ran twice.
            Ok(None) => step = step.stat("skipped", 1),
            Err((title, why)) => step = step.failure(title, why),
        }
    }
    if !done.is_empty() {
        let rows = bson::to_bson(&done).map_err(|e| ApiError::internal(&e))?;
        batches(&ctx.records)
            .update_one(
                doc! { "_id": &p.batch },
                doc! { "$push": { "done": { "$each": rows } } },
            )
            .await?;
        step = step.succeeded(done.len() as u64);
    }
    Ok(if next >= todo.len() {
        step.finished()
    } else {
        step.go_on(json!(next))
    })
}

/// Deletes or restores one record: its new version, `None` when there was nothing to do, or its title and why not.
async fn change(ctx: &JobCtx, p: &Params, one: &One) -> Result<Option<i64>, (String, String)> {
    let records = &ctx.records;
    let deleting = ctx.kind == DELETE;
    let said = |e: ApiError| (one.id.clone(), e.message);
    let module = records.module(&p.module).map_err(said)?;
    let current = records.get(&ctx.org, &p.module, &one.id).await;
    let Some(current) = current.map_err(said)? else {
        return Ok(None);
    };
    let same = one.version.is_none_or(|v| v == current.version);
    if current.deleted_at.is_some() == deleting
        || !same
        || !Records::owns(module, p.owner.as_deref(), &current)
    {
        return Ok(None);
    }
    let title = current.values.get(&module.title_field);
    let title = title.and_then(Value::as_str).unwrap_or(&one.id).to_owned();
    let (version, actor) = (current.version, ctx.actor());
    let done = async {
        let kind = if deleting {
            WriteKind::Delete
        } else {
            WriteKind::Restore
        };
        records
            .prepare(Draft {
                org: ctx.org.clone(),
                module: p.module.clone(),
                via: Via::Api,
                kind,
                actor: actor.email.clone(),
                values: current.values.clone(),
                current: Some(current),
            })
            .await?;
        records
            .set_deleted(
                &ctx.org,
                &p.module,
                &one.id,
                deleting,
                Some(version),
                &actor,
            )
            .await
    };
    match done.await {
        Ok(Outcome::Done(r)) => Ok(Some(r.version)),
        Ok(Outcome::NotFound) => Ok(None),
        Ok(Outcome::Conflict(_)) => Err((title, "It changed meanwhile.".to_owned())),
        Err(e) => Err((title, e.message)),
    }
}

/// Brings back what a delete took, for as long as it can be undone: by whoever started it.
pub async fn undo(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Job> {
    let job = records.jobs().get(org, id).await?;
    let job = job
        .filter(|j| j.kind == DELETE && j.started_by == by)
        .ok_or_else(|| ApiError::not_found("This job does not exist."))?;
    if job.status == RUNNING {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This job is still running. Cancel it first.",
        ));
    }
    let late = || {
        ApiError::new(
            StatusCode::CONFLICT,
            "This can no longer be undone as a whole. Find the records under \"Show deleted\" and restore them there.",
        )
    };
    let p: Params = serde_json::from_value(job.params.clone()).map_err(|_| late())?;
    let since = DateTime::now().timestamp_millis() - UNDO_MINUTES * 60_000;
    let ended = job.finished_at.as_deref();
    let ended = ended.and_then(|t| DateTime::parse_rfc3339_str(t).ok());
    if ended.is_none_or(|t| t.timestamp_millis() < since) {
        return Err(late());
    }
    // Taken once: a second click finds nothing.
    let row = batches(records)
        .find_one_and_update(
            doc! { "_id": &p.batch, "orgId": org },
            doc! { "$set": { "done": [] } },
        )
        .await?;
    let all: Vec<One> = row
        .as_ref()
        .and_then(|r| r.get("done"))
        .and_then(|d| bson::from_bson(d.clone()).ok())
        .unwrap_or_default();
    if all.is_empty() {
        return Err(late());
    }
    let undone = json!({ "undone": true });
    records.jobs().answer(org, id, &undone).await?;
    start(
        records,
        org,
        (RESTORE, "Bring back"),
        &p.module,
        p.owner,
        all,
        by,
    )
    .await
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/bulk-delete/{module}", post(delete_route))
        .route("/o/{org}/jobs/{id}/undo", post(undo_route))
}

async fn delete_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(which): Json<Which>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    let (user, _, owner) = s.scoped(&headers, &org, &module).await?;
    let job = delete(&s.records, &org, &module, owner, &which, &user.email).await?;
    let job = job.for_viewer(&user.email, user.admin);
    Ok((StatusCode::CREATED, Json(job)))
}

async fn undo_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    let (user, _) = s.org(&headers, &org).await?;
    let job = undo(&s.records, &org, &id, &user.email).await?;
    let job = job.for_viewer(&user.email, user.admin);
    Ok((StatusCode::CREATED, Json(job)))
}
