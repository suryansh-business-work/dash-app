//! Activity: everything that ran by itself or was started by hand, with its steps, what it called and what its AI
//! cost. A run that is still going can be stopped; one that failed can be tried again.

use crate::common::{RUNS, RunStep, conflict, manager, refuse, viewer};
use crate::util::{DAY_MS, instant, now_ms, round1};
use crate::{agents, jobs, spend};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc, oid::ObjectId};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::lookups::{Lookup, LookupError};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::{Arc, Mutex};

const PAGE: i64 = 50;
/// Calls one run keeps.
const MOST_CALLS: usize = 200;
/// A run that said nothing for so long is gone: the server stopped while it worked.
const SILENT: i64 = 15 * 60 * 1000;

// ---- What is running here ----

/// The run the current work belongs to: what it calls is noted with it.
#[derive(Default)]
pub struct Work {
    /// The run this one repeats, and who pressed "Try again".
    again: Option<(String, String)>,
    agent: String,
    calls: Mutex<Vec<Document>>,
    /// The runs logged by this work.
    logged: Mutex<Vec<String>>,
}

impl Work {
    pub fn of_agent(agent: &str) -> Self {
        Self {
            agent: agent.to_owned(),
            ..Self::default()
        }
    }

    fn take_calls(&self) -> Vec<Document> {
        self.calls
            .lock()
            .map(|mut c| std::mem::take(&mut *c))
            .unwrap_or_default()
    }
}

tokio::task_local! {
    static HERE: Arc<Work>;
}

/// Does `work` as a part of `run`.
pub async fn within<F: Future>(run: Arc<Work>, work: F) -> F::Output {
    HERE.scope(run, work).await
}

/// The agent whose work this is; empty for everything else.
pub fn agent() -> String {
    HERE.try_with(|w| w.agent.clone()).unwrap_or_default()
}

/// Notes a question to another service with the run it is a part of, if there is one.
pub fn called(service: &str, what: &str, ms: i64, error: Option<&str>, request: Option<&str>) {
    let call = doc! {
        "service": service, "what": what.chars().take(300).collect::<String>(), "at": now_ms() - ms, "ms": ms,
        "ok": error.is_none(), "error": error.unwrap_or_default(), "request": request.unwrap_or_default(),
    };
    // Outside a run nobody looks for it here.
    let _ = HERE.try_with(|w| {
        if let Ok(mut calls) = w.calls.lock()
            && calls.len() < MOST_CALLS
        {
            calls.push(call);
        }
    });
}

/// Asks one of the connected searches, noted with the run.
pub async fn lookup(
    records: &Records,
    org: &str,
    service: &str,
    what: &str,
    l: Lookup,
) -> Result<Value, LookupError> {
    let began = now_ms();
    let answer = records.lookups().ask(org, l).await;
    let error = answer.as_ref().err().map(|e| e.message.clone());
    called(service, what, now_ms() - began, error.as_deref(), None);
    answer
}

/// What [`crate::common::log_run`] adds to a run that is over: its calls, and the run it repeats.
pub fn complete(run: &mut Document) {
    let _ = HERE.try_with(|w| {
        run.insert("calls", w.take_calls());
        if let Some((id, by)) = &w.again {
            run.insert("retryOf", id);
            run.insert("by", by);
            run.insert("trigger", "again");
        }
    });
}

pub fn logged(id: &Bson) {
    let _ = HERE.try_with(|w| {
        if let (Some(id), Ok(mut all)) = (id.as_object_id(), w.logged.lock()) {
            all.push(id.to_hex());
        }
    });
}

// ---- A run that takes its time ----

fn coll(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(RUNS)
}

pub struct Start<'a> {
    pub workflow: &'a str,
    pub name: &'a str,
    pub trigger: &'a str,
    pub by: &'a str,
    pub agent: &'a str,
    pub retry_of: &'a str,
}

/// Opens a run that shows in Activity while it works.
pub async fn open(records: &Records, org: &str, s: &Start<'_>) -> ApiResult<ObjectId> {
    let id = ObjectId::new();
    let now = now_ms();
    coll(records)
        .insert_one(doc! {
            "_id": id, "orgId": org, "workflow": s.workflow, "name": s.name, "trigger": s.trigger, "by": s.by,
            "agent": s.agent, "retryOf": s.retry_of, "status": "running", "steps": [], "calls": [], "startedAt": now, "beat": now,
        })
        .await?;
    Ok(id)
}

/// Adds a step and what was called for it; says whether the run should go on.
pub async fn step(records: &Records, id: ObjectId, work: &Work, s: &RunStep) -> ApiResult<bool> {
    let one = doc! { "label": &s.label, "ok": s.ok, "detail": &s.detail };
    let push = doc! { "steps": one, "calls": { "$each": work.take_calls() } };
    coll(records)
        .update_one(
            doc! { "_id": id },
            doc! { "$push": push, "$set": { "beat": now_ms() } },
        )
        .await?;
    Ok(!stopped(records, id).await?)
}

pub async fn stopped(records: &Records, id: ObjectId) -> ApiResult<bool> {
    let d = coll(records).find_one(doc! { "_id": id }).await?;
    Ok(d.is_none_or(|d| d.get_bool("cancelRequested") == Ok(true)))
}

/// Ends an open run: cancelled when somebody stopped it, else by how its steps went.
pub async fn close(records: &Records, id: ObjectId) -> ApiResult<()> {
    let Some(d) = coll(records).find_one(doc! { "_id": id }).await? else {
        return Ok(());
    };
    let steps = steps_of(&d);
    let failed = steps.iter().filter(|s| s["ok"] == json!(false)).count();
    let status = if d.get_bool("cancelRequested") == Ok(true) {
        "cancelled"
    } else if failed == 0 {
        "completed"
    } else if failed == steps.len() {
        "failed"
    } else {
        "partial"
    };
    let set = doc! { "status": status, "finishedAt": now_ms() };
    coll(records)
        .update_one(
            doc! { "_id": id, "status": "running" },
            doc! { "$set": set },
        )
        .await?;
    Ok(())
}

/// Ends the runs a stopped server left open.
pub async fn tidy(records: &Records, now: i64) -> ApiResult<()> {
    let left = doc! { "status": "running", "beat": { "$lt": now - SILENT } };
    let set = doc! {
        "status": "failed", "finishedAt": now, "error": "It stopped before it was done, because the portal restarted.",
    };
    coll(records)
        .update_many(left, doc! { "$set": set })
        .await?;
    Ok(())
}

// ---- Reading ----

fn part(d: &Document, key: &str) -> Vec<Document> {
    let all = d.get_array(key).map(Vec::as_slice).unwrap_or_default();
    all.iter()
        .filter_map(|s| s.as_document().cloned())
        .collect()
}

fn steps_of(d: &Document) -> Vec<Value> {
    part(d, "steps")
        .iter()
        .map(|s| {
            let t = |k: &str| s.get_str(k).unwrap_or_default();
            json!({ "label": t("label"), "ok": s.get_bool("ok").unwrap_or(false), "detail": t("detail") })
        })
        .collect()
}

/// Whether a failed run of this kind can be done again as a whole. Other work is repeated where it was started: a
/// campaign on its own page, a push notification with a new one.
fn repeats(workflow: &str, name: &str) -> bool {
    matches!(
        workflow,
        "publishing" | "outreach" | "audiences" | "followups" | "series" | "agents"
    ) || (workflow, name) == ("messages", "App messages")
}

#[allow(clippy::cast_precision_loss)]
fn view(d: &Document) -> Value {
    let t = |k: &str| d.get_str(k).unwrap_or_default();
    let started = d.get_i64("startedAt").unwrap_or(0);
    let finished = d.get_i64("finishedAt").ok();
    let status = t("status");
    json!({
        "id": d.get_object_id("_id").map(|o| o.to_hex()).unwrap_or_default(),
        "workflow": t("workflow"), "name": t("name"), "trigger": t("trigger"), "status": status, "by": t("by"),
        "startedAt": instant(started), "finishedAt": finished.map(instant),
        "seconds": finished.map(|f| round1((f - started) as f64 / 1000.0)), "steps": steps_of(d), "error": t("error"),
        "retryOf": t("retryOf"), "retries": d.get_i64("retries").unwrap_or(0), "agent": t("agent"),
        "canCancel": status == "running", "cancelRequested": status == "running" && d.get_bool("cancelRequested") == Ok(true),
        "canRetry": matches!(status, "failed" | "partial") && repeats(t("workflow"), t("name")),
    })
}

#[derive(Deserialize, Default, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// running, completed, partial, failed or cancelled; empty for all.
    status: String,
    /// publishing, outreach, campaigns, agents and so on; empty for all.
    workflow: String,
    /// The runs of one marketing agent.
    agent: String,
    /// 50 a page, from 1.
    page: Option<i64>,
}

/// Every run, newest first, with how many failed in the last 7 days.
pub async fn list(records: &Records, org: &str, q: &Filter) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    for (key, is) in [
        ("status", &q.status),
        ("workflow", &q.workflow),
        ("agent", &q.agent),
    ] {
        if !is.is_empty() {
            filter.insert(key, is);
        }
    }
    let page = q.page.unwrap_or(1).max(1);
    let total = coll(records).count_documents(filter.clone()).await?;
    let found: Vec<Document> = coll(records)
        .find(filter)
        .sort(doc! { "startedAt": -1, "_id": -1 })
        .skip(u64::try_from((page - 1) * PAGE).unwrap_or(0))
        .limit(PAGE)
        .await?
        .try_collect()
        .await?;
    let week =
        doc! { "orgId": org, "status": "failed", "startedAt": { "$gte": now_ms() - 7 * DAY_MS } };
    let failed = coll(records).count_documents(week).await?;
    let mut kinds: Vec<String> = coll(records)
        .distinct("workflow", doc! { "orgId": org })
        .await?
        .iter()
        .filter_map(|w| w.as_str().map(str::to_owned))
        .collect();
    kinds.sort();
    Ok(json!({
        "items": found.iter().map(view).collect::<Vec<_>>(), "total": total, "page": page, "pageSize": PAGE,
        "failedThisWeek": failed, "workflows": kinds,
    }))
}

async fn one(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    let gone = || ApiError::not_found("This run no longer exists.");
    let id = ObjectId::parse_str(id).map_err(|_| gone())?;
    let d = coll(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?;
    d.ok_or_else(gone)
}

/// One run with every call it made and what its AI cost.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let d = one(records, org, id).await?;
    let calls = part(&d, "calls");
    let asked: Vec<String> = calls
        .iter()
        .filter_map(|c| c.get_str("request").ok())
        .filter(|r| !r.is_empty())
        .map(str::to_owned)
        .collect();
    let mut v = view(&d);
    v["ai"] = spend::of(records, org, &asked).await?.json();
    v["agentName"] =
        json!(spend::agent_name(records, org, d.get_str("agent").unwrap_or_default()).await?);
    v["calls"] = calls
        .iter()
        .map(|c| {
            let t = |k: &str| c.get_str(k).unwrap_or_default();
            json!({
                "service": t("service"), "what": t("what"), "at": instant(c.get_i64("at").unwrap_or(0)),
                "ms": c.get_i64("ms").unwrap_or(0), "ok": c.get_bool("ok").unwrap_or(false), "error": t("error"),
            })
        })
        .collect();
    Ok(v)
}

// ---- Stopping and trying again ----

/// Asks a run to stop; it does after the step it is in. One nobody works on any more ends at once.
pub async fn cancel(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let d = one(records, org, id).await?;
    let running = d.get_str("status") == Ok("running");
    if !running {
        return Err(conflict("This run has ended already."));
    }
    let mut set = doc! { "cancelRequested": true };
    let now = now_ms();
    if d.get_i64("beat").is_ok_and(|b| b < now - SILENT) {
        set.extend(doc! { "status": "cancelled", "finishedAt": now });
    }
    let key = doc! { "_id": d.get_object_id("_id").unwrap_or_default(), "status": "running" };
    coll(records).update_one(key, doc! { "$set": set }).await?;
    detail(records, org, id).await
}

async fn repeat(
    records: &Records,
    org: &str,
    origin: &str,
    workflow: &str,
    now: i64,
) -> ApiResult<()> {
    match workflow {
        "publishing" => jobs::publish_due(records, org, now).await,
        "messages" => jobs::app_messages(records, org, now).await,
        "audiences" => jobs::refresh_audiences(records, org, now).await,
        "followups" => crate::followups::run(records, org, now).await,
        "series" => crate::series::run(records, org, origin, now).await,
        _ => crate::api_outreach::run(records, org, now, origin, "manual")
            .await
            .map(|_| ()),
    }
}

/// Does the work of a failed run again: what went well is not done twice, as only what is still due is picked up.
/// `run` is the new run; none when nothing was left to do.
pub async fn again(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    by: &str,
) -> ApiResult<Value> {
    let d = one(records, org, id).await?;
    let t = |k: &str| d.get_str(k).unwrap_or_default();
    if !matches!(t("status"), "failed" | "partial") {
        return Err(conflict("Only a run that failed can be tried again."));
    }
    if !repeats(t("workflow"), t("name")) {
        return Err(refuse(
            "This work is repeated where it was started, not from here.",
        ));
    }
    let new = if t("workflow") == agents::WORKFLOW {
        Some(agents::start(records, org, t("agent"), "again", by, id).await?)
    } else {
        let work = Arc::new(Work {
            again: Some((id.to_owned(), by.to_owned())),
            ..Work::default()
        });
        within(
            work.clone(),
            repeat(records, org, origin, t("workflow"), now_ms()),
        )
        .await?;
        let logged = work.logged.lock().map(|l| l.first().cloned());
        logged.unwrap_or_default()
    };
    let key = doc! { "_id": d.get_object_id("_id").unwrap_or_default() };
    coll(records)
        .update_one(key, doc! { "$inc": { "retries": 1_i64 } })
        .await?;
    Ok(json!({ "run": new }))
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/runs", get(list_route))
        .route("/o/{org}/runs/{id}", get(detail_route))
        .route("/o/{org}/runs/{id}/cancel", post(cancel_route))
        .route("/o/{org}/runs/{id}/retry", post(retry_route))
}

async fn list_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Filter>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(list(&st.records, &org, &q).await?))
}

async fn detail_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(detail(&st.records, &org, &id).await?))
}

async fn cancel_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(cancel(&st.records, &org, &id).await?))
}

async fn retry_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    let origin = &st.cfg.public_origin;
    Ok(Json(
        again(&st.records, &org, origin, &id, &who.email).await?,
    ))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RunArgs {
    /// From list_marketing_runs.
    run_id: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_marketing_runs",
            "What ran in Marketing by itself or by hand, newest first: scheduled posts, sequences, campaigns, audience lists, agents. With the steps, how it ended, and whether it can be stopped or tried again.",
            |c: ToolCall, q: Filter| async move { list(&c.state.records, &c.org, &q).await },
        ),
        McpTool::read(
            "get_marketing_run",
            "One run: its steps, every call it made to another service with the answer, and what its AI cost.",
            |c: ToolCall, a: RunArgs| async move { detail(&c.state.records, &c.org, &a.run_id).await },
        ),
        McpTool::write(
            "cancel_marketing_run",
            "Stops a run that is still going, after the step it is in.",
            |c: ToolCall, a: RunArgs| async move { cancel(&c.state.records, &c.org, &a.run_id).await },
        ),
        McpTool::write(
            "retry_marketing_run",
            "Does the work of a run that failed again. What went well is not done twice; due posts, messages and sequence steps do go out.",
            |c: ToolCall, a: RunArgs| async move {
                let origin = &c.state.cfg.public_origin;
                again(&c.state.records, &c.org, origin, &a.run_id, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}
