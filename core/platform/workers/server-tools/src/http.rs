//! What Tech may ask, on the platform's private network only. Every request carries the token both hold and names the
//! person it is for (`x-internal-actor`); whatever changes something also says why. Tech lets nobody but the platform's
//! admins through, and this program writes every action down itself.

use crate::store::{is_id, new_id, outdated};
use crate::work::{Asker, Shared};
use crate::{backup, builds, clone, commands, installers, redact, restore};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::internal::ACTOR;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::AsyncReadExt;

pub struct No(StatusCode, String);

impl From<String> for No {
    fn from(why: String) -> Self {
        Self(StatusCode::CONFLICT, why)
    }
}

impl IntoResponse for No {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

type Answer = Result<Json<Value>, No>;

fn missing(what: &str) -> No {
    No(StatusCode::NOT_FOUND, what.into())
}

fn person(h: &HeaderMap) -> Option<String> {
    let v = h.get(ACTOR)?.to_str().ok()?.trim().to_lowercase();
    (v.contains('@') && v.len() <= 200).then_some(v)
}

async fn guard(State(t): State<Shared>, req: Request, next: Next) -> Response {
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    if !portal_engine::token_matches(&t.settings.token, auth) || person(req.headers()).is_none() {
        return No(StatusCode::UNAUTHORIZED, "This call is not allowed.".into()).into_response();
    }
    next.run(req).await
}

fn looker(h: &HeaderMap) -> Asker {
    Asker {
        by: person(h).unwrap_or_default(),
        reason: String::new(),
    }
}

/// Work that goes on to its end and its line in the audit log when whoever asked is gone: restarting Tech ends the very
/// request that asked for it.
async fn to_the_end(work: impl Future<Output = Answer> + Send + 'static) -> Answer {
    tokio::spawn(work)
        .await
        .unwrap_or_else(|e| Err(No(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())))
}

/// Who asks for a change, with the reason they gave.
fn asker(h: &HeaderMap, reason: &str) -> Result<Asker, No> {
    let reason = reason.trim();
    if !(3..=300).contains(&reason.chars().count()) {
        return Err(No(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Say why, in 3 to 300 characters.".into(),
        ));
    }
    Ok(Asker {
        by: person(h).unwrap_or_default(),
        reason: reason.to_owned(),
    })
}

async fn status(State(t): State<Shared>) -> Answer {
    let backups = t.store.backups();
    let whole: Vec<_> = backups.iter().filter(|b| b.file).collect();
    let room = t.store.room().await;
    let staging = match clone::target(&t).await {
        Ok(_) => json!({ "ready": true }),
        Err(why) => json!({ "ready": false, "why": why }),
    };
    let (project, service) = t.settings.staging.clone().unwrap_or_default();
    Ok(Json(json!({
        "project": t.settings.project, "databases": t.settings.databases, "job": t.current(),
        "store": { "files": whole.len(), "bytes": whole.iter().map(|b| b.bytes).sum::<u64>(),
            "free": room.map(|r| r.0), "total": room.map(|r| r.1) },
        "staging": staging, "stagingName": format!("{project}/{service}"), "stagingPhrase": clone::PHRASE,
        "installers": t.settings.installers.is_some(),
    })))
}

async fn databases(State(t): State<Shared>, Path(service): Path<String>) -> Answer {
    if !t.settings.databases.contains(&service) {
        return Err(missing("There is no such database here."));
    }
    Ok(Json(
        json!({ "databases": clone::databases(&t, &service).await? }),
    ))
}

async fn backups(State(t): State<Shared>) -> Answer {
    Ok(Json(
        json!({ "backups": t.store.backups(), "job": t.current() }),
    ))
}

#[derive(Deserialize)]
struct Take {
    source: String,
    #[serde(default)]
    kind: String,
    reason: String,
}

async fn take(State(t): State<Shared>, h: HeaderMap, Json(i): Json<Take>) -> Answer {
    let who = asker(&h, &i.reason)?;
    let kind = if i.kind.is_empty() { "manual" } else { &i.kind };
    Ok(Json(
        json!({ "job": backup::start(&t, &i.source, kind, who)? }),
    ))
}

#[derive(Deserialize)]
struct Why {
    reason: String,
}

async fn remove(
    State(t): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(i): Json<Why>,
) -> Answer {
    let who = asker(&h, &i.reason)?;
    let b = t
        .store
        .backup(&id)
        .ok_or_else(|| missing("This backup is not there any more."))?;
    if t.current()
        .is_some_and(|j| j.backup == id || j.what.contains(&id))
    {
        return Err("This backup is being used right now.".to_owned().into());
    }
    t.audit(&who, "delete-backup", &id, "done", json!(b.databases.len()))?;
    t.store.drop_backup(&id)?;
    Ok(Json(json!({ "deleted": id })))
}

#[derive(Deserialize)]
struct Prune {
    keep: usize,
    reason: String,
}

async fn prune(State(t): State<Shared>, h: HeaderMap, Json(i): Json<Prune>) -> Answer {
    let who = asker(&h, &i.reason)?;
    let old = outdated(&t.store.backups(), i.keep);
    if !old.is_empty() {
        t.audit(
            &who,
            "delete-old-backups",
            &old.join(", "),
            "done",
            json!({ "keep": i.keep }),
        )?;
    }
    for id in &old {
        t.store.drop_backup(id)?;
    }
    Ok(Json(json!({ "deleted": old })))
}

async fn download(
    State(t): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, No> {
    let gone = || missing("The file of this backup is not there any more.");
    let b = t.store.backup(&id).filter(|b| b.file).ok_or_else(gone)?;
    let file = tokio::fs::File::open(t.store.archive(&id))
        .await
        .map_err(|_| gone())?;
    t.audit(
        &looker(&h),
        "download-backup",
        &id,
        "done",
        json!({ "bytes": b.bytes }),
    )?;
    Ok(sent(file, b.bytes, "application/gzip"))
}

/// A file, piece by piece.
fn sent(file: tokio::fs::File, bytes: u64, kind: &'static str) -> Response {
    let pieces = futures::stream::try_unfold(file, |mut f| async move {
        let mut piece = vec![0_u8; 256 * 1024];
        let n = f.read(&mut piece).await?;
        piece.truncate(n);
        Ok::<_, std::io::Error>((n > 0).then(|| (Bytes::from(piece), f)))
    });
    let mut res = Body::from_stream(pieces).into_response();
    let headers = res.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(bytes));
    res
}

#[derive(Deserialize)]
struct Upload {
    source: String,
    size: u64,
    reason: String,
}

async fn upload(State(t): State<Shared>, h: HeaderMap, Json(i): Json<Upload>) -> Answer {
    let who = asker(&h, &i.reason)?;
    if !t.settings.databases.contains(&i.source) {
        return Err(missing("There is no such database here."));
    }
    if let Some((free, _)) = t.store.room().await
        && free < i.size.saturating_add(t.settings.spare)
    {
        return Err("The disk has no room for this file.".to_owned().into());
    }
    t.store.sweep_parts(86_400_000);
    let id = new_id();
    t.audit(
        &who,
        "upload-backup",
        &id,
        "asked",
        json!({ "bytes": i.size }),
    )?;
    Ok(Json(json!({ "id": id, "piece": backup::PIECE })))
}

#[derive(Deserialize)]
struct At {
    at: u64,
}

async fn piece(
    State(t): State<Shared>,
    Path(id): Path<String>,
    Query(q): Query<At>,
    body: Bytes,
) -> Answer {
    if !is_id(&id) || t.store.archive(&id).exists() {
        return Err(missing("This upload is over. Start again."));
    }
    Ok(Json(
        json!({ "have": backup::add_piece(&t, &id, q.at, &body)? }),
    ))
}

#[derive(Deserialize)]
struct Finish {
    source: String,
    name: String,
    size: u64,
    reason: String,
}

async fn finish(
    State(t): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(i): Json<Finish>,
) -> Answer {
    let who = asker(&h, &i.reason)?;
    if !is_id(&id) || !t.settings.databases.contains(&i.source) || t.store.archive(&id).exists() {
        return Err(missing("This upload is over. Start again."));
    }
    to_the_end(async move {
        match backup::finish_upload(&t, &id, &i.source, &i.name, i.size, &who).await {
            Ok(b) => {
                t.audit(
                    &who,
                    "upload-backup",
                    &id,
                    "done",
                    json!({ "sha256": b.sha256 }),
                )?;
                Ok(Json(json!({ "backup": b })))
            }
            Err(e) => {
                t.audit(&who, "upload-backup", &id, "failed", json!(e))?;
                Err(e.into())
            }
        }
    })
    .await
}

#[derive(Deserialize)]
struct Restore {
    databases: Vec<String>,
    confirm: String,
    reason: String,
}

async fn put_back(
    State(t): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(i): Json<Restore>,
) -> Answer {
    let who = asker(&h, &i.reason)?;
    let b = t
        .store
        .backup(&id)
        .ok_or_else(|| missing("This backup is not there any more."))?;
    Ok(Json(
        json!({ "job": restore::start(&t, b, i.databases, &i.confirm, who)? }),
    ))
}

#[derive(Deserialize)]
struct Copy {
    databases: Vec<String>,
    #[serde(default)]
    known: Vec<String>,
    confirm: String,
    reason: String,
}

async fn copy(State(t): State<Shared>, h: HeaderMap, Json(i): Json<Copy>) -> Answer {
    let who = asker(&h, &i.reason)?;
    Ok(Json(
        json!({ "job": clone::start(&t, i.databases, i.known, &i.confirm, who)? }),
    ))
}

async fn containers(State(t): State<Shared>, Query(q): Query<Usage>) -> Answer {
    let mut rows = t.docker.containers(&t.settings.project).await?;
    let up: Vec<String> = rows
        .iter()
        .filter(|r| r["running"] == true)
        .filter_map(|r| r["id"].as_str().map(str::to_owned))
        .collect();
    if q.usage {
        let ids: Vec<&str> = up.iter().map(String::as_str).collect();
        // The list is worth showing without the numbers.
        let usage = t.docker.usage(&ids).await.unwrap_or_default();
        for r in &mut rows {
            r["usage"] = usage
                .iter()
                .find(|u| u["id"] == r["id"])
                .cloned()
                .unwrap_or(Value::Null);
        }
    }
    for r in &mut rows {
        r["guarded"] = json!(
            t.settings
                .is_guarded(r["service"].as_str().unwrap_or_default())
        );
        r["own"] = json!(r["service"] == t.settings.own.as_str());
    }
    Ok(Json(json!({ "containers": rows })))
}

#[derive(Deserialize)]
struct Usage {
    #[serde(default)]
    usage: bool,
}

#[derive(Deserialize)]
struct Tail {
    #[serde(default)]
    tail: Option<u32>,
}

async fn logs(
    State(t): State<Shared>,
    h: HeaderMap,
    Path(service): Path<String>,
    Query(q): Query<Tail>,
) -> Answer {
    let id = t
        .docker
        .find(&t.settings.project, &service)
        .await?
        .ok_or_else(|| missing("There is no such container."))?;
    t.looks(&looker(&h), &service)?;
    let tail = q.tail.unwrap_or(200).clamp(1, 2000);
    let args = ["logs", "--timestamps", "--tail", &tail.to_string(), &id];
    let (out, err) = t.docker.both(&args, Duration::from_secs(30)).await?;
    // Both streams, in the order of their times.
    let mut lines: Vec<&str> = out.lines().chain(err.lines()).collect();
    lines.sort_by_key(|l| l.split(' ').next().unwrap_or_default().to_owned());
    let from = lines.len().saturating_sub(tail as usize);
    let lines: Vec<String> = lines[from..].iter().map(|l| redact::clean(l)).collect();
    Ok(Json(json!({ "service": service, "lines": lines })))
}

async fn switch(
    State(t): State<Shared>,
    h: HeaderMap,
    Path((service, action)): Path<(String, String)>,
    Json(i): Json<Why>,
) -> Answer {
    let who = asker(&h, &i.reason)?;
    if !["start", "stop", "restart"].contains(&action.as_str()) {
        return Err(missing("There is no such action."));
    }
    let refused = if service == t.settings.own {
        Some("The server tools cannot switch themselves.")
    } else if action == "stop" && t.settings.is_guarded(&service) {
        Some("Everything depends on this one: it can be restarted, not stopped.")
    } else if action != "start" && t.current().is_some_and(|j| j.kind != builds::KIND) {
        Some("A backup, restore or copy is running. Wait until it has ended.")
    } else {
        None
    };
    if let Some(why) = refused {
        t.audit(&who, &action, &service, "refused", json!(why))?;
        return Err(why.to_owned().into());
    }
    to_the_end(async move {
        t.audit(&who, &action, &service, "asked", Value::Null)?;
        let done = t.switch(&service, &action).await;
        let (outcome, detail) = done
            .as_ref()
            .map_or_else(|e| ("failed", json!(e)), |()| ("done", Value::Null));
        t.audit(&who, &action, &service, outcome, detail)?;
        done?;
        Ok(Json(json!({ "service": service, "action": action })))
    })
    .await
}

async fn ready() -> Answer {
    Ok(Json(json!({ "commands": commands::list() })))
}

async fn command(
    State(t): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(i): Json<Why>,
) -> Answer {
    let changes = commands::READY.iter().any(|r| r.id == id && r.changes);
    let who = if changes {
        asker(&h, &i.reason)?
    } else {
        Asker {
            reason: i.reason,
            ..looker(&h)
        }
    };
    Ok(Json(commands::run(&t, &id, &who).await?))
}

async fn trail(State(t): State<Shared>) -> Answer {
    Ok(Json(
        json!({ "lines": t.store.trail(500), "jobs": t.store.jobs() }),
    ))
}

async fn installed(State(t): State<Shared>) -> Answer {
    Ok(Json(installers::list(&t)))
}

async fn tidy(State(t): State<Shared>, h: HeaderMap, Json(i): Json<Prune>) -> Answer {
    let who = asker(&h, &i.reason)?;
    Ok(Json(installers::tidy(&t, i.keep, &who)?))
}

#[derive(Deserialize)]
struct Build {
    /// Ids of apps; empty for every app that is built here.
    #[serde(default)]
    apps: Vec<String>,
    /// Empty for the one after the newest.
    #[serde(default)]
    version: String,
    reason: String,
}

async fn build(State(t): State<Shared>, h: HeaderMap, Json(i): Json<Build>) -> Answer {
    let who = asker(&h, &i.reason)?;
    let job = builds::start(&t, &i.apps, i.version.trim(), who)?;
    Ok(Json(json!({ "job": job })))
}

async fn stop_build(State(t): State<Shared>, h: HeaderMap, Json(i): Json<Why>) -> Answer {
    let who = asker(&h, &i.reason)?;
    builds::stop(&t, &who).await?;
    Ok(Json(json!({ "stopped": true })))
}

async fn app_file(
    State(t): State<Shared>,
    h: HeaderMap,
    Path((app, version, name)): Path<(String, String, String)>,
) -> Result<Response, No> {
    let gone = || missing("This file is not there any more.");
    let (path, bytes) = installers::file(&t, &app, &version, &name).ok_or_else(gone)?;
    let file = tokio::fs::File::open(path).await.map_err(|_| gone())?;
    t.audit(
        &looker(&h),
        "download-app",
        &name,
        "done",
        json!({ "app": app, "version": version }),
    )?;
    let kind = if name.ends_with(".apk") {
        "application/vnd.android.package-archive"
    } else {
        "application/octet-stream"
    };
    Ok(sent(file, bytes, kind))
}

pub fn router(tools: Shared) -> Router {
    Router::new()
        .route("/status", get(status))
        .route("/databases/{service}", get(databases))
        .route("/backups", get(backups).post(take))
        .route("/backups/prune", post(prune))
        .route("/backups/{id}/delete", post(remove))
        .route("/backups/{id}/file", get(download))
        .route("/backups/{id}/restore", post(put_back))
        .route("/uploads", post(upload))
        .route(
            "/uploads/{id}",
            post(piece).layer(DefaultBodyLimit::max(backup::PIECE)),
        )
        .route("/uploads/{id}/finish", post(finish))
        .route("/clone", post(copy))
        .route("/containers", get(containers))
        .route("/containers/{service}/logs", get(logs))
        .route("/containers/{service}/{action}", post(switch))
        .route("/commands", get(ready))
        .route("/commands/{id}", post(command))
        .route("/installers", get(installed))
        .route("/installers/tidy", post(tidy))
        .route("/installers/build", post(build))
        .route("/installers/stop", post(stop_build))
        .route("/installers/{app}/{version}/{name}/file", get(app_file))
        .route("/audit", get(trail))
        .layer(from_fn_with_state(tools.clone(), guard))
        .route("/health", get(|| async { "ok" }))
        .with_state(tools)
}
