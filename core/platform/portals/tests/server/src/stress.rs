//! Stress tests, started from the portal by the platform team and only against a staging host. Like an end to end run
//! the start is a request to Integrations that dispatches the organization's workflow (see [`crate::github`]); the
//! limits (most users, longest run, the one host that may be loaded) are checked here, on the server, both when a run
//! is started and again when its runner says it begins, so a run cannot be bent past them by editing a form.
//!
//! The runner then talks to the portal with the project's CI token (`/api/ci/stress/{dispatch}/…`): it claims the run,
//! reports every few seconds (users, requests, errors, times) and tells how it ended. Each report is kept as a sample
//! for the live view and answers whether the runner must stop (someone pressed Stop, the error rate passed the limit).
//! A run whose runner goes silent is failed, so none stays live for ever.

use crate::intake::enter;
use crate::prefs::{self, Saved, host_ok, name_ok, ref_ok, repo_ok};
use crate::tokens::Caller;
use crate::util::{Values, Who, change, field, int, live, now, text};
use crate::{github, util};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

pub const SETTINGS: &str = "tests_stress_settings";
pub const MODULE: &str = "stress-runs";
/// How full the server is, told by Tech after each report.
pub const LOAD: &str = "tech.server-load.created";
const SAMPLES: &str = "tests_stress_samples";
const LIVE: [&str; 3] = ["queued", "running", "stopping"];
const RUNNER: &str = "runner@tests";
/// Samples the live view reads.
const SHOWN: i64 = 300;
/// A runner that never claimed its run, and one that stopped reporting, are given up after this long.
const UNCLAIMED_MS: i64 = 15 * 60_000;
const SILENT_MS: i64 = 3 * 60_000;
/// Time past its planned length a run may take before it is given up.
const OVERRUN_MS: i64 = 10 * 60_000;

fn branch() -> String {
    "main".into()
}

/// What the platform team allows a stress test to be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct StressSettings {
    /// Stress tests can be started.
    pub enabled: bool,
    /// The project (its id) the runs belong to; its CI token carries the runner's reports.
    pub project: String,
    /// The repository of the CI, `owner/name`.
    pub repo: String,
    /// The workflow's file name. It must take the inputs dispatch_id, scenario, users, duration_seconds, ramp_seconds and target.
    pub workflow: String,
    /// The branch or tag the workflow runs on.
    #[serde(rename = "ref")]
    pub git_ref: String,
    /// The one host that may be loaded, with the hosts below it. It must be a staging host, such as staging.example.com.
    pub allowed_host: String,
    /// Most virtual users at once.
    pub max_users: u32,
    /// Longest run, in seconds.
    pub max_duration_seconds: u32,
    /// Stop a run when a report shows more than this percent of requests failing; 0 never stops it.
    pub abort_error_percent: u32,
    /// Stop a run when the processor or the memory of the server is this full in two reports after each other, in percent; 0 never stops it.
    pub stop_server_percent: u32,
}

impl Default for StressSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            project: String::new(),
            repo: String::new(),
            workflow: String::new(),
            git_ref: branch(),
            allowed_host: String::new(),
            max_users: 100,
            max_duration_seconds: 600,
            abort_error_percent: 50,
            stop_server_percent: 90,
        }
    }
}

/// A staging host has a label of that name: `staging.example.com`, `api.staging.example.com`.
fn staging(host: &str) -> bool {
    host.split('.').any(|l| l == "staging")
}

impl StressSettings {
    fn check(&self) -> ApiResult<()> {
        if !self.repo.is_empty() && !repo_ok(&self.repo) {
            return Err(field("repo", "Write the repository like owner/name."));
        }
        if !self.workflow.is_empty() && !name_ok(&self.workflow) {
            return Err(field(
                "workflow",
                "Write the workflow's file name, like stress.yml.",
            ));
        }
        if !ref_ok(&self.git_ref) {
            return Err(field("ref", "Write a branch or tag, like main."));
        }
        if !self.allowed_host.is_empty()
            && !(host_ok(&self.allowed_host) && staging(&self.allowed_host))
        {
            return Err(field(
                "allowedHost",
                "Write a staging host only, like staging.example.com: one with a label called staging.",
            ));
        }
        if !(1..=100_000).contains(&self.max_users) {
            return Err(field("maxUsers", "Use 1 to 100,000 users."));
        }
        if !(10..=7200).contains(&self.max_duration_seconds) {
            return Err(field("maxDurationSeconds", "Use 10 to 7,200 seconds."));
        }
        if self.abort_error_percent > 100 {
            return Err(field(
                "abortErrorPercent",
                "Use a percentage from 0 to 100.",
            ));
        }
        if self.stop_server_percent > 100 {
            return Err(field(
                "stopServerPercent",
                "Use a percentage from 0 to 100.",
            ));
        }
        if self.enabled
            && (self.project.is_empty()
                || self.repo.is_empty()
                || self.workflow.is_empty()
                || self.allowed_host.is_empty())
        {
            return Err(field(
                "enabled",
                "Choose the project, repository, workflow and staging host before switching it on.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    pub settings: StressSettings,
    pub version: i64,
}

pub async fn settings(records: &Records, org: &str, who: &Who) -> ApiResult<Saved<StressSettings>> {
    who.must_be_platform("read the stress test settings")?;
    prefs::get(records, SETTINGS, org).await
}

pub async fn save(
    records: &Records,
    org: &str,
    who: &Who,
    input: &Save,
) -> ApiResult<Saved<StressSettings>> {
    who.must_be_platform("change the stress test settings")?;
    input.settings.check()?;
    if !input.settings.project.is_empty() {
        live(records, org, "projects", &input.settings.project)
            .await
            .map_err(|_| field("project", "Choose a project of this organization."))?;
    }
    prefs::put(records, SETTINGS, org, who, &input.settings, input.version).await
}

/// What a stress test is asked to do.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Start {
    /// The project's id; leave out for the one in the settings.
    pub project: String,
    /// The scenario's value, from the organization's list of stress scenarios.
    pub scenario: String,
    /// Virtual users at the most.
    pub users: u32,
    /// How long the run lasts, in seconds.
    pub duration_seconds: u32,
    /// Seconds to get to all users; 0 starts them at once.
    pub ramp_seconds: u32,
    /// The address to load, https, on the allowed staging host.
    pub target: String,
}

/// The host of an https address without credentials, or the port of anything but 443.
fn host_of(target: &str) -> Option<String> {
    let rest = target.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') || authority.contains(char::is_whitespace) {
        return None;
    }
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(h, p)| (h, Some(p)));
    if port.is_some_and(|p| p != "443") {
        return None;
    }
    Some(host.to_ascii_lowercase()).filter(|h| host_ok(h))
}

/// May this address be loaded: its host is the allowed one or below it.
fn allowed(target: &str, host: &str) -> bool {
    !host.is_empty()
        && host_of(target).is_some_and(|h| h == host || h.ends_with(&format!(".{host}")))
}

fn conflict(why: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, why)
}

fn obj(v: Value) -> Values {
    v.as_object().cloned().unwrap_or_default()
}

async fn set(records: &Records, org: &str, id: &str, changes: Value) -> ApiResult<RecordView> {
    let changes = obj(changes);
    change(records, org, MODULE, id, &Actor::person(RUNNER), |v| {
        v.extend(changes.clone())
    })
    .await
}

pub async fn start(
    records: &Records,
    org: &str,
    who: &Who,
    input: &Start,
) -> ApiResult<RecordView> {
    who.must_be_platform("start stress tests")?;
    let s = prefs::get::<StressSettings>(records, SETTINGS, org)
        .await?
        .settings;
    if !s.enabled {
        return Err(field(
            "scenario",
            "Stress tests are switched off. Switch them on in the stress test settings.",
        ));
    }
    if !name_ok(&input.scenario) || input.scenario.len() > 40 {
        return Err(field("scenario", "Choose a scenario."));
    }
    if !(1..=s.max_users).contains(&input.users) {
        return Err(field("users", format!("Use 1 to {} users.", s.max_users)));
    }
    if !(10..=s.max_duration_seconds).contains(&input.duration_seconds) {
        return Err(field(
            "durationSeconds",
            format!("Use 10 to {} seconds.", s.max_duration_seconds),
        ));
    }
    if input.ramp_seconds > input.duration_seconds {
        return Err(field(
            "rampSeconds",
            "The ramp cannot be longer than the run.",
        ));
    }
    if !allowed(&input.target, &s.allowed_host) {
        return Err(field(
            "target",
            format!("Only https addresses on {} can be loaded.", s.allowed_host),
        ));
    }
    let project = if input.project.is_empty() {
        &s.project
    } else {
        &input.project
    };
    let found = live(records, org, "projects", project)
        .await
        .map_err(|_| field("project", "Choose a project."))?;
    if found.values.get("archived") == Some(&json!(true)) {
        return Err(field("project", "This project is archived."));
    }
    if going(records, org).await?.is_some() {
        return Err(conflict(
            "A stress test is already going. Stop it or wait for it.",
        ));
    }
    let dispatch = token(12);
    let made = records
        .create(
            org,
            MODULE,
            &obj(json!({
                "title": format!("Stress {} · {} users", input.scenario, input.users), "project": project, "scenario": input.scenario,
                "users": input.users, "durationSeconds": input.duration_seconds, "rampSeconds": input.ramp_seconds,
                "target": input.target, "status": "queued", "dispatchId": dispatch, "startedBy": who.email,
            })),
            None,
            &who.actor(),
        )
        .await?;
    let inputs = json!({
        "dispatch_id": dispatch, "scenario": input.scenario, "users": input.users.to_string(),
        "duration_seconds": input.duration_seconds.to_string(), "ramp_seconds": input.ramp_seconds.to_string(),
        "target": input.target,
    });
    let sent = github::Workflow {
        repo: &s.repo,
        workflow: &s.workflow,
        git_ref: &s.git_ref,
        inputs,
    };
    match github::dispatch(records, org, &who.email, &sent).await {
        Ok(()) => Ok(made),
        Err(e) => {
            set(
                records,
                org,
                &made.id,
                json!({ "status": "error", "message": e.message, "endedAt": now() }),
            )
            .await?;
            Err(e)
        }
    }
}

async fn going(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    let found = records
        .coll(MODULE)
        .find_one(doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": { "$in": LIVE.to_vec() } })
        .await?;
    Ok(found.as_ref().map(RecordView::from_doc))
}

/// Asks the runner to stop at its next report.
pub async fn stop(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<RecordView> {
    who.must_be_platform("stop stress tests")?;
    let run = live(records, org, MODULE, id).await?;
    let status = text(&run.values, "status");
    if !LIVE.contains(&status) {
        return Err(conflict("This stress test is over."));
    }
    let changes = if status == "queued" {
        json!({ "status": "aborted", "stopRequested": true, "message": "Stopped before it began.", "endedAt": now() })
    } else {
        json!({ "status": "stopping", "stopRequested": true, "message": format!("Stopped by {}.", who.email) })
    };
    set(records, org, id, changes).await
}

fn samples(records: &Records) -> Collection<Document> {
    records.db.collection(SAMPLES)
}

pub async fn ensure_indexes(records: &Records) -> mongodb::error::Result<()> {
    samples(records)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "run": 1, "at": 1 })
                .build(),
        )
        .await?;
    let keep = IndexOptions::builder()
        .expire_after(Duration::from_secs(30 * 86_400))
        .build();
    samples(records)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(keep)
                .build(),
        )
        .await?;
    let by_id = IndexModel::builder()
        .keys(doc! { "orgId": 1, "values.dispatchId": 1 })
        .build();
    records.coll(MODULE).create_index(by_id.clone()).await?;
    records.coll(crate::e2e::MODULE).create_index(by_id).await?;
    Ok(())
}

pub async fn list(records: &Records, org: &str, who: &Who) -> ApiResult<Value> {
    who.must_be_platform("see the stress tests")?;
    let rows: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null })
        .sort(doc! { "createdAt": -1 })
        .limit(50)
        .await?
        .try_collect()
        .await?;
    let mut items: Vec<RecordView> = rows.iter().map(RecordView::from_doc).collect();
    records
        .with_refs(org, records.module(MODULE)?, &mut items)
        .await?;
    let s = prefs::get::<StressSettings>(records, SETTINGS, org)
        .await?
        .settings;
    Ok(json!({
        "items": items.iter().map(RecordView::json).collect::<Vec<_>>(),
        "enabled": s.enabled, "allowedHost": s.allowed_host, "maxUsers": s.max_users,
        "maxDurationSeconds": s.max_duration_seconds, "project": s.project,
    }))
}

/// One run with what it measured so far: a point every report, oldest first.
pub async fn live_view(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    who.must_be_platform("see the stress tests")?;
    let run = live(records, org, MODULE, id).await?;
    let mut rows: Vec<Document> = samples(records)
        .find(doc! { "orgId": org, "run": id })
        .sort(doc! { "at": -1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    rows.reverse();
    let points: Vec<Value> = rows
        .iter()
        .map(|d| {
            let n = |k: &str| d.get_f64(k).unwrap_or(0.0);
            json!({
                "at": d.get_datetime("at").map(|t| util::iso(*t)).unwrap_or_default(),
                "users": n("users"), "rps": n("rps"), "requests": n("requests"), "errors": n("errors"),
                "p50Ms": n("p50"), "p95Ms": n("p95"), "p99Ms": n("p99"),
                "serverCpu": d.get_f64("cpu").ok(), "serverMemory": d.get_f64("memory").ok(),
            })
        })
        .collect();
    Ok(
        json!({ "run": run.json(), "samples": points, "live": LIVE.contains(&text(&run.values, "status")), "now": now() }),
    )
}

/* ------------------------------- what a runner says ------------------------------- */

const MAX_FIGURE: f64 = 1e9;

/// A figure a runner sent: zero for anything that is not a plain, finite, non-negative number.
fn figure(v: &Value, key: &str) -> f64 {
    v[key]
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map_or(0.0, |n| n.min(MAX_FIGURE))
}

fn rounded(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

/// The run a runner means: of its own project and organization only.
async fn find(records: &Records, caller: &Caller, dispatch: &str) -> ApiResult<RecordView> {
    let missing = || ApiError::not_found("No stress test matches this id.");
    let found = records
        .coll(MODULE)
        .find_one(
            doc! { "orgId": &caller.org, "deletedAt": Bson::Null, "values.dispatchId": dispatch },
        )
        .await?;
    found
        .as_ref()
        .map(RecordView::from_doc)
        .filter(|r| r.values.get("project") == Some(&json!(caller.project.id)))
        .ok_or_else(missing)
}

/// The runner begins: the limits are read again, and it learns what to do.
pub async fn claim(records: &Records, caller: &Caller, dispatch: &str) -> ApiResult<Value> {
    let run = find(records, caller, dispatch).await?;
    let status = text(&run.values, "status");
    if !LIVE.contains(&status) {
        return Ok(
            json!({ "accepted": false, "reason": format!("The stress test is already {status}.") }),
        );
    }
    let s = prefs::get::<StressSettings>(records, SETTINGS, &caller.org)
        .await?
        .settings;
    let (users, seconds) = (
        int(&run.values, "users"),
        int(&run.values, "durationSeconds"),
    );
    let fits = s.enabled
        && allowed(text(&run.values, "target"), &s.allowed_host)
        && users <= i64::from(s.max_users)
        && seconds <= i64::from(s.max_duration_seconds);
    if !fits {
        let why = "The limits changed: this stress test is no longer allowed.";
        set(
            records,
            &caller.org,
            &run.id,
            json!({ "status": "failed", "message": why, "endedAt": now() }),
        )
        .await?;
        return Ok(json!({ "accepted": false, "reason": why }));
    }
    let run = if status == "queued" {
        set(
            records,
            &caller.org,
            &run.id,
            json!({ "status": "running", "startedAt": now(), "lastReportAt": now() }),
        )
        .await?
    } else {
        run
    };
    let v = &run.values;
    Ok(json!({
        "accepted": true, "stop": text(v, "status") == "stopping",
        "run": { "scenario": text(v, "scenario"), "users": users, "durationSeconds": seconds, "rampSeconds": int(v, "rampSeconds"), "target": text(v, "target") },
    }))
}

/// A report of the last few seconds. The answer says whether the runner must stop.
pub async fn report(
    records: &Records,
    caller: &Caller,
    dispatch: &str,
    body: &Value,
) -> ApiResult<Value> {
    let run = find(records, caller, dispatch).await?;
    let status = text(&run.values, "status");
    if !LIVE.contains(&status) {
        return Ok(
            json!({ "stop": true, "reason": format!("The stress test is already {status}.") }),
        );
    }
    let org = &caller.org;
    let (users, requests, errors) = (
        figure(body, "users"),
        figure(body, "requests"),
        figure(body, "errors"),
    );
    let (p50, p95, p99, rps) = (
        figure(body, "p50Ms"),
        figure(body, "p95Ms"),
        figure(body, "p99Ms"),
        figure(body, "rps"),
    );
    samples(records)
        .insert_one(doc! { "orgId": org, "run": &run.id, "at": DateTime::now(), "users": users, "rps": rps, "requests": requests, "errors": errors, "p50": p50, "p95": p95, "p99": p99 })
        .await?;
    let s = prefs::get::<StressSettings>(records, SETTINGS, org)
        .await?
        .settings;
    let v = &run.values;
    let total = util::float(v, "requests").unwrap_or(0.0) + requests;
    let failed = util::float(v, "errors").unwrap_or(0.0) + errors;
    let mut changes = obj(json!({
        "requests": total, "errors": failed, "errorRate": if total > 0.0 { rounded(failed / total * 100.0) } else { 0.0 },
        "peakUsers": users.max(util::float(v, "peakUsers").unwrap_or(0.0)), "rps": rps, "p50Ms": p50, "p95Ms": p95, "p99Ms": p99,
        "lastReportAt": now(),
    }));
    let window = if requests > 0.0 {
        errors / requests * 100.0
    } else {
        0.0
    };
    let too_many =
        s.abort_error_percent > 0 && requests >= 20.0 && window > f64::from(s.abort_error_percent);
    let wanted = status == "stopping" || v.get("stopRequested") == Some(&json!(true));
    let mut reason = String::new();
    if too_many && !wanted {
        reason = format!(
            "Stopped: {}% of requests failed, over the limit of {}%.",
            rounded(window),
            s.abort_error_percent
        );
        changes.insert("stopRequested".into(), json!(true));
        changes.insert("message".into(), json!(reason));
    }
    if (too_many || wanted) || status == "queued" {
        changes.insert(
            "status".into(),
            json!(if too_many || wanted {
                "stopping"
            } else {
                "running"
            }),
        );
    }
    let done = set(records, org, &run.id, Value::Object(changes)).await?;
    let stop = text(&done.values, "status") == "stopping";
    if reason.is_empty() && stop {
        reason = text(&done.values, "message").to_owned();
    }
    Ok(json!({ "stop": stop, "reason": reason }))
}

/// How full the server was at a report, told by Tech right after it. Kept with the report; a server that is too full in
/// two reports after each other stops the run at its next one.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.kind != LOAD || ev.source != "tech" {
        return Ok(());
    }
    let org = ev.org_id.as_str();
    let said = &ev.data["values"];
    let id = said["run"].as_str().unwrap_or_default();
    let Some(run) = records.get(org, MODULE, id).await? else {
        return Ok(());
    };
    if run.deleted_at.is_some() || !LIVE.contains(&text(&run.values, "status")) {
        return Ok(());
    }
    let last: Vec<Document> = samples(records)
        .find(doc! { "orgId": org, "run": id })
        .sort(doc! { "at": -1 })
        .limit(2)
        .await?
        .try_collect()
        .await?;
    let Some(newest) = last.first() else {
        return Ok(());
    };
    let (cpu, memory) = (figure(said, "cpu"), figure(said, "memory"));
    samples(records)
        .update_one(
            doc! { "_id": newest.get("_id") },
            doc! { "$set": { "cpu": cpu, "memory": memory } },
        )
        .await?;
    let s = prefs::get::<StressSettings>(records, SETTINGS, org)
        .await?
        .settings;
    let most = f64::from(s.stop_server_percent);
    let before = |k: &str| last.get(1).and_then(|d| d.get_f64(k).ok()).unwrap_or(0.0);
    let too_full = |now: f64, k: &str| most > 0.0 && now >= most && before(k) >= most;
    let what = if too_full(cpu, "cpu") {
        format!("the processor of the server was {}% busy", rounded(cpu))
    } else if too_full(memory, "memory") {
        format!("the memory of the server was {}% full", rounded(memory))
    } else {
        return Ok(());
    };
    if text(&run.values, "status") == "running" {
        let why = format!("Stopped: {what}, over the limit of {most}%.");
        let changes = json!({ "status": "stopping", "stopRequested": true, "message": why });
        set(records, org, id, changes).await?;
    }
    Ok(())
}

/// How the run ended, with its own totals when the runner has them.
pub async fn finish(
    records: &Records,
    caller: &Caller,
    dispatch: &str,
    body: &Value,
) -> ApiResult<Value> {
    let run = find(records, caller, dispatch).await?;
    let status = text(&run.values, "status");
    if !LIVE.contains(&status) {
        return Ok(json!({ "status": status }));
    }
    let stopped = status == "stopping" || run.values.get("stopRequested") == Some(&json!(true));
    let outcome = match body["outcome"].as_str() {
        Some("failed") => "failed",
        Some("aborted") => "aborted",
        _ if stopped => "aborted",
        _ => "completed",
    };
    let mut changes = obj(json!({ "status": outcome, "endedAt": now() }));
    let summary = &body["summary"];
    for (key, from) in [
        ("requests", "requests"),
        ("errors", "errors"),
        ("rps", "rps"),
        ("p50Ms", "p50Ms"),
        ("p95Ms", "p95Ms"),
        ("p99Ms", "p99Ms"),
    ] {
        if summary[from].is_number() {
            changes.insert(key.into(), json!(figure(summary, from)));
        }
    }
    if summary["requests"].is_number() {
        let (r, e) = (figure(summary, "requests"), figure(summary, "errors"));
        changes.insert(
            "errorRate".into(),
            json!(if r > 0.0 { rounded(e / r * 100.0) } else { 0.0 }),
        );
    }
    if let Some(m) = body["message"].as_str().filter(|m| !m.trim().is_empty()) {
        changes.insert("message".into(), json!(crate::report::clean_line(m, 300)));
    }
    set(records, &caller.org, &run.id, Value::Object(changes)).await?;
    Ok(json!({ "status": outcome }))
}

/// Every minute: gives up runs whose runner never came or went silent.
pub async fn tick(records: &Records) -> Result<(), String> {
    for org in portal_engine::schedule::orgs(records).await? {
        if let Err(e) = sweep(records, &org, DateTime::now().timestamp_millis()).await {
            tracing::warn!(org, error = %e.message, "the stress tests were not checked");
        }
    }
    Ok(())
}

fn millis(s: &str) -> Option<i64> {
    DateTime::parse_rfc3339_str(s)
        .ok()
        .map(DateTime::timestamp_millis)
}

/// What is wrong with a live run at `at` milliseconds, if anything: its status then, and why.
pub fn lost(run: &RecordView, at: i64) -> Option<(&'static str, &'static str)> {
    let v = &run.values;
    if text(v, "status") == "queued" {
        let made = millis(&run.created_at)?;
        return (at - made > UNCLAIMED_MS)
            .then_some(("timed-out", "No runner picked this stress test up."));
    }
    let began = millis(text(v, "startedAt"));
    let last = millis(text(v, "lastReportAt")).or(began)?;
    if at - last > SILENT_MS {
        return Some(("failed", "The runner stopped reporting."));
    }
    let planned = int(v, "durationSeconds") * 1000 + OVERRUN_MS;
    began
        .filter(|b| at - b > planned)
        .map(|_| ("failed", "The stress test ran far past its length."))
}

pub async fn sweep(records: &Records, org: &str, at: i64) -> ApiResult<()> {
    let rows: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": { "$in": LIVE.to_vec() } })
        .limit(20)
        .await?
        .try_collect()
        .await?;
    for d in &rows {
        let run = RecordView::from_doc(d);
        if let Some((status, why)) = lost(&run, at) {
            set(
                records,
                org,
                &run.id,
                json!({ "status": status, "message": why, "endedAt": now() }),
            )
            .await?;
        }
    }
    Ok(())
}

/* ----------------------------------- the routes ----------------------------------- */

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ci/stress/{dispatch}/claim", post(claim_route))
        .route("/ci/stress/{dispatch}/report", post(report_route))
        .route("/ci/stress/{dispatch}/finish", post(finish_route))
}

/// What a runner posted, with or without a content type: a JSON object. An empty body is allowed for a finish.
fn parsed(body: &Bytes, needed: bool) -> ApiResult<Value> {
    if body.iter().all(u8::is_ascii_whitespace) && !needed {
        return Ok(json!({}));
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Send a JSON object.",
        )),
    }
}

async fn claim_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(dispatch): Path<String>,
) -> ApiResult<Json<Value>> {
    let caller = enter(&s, &headers).await?;
    Ok(Json(claim(&s.records, &caller, &dispatch).await?))
}

async fn report_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(dispatch): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let caller = enter(&s, &headers).await?;
    let body = parsed(&body, true)?;
    Ok(Json(report(&s.records, &caller, &dispatch, &body).await?))
}

async fn finish_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(dispatch): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let caller = enter(&s, &headers).await?;
    let body = parsed(&body, false)?;
    Ok(Json(finish(&s.records, &caller, &dispatch, &body).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_addresses_below_the_staging_host_may_be_loaded() {
        let ok = |t: &str| allowed(t, "staging.example.com");
        assert!(
            ok("https://staging.example.com") && ok("https://api.staging.example.com/v1?x=1#y")
        );
        assert!(ok("https://STAGING.example.com:443/") && ok("https://staging.example.com?x"));
        for bad in [
            "http://staging.example.com",
            "https://example.com",
            "https://evilstaging.example.com",
            "https://staging.example.com.evil.net",
            "https://staging.example.com@evil.net",
            "https://user@staging.example.com",
            "https://staging.example.com:8443",
            "https://staging.example.com /x",
            "https://10.0.0.1",
            "https://localhost",
            "",
        ] {
            assert!(!ok(bad), "{bad}");
        }
        assert!(!allowed("https://staging.example.com", ""));
        assert!(
            staging("staging.example.com")
                && staging("api.staging.example.com")
                && !staging("stagingx.example.com")
        );
    }

    #[test]
    fn limits_must_make_sense_and_name_a_staging_host() {
        assert!(StressSettings::default().check().is_ok());
        let bad = |edit: fn(&mut StressSettings)| {
            let mut s = StressSettings::default();
            edit(&mut s);
            s.check().unwrap_err().extra.unwrap().1
        };
        assert!(bad(|s| s.repo = "x".into())["repo"].is_string());
        assert!(bad(|s| s.workflow = "a b".into())["workflow"].is_string());
        assert!(bad(|s| s.git_ref = "a..b".into())["ref"].is_string());
        assert!(bad(|s| s.allowed_host = "example.com".into())["allowedHost"].is_string());
        assert!(bad(|s| s.allowed_host = "nodot".into())["allowedHost"].is_string());
        assert!(bad(|s| s.max_users = 0)["maxUsers"].is_string());
        assert!(bad(|s| s.max_users = 100_001)["maxUsers"].is_string());
        assert!(bad(|s| s.max_duration_seconds = 5)["maxDurationSeconds"].is_string());
        assert!(bad(|s| s.abort_error_percent = 101)["abortErrorPercent"].is_string());
        assert!(bad(|s| s.stop_server_percent = 101)["stopServerPercent"].is_string());
        assert!(bad(|s| s.enabled = true)["enabled"].is_string());
        let on = StressSettings {
            enabled: true,
            project: "p".into(),
            repo: "a/b".into(),
            workflow: "stress.yml".into(),
            allowed_host: "staging.example.com".into(),
            ..StressSettings::default()
        };
        assert!(on.check().is_ok());
    }

    #[test]
    fn figures_from_a_runner_are_plain_numbers() {
        let v = json!({ "a": 3.26, "b": -1, "c": "7", "d": 1e12 });
        assert_eq!(
            (
                figure(&v, "a"),
                figure(&v, "b"),
                figure(&v, "c"),
                figure(&v, "none")
            ),
            (3.26, 0.0, 0.0, 0.0)
        );
        assert_eq!(figure(&v, "d"), MAX_FIGURE);
        assert_eq!(rounded(12.345), 12.3);
    }
}
