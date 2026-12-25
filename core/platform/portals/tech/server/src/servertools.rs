//! Backups, restores, the copy to staging, containers, ready-made commands and the files of the apps. Tech does none of it
//! itself: `workers/server-tools` is the only program that speaks to Docker, and it writes down every action. Tech lets
//! nobody but dashapp's platform admins through, asks for the code of the server's keys when that is on, tells the
//! event log what was done, and starts what the schedules ask for.

use crate::clock::{HOUR_MS, format, now_ms};
use crate::routes::platform;
use crate::{schedule, settings, store, trail, unlock};
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use mongodb::bson::Document;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

pub const EVERY: Duration = Duration::from_secs(300);
/// Who the schedules act as, in the audit log of the tools.
pub const CLOCK: &str = "schedule@tech.dashapp.cloud";
/// Restarting a service and checking a sent file take their time.
const PATIENCE: Duration = Duration::from_secs(150);

struct Line {
    base: String,
    token: String,
    client: reqwest::Client,
}

/// How the tools are reached; nothing on a server without them.
#[derive(Clone, Default)]
pub struct ServerTools(Option<Arc<Line>>);

impl ServerTools {
    pub fn at(base: &str, token: &str) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(4))
            .no_proxy()
            .build();
        let base = base.trim_end_matches('/').to_owned();
        Self(client.ok().filter(|_| !base.is_empty()).map(|client| {
            Arc::new(Line {
                base,
                token: token.to_owned(),
                client,
            })
        }))
    }

    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).unwrap_or_default().trim().to_owned();
        Self::at(&get("SERVER_TOOLS_URL"), &get("SERVER_TOOLS_TOKEN"))
    }

    /// Asks the tools for `who`; an answer that is no success is an error in their own words.
    async fn send(
        &self,
        method: Method,
        path: &str,
        who: &str,
        body: Bytes,
    ) -> ApiResult<reqwest::Response> {
        let Some(line) = &self.0 else {
            return Err(ApiError::not_found(
                "The server tools are not set up on this server.",
            ));
        };
        let mut req = line
            .client
            .request(method, format!("{}{path}", line.base))
            .bearer_auth(&line.token)
            .header(portal_engine::internal::ACTOR, who);
        // A download takes as long as the file is big.
        if !path.ends_with("/file") {
            req = req.timeout(PATIENCE);
        }
        if !body.is_empty() {
            req = req
                .header(header::CONTENT_TYPE, "application/json")
                .body(body);
        }
        let res = req.send().await.map_err(|e| {
            tracing::warn!(error = %e, "server tools");
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                "The server tools do not answer. Try again in a minute.",
            )
        })?;
        if res.status().is_success() {
            return Ok(res);
        }
        // Their 401 is about Tech's own token, never about the person.
        let status = match res.status() {
            StatusCode::UNAUTHORIZED => StatusCode::BAD_GATEWAY,
            s => s,
        };
        let said: Value = res.json().await.unwrap_or_default();
        let why = said["error"]
            .as_str()
            .unwrap_or("The server tools could not do this.");
        Err(ApiError::new(status, why))
    }

    /// Whether this server has them.
    pub fn there(&self) -> bool {
        self.0.is_some()
    }

    pub async fn get(&self, path: &str, who: &str) -> ApiResult<Value> {
        read(self.send(Method::GET, path, who, Bytes::new()).await?).await
    }

    async fn post(&self, path: &str, who: &str, body: &Value) -> ApiResult<Value> {
        let body = Bytes::from(body.to_string());
        read(self.send(Method::POST, path, who, body).await?).await
    }
}

async fn read(res: reqwest::Response) -> ApiResult<Value> {
    res.json().await.map_err(|e| ApiError::internal(&e))
}

pub fn router(tools: ServerTools) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/tech/server-tools", get(overview))
        .route("/o/{org}/tech/server-tools/{*path}", get(look).post(act))
        .route("/o/{org}/tech/server-tools-file/{id}", get(file))
        .route(
            "/o/{org}/tech/server-tools-app/{app}/{version}/{name}",
            get(app_file),
        )
        .layer(Extension(tools))
}

/// The pieces of a backup file somebody sends from their own computer.
pub fn uploads(tools: ServerTools) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/tech/server-tools-piece/{id}", post(piece))
        .layer(Extension(tools))
}

/// What the page needs first: whether there are tools, what they may touch, the schedules, and whether a code is asked.
async fn overview(
    State(s): State<AppState>,
    Extension(tools): Extension<ServerTools>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = platform(&s, &headers, &org).await?;
    let mut all = summary(&s.records, &tools, &user.email).await?;
    let lock = unlock::state(&s.records, &user.email).await?;
    all["history"] = json!(trail::under(&s.records, settings::SERVER_PLACE, "settings:").await?);
    all["locked"] = json!(lock["on"] == true && lock["openUntil"].is_null());
    Ok(Json(all))
}

async fn summary(records: &Records, tools: &ServerTools, who: &str) -> ApiResult<Value> {
    if tools.0.is_none() {
        return Ok(json!({ "configured": false, "reachable": false }));
    }
    let mut all = match tools.get("/status", who).await {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "configured": true, "reachable": false, "why": e.message })),
    };
    let kept = store::shown(&records.db, settings::SERVER_PLACE).await?;
    let (sched, keep) = settings::backup_schedule(&kept);
    all["configured"] = json!(true);
    all["reachable"] = json!(true);
    all["schedule"] = json!({
        "enabled": sched.enabled, "keepLast": keep,
        "nextRunAt": schedule::next_run_at(&sched, now_ms()).map(format),
    });
    all["installerRule"] = kept["installers"].clone();
    Ok(all)
}

/// Letters, digits and dashes between single slashes: a path of the tools and nothing cleverer.
fn plain(path: &str) -> bool {
    path.split('/').all(|p| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}

fn known_path(path: &str) -> ApiResult<()> {
    let first = path.split('/').next().unwrap_or_default();
    let ours = [
        "databases",
        "backups",
        "uploads",
        "clone",
        "containers",
        "commands",
        "installers",
        "audit",
    ];
    if plain(path) && ours.contains(&first) && !path.ends_with("/file") {
        return Ok(());
    }
    Err(ApiError::not_found("There is no such server tool."))
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    usage: bool,
    #[serde(default)]
    tail: Option<u32>,
}

async fn look(
    State(s): State<AppState>,
    Extension(tools): Extension<ServerTools>,
    headers: HeaderMap,
    Path((org, path)): Path<(String, String)>,
    Query(q): Query<Asked>,
) -> ApiResult<Json<Value>> {
    let user = platform(&s, &headers, &org).await?;
    known_path(&path)?;
    let tail = q.tail.unwrap_or(200);
    let path = format!("/{path}?usage={}&tail={tail}", q.usage);
    Ok(Json(tools.get(&path, &user.email).await?))
}

async fn act(
    State(s): State<AppState>,
    Extension(tools): Extension<ServerTools>,
    headers: HeaderMap,
    Path((org, path)): Path<(String, String)>,
    Json(mut body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let user = platform(&s, &headers, &org).await?;
    known_path(&path)?;
    unlock::check(&s.records, &user.email).await?;
    if path == "clone" {
        body["known"] = json!(known_words(&s.records));
    }
    let done = tools.post(&format!("/{path}"), &user.email, &body).await;
    let outcome = done.as_ref().map_or("refused", |_| "accepted");
    tell(&s.records, &org, &user.email, &path, &body, outcome).await?;
    Ok(Json(done?))
}

/// The whole backup, as a file: everything the platform knows is in it, so it asks for the code too.
async fn file(
    State(s): State<AppState>,
    Extension(tools): Extension<ServerTools>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let user = platform(&s, &headers, &org).await?;
    if !plain(&id) {
        return Err(ApiError::not_found("There is no such backup."));
    }
    unlock::check(&s.records, &user.email).await?;
    let path = format!("/backups/{id}/file");
    let sent = tools
        .send(Method::GET, &path, &user.email, Bytes::new())
        .await?;
    let what = format!("backups/{id}/download");
    tell(&s.records, &org, &user.email, &what, &json!({}), "accepted").await?;
    let name = format!("backup-{id}.archive.gz");
    Ok(handed_on(sent, "application/gzip", &name))
}

/// The answer of the tools as a file to keep, piece by piece.
fn handed_on(sent: reqwest::Response, kind: &'static str, name: &str) -> Response {
    let length = sent.headers().get(header::CONTENT_LENGTH).cloned();
    let pieces = futures::stream::try_unfold(sent, |mut r| async move {
        Ok::<_, reqwest::Error>(r.chunk().await?.map(|piece| (piece, r)))
    });
    let mut res = Body::from_stream(pieces).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if let Some(v) = length {
        h.insert(header::CONTENT_LENGTH, v);
    }
    res
}

/// A file of an app, to install. It holds no secret, so it asks for no code; the tools write down who took it.
async fn app_file(
    State(s): State<AppState>,
    Extension(tools): Extension<ServerTools>,
    headers: HeaderMap,
    Path((org, app, version, name)): Path<(String, String, String, String)>,
) -> ApiResult<Response> {
    let user = platform(&s, &headers, &org).await?;
    let fine = |p: &str| !p.starts_with('.') && p.split('.').all(plain);
    if !plain(&app) || !fine(&version) || !fine(&name) {
        return Err(ApiError::not_found("There is no such file."));
    }
    let path = format!("/installers/{app}/{version}/{name}/file");
    let sent = tools
        .send(Method::GET, &path, &user.email, Bytes::new())
        .await?;
    let what = format!("installers/{app}/{version}/download");
    tell(&s.records, &org, &user.email, &what, &json!({}), "accepted").await?;
    let kind = if name.ends_with(".apk") {
        "application/vnd.android.package-archive"
    } else {
        "application/octet-stream"
    };
    Ok(handed_on(sent, kind, &name))
}

#[derive(Deserialize)]
struct At {
    at: u64,
}

async fn piece(
    State(s): State<AppState>,
    Extension(tools): Extension<ServerTools>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<At>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let user = platform(&s, &headers, &org).await?;
    if !plain(&id) {
        return Err(ApiError::not_found("There is no such upload."));
    }
    unlock::check(&s.records, &user.email).await?;
    let path = format!("/uploads/{id}?at={}", q.at);
    let res = tools.send(Method::POST, &path, &user.email, body).await?;
    Ok(Json(read(res).await?))
}

/// Tells the event log (Logs keeps it): the audit log of the tools themselves is on the server, this copy is not.
async fn tell(
    records: &Records,
    org: &str,
    by: &str,
    path: &str,
    body: &Value,
    outcome: &str,
) -> ApiResult<()> {
    let values = json!({ "action": path, "reason": body["reason"], "databases": body["databases"], "outcome": outcome });
    let data = json!({ "id": portal_engine::seal::token(12), "title": path, "values": values, "changed": [], "source": null });
    let ev = Envelope::new("tech.server-actions.created", "tech", org, by, 0, data);
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Words of DashApp's own definitions. The copy to staging masks every text it does not know, and these say nothing
/// about anybody: names of portals, modules and fields, and the values of choices.
fn known_words(records: &Records) -> Vec<String> {
    let mut all = BTreeSet::new();
    for p in &records.definitions().portals {
        all.insert(p.id.clone());
        for m in &p.modules {
            all.insert(m.id.clone());
            for f in &m.fields {
                all.insert(f.key.clone());
                all.extend(f.options.iter().map(|o| o.value.clone()));
            }
        }
    }
    all.into_iter().filter(|w| !w.is_empty()).collect()
}

/// When the newest scheduled backup of `source` that did not fail was started, and the newest one that failed.
fn last_runs(backups: &[Value], source: &str) -> (Option<i64>, Option<(i64, String)>) {
    let (mut fine, mut failed) = (None, None);
    let ours = backups
        .iter()
        .filter(|b| b["kind"] == "scheduled" && b["source"] == source);
    for b in ours {
        let at = b["startedAt"].as_i64().unwrap_or_default();
        if b["status"] != "failed" {
            fine = fine.max(Some(at));
        } else {
            let why = b["error"].as_str().unwrap_or_default().to_owned();
            failed = failed.max(Some((at, why)));
        }
    }
    (fine, failed)
}

/// Starts the scheduled backup that is due (one at a time: the tools do one job at a time), removes the ones beyond
/// what is kept, and old installers. A backup that failed is tried again after an hour, and until one works this run
/// is a failed one, which Scheduled jobs shows.
pub async fn sweep(records: &Records, tools: &ServerTools) -> Result<(), String> {
    if tools.0.is_none() {
        return Ok(());
    }
    let said = |e: ApiError| e.message;
    let kept = store::shown(&records.db, settings::SERVER_PLACE)
        .await
        .map_err(said)?;
    if let Some(keep) = settings::installers_kept(&kept) {
        let body = json!({ "keep": keep, "reason": "Older than the versions that are kept." });
        tools
            .post("/installers/tidy", CLOCK, &body)
            .await
            .map_err(said)?;
    }
    let (sched, keep) = settings::backup_schedule(&kept);
    if !sched.enabled {
        return Ok(());
    }
    let status = tools.get("/status", CLOCK).await.map_err(said)?;
    if !status["job"].is_null() {
        return Ok(());
    }
    let list = tools.get("/backups", CLOCK).await.map_err(said)?;
    let backups = list["backups"].as_array().cloned().unwrap_or_default();
    let now = now_ms();
    let mut trouble = None;
    for source in status["databases"].as_array().into_iter().flatten() {
        let source = source.as_str().unwrap_or_default();
        let (fine, failed) = last_runs(&backups, source);
        let failed = failed.filter(|(at, _)| fine.is_none_or(|f| f < *at));
        if let Some((at, why)) = &failed {
            trouble = Some(format!("The backup of {source} failed: {why}"));
            if now - at < HOUR_MS {
                continue;
            }
        }
        if schedule::is_due(&sched, fine, now) {
            let body =
                json!({ "source": source, "kind": "scheduled", "reason": "The backup schedule." });
            tools.post("/backups", CLOCK, &body).await.map_err(said)?;
            break;
        }
    }
    let body = json!({ "keep": keep, "reason": "Older than the scheduled backups that are kept." });
    tools
        .post("/backups/prune", CLOCK, &body)
        .await
        .map_err(said)?;
    trouble.map_or(Ok(()), Err)
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// The assistant may read how backups stand; it can start none and restore none.
pub fn tool(tools: &ServerTools) -> McpTool {
    let tools = tools.clone();
    McpTool::read(
        "server_backups",
        "The backups of the databases on DashApp's server, for its platform team: each with its size, age, databases and whether it worked, the job at work now, the free disk room and the schedule",
        move |c: ToolCall, _: Nothing| {
            let tools = tools.clone();
            async move {
                if c.person.as_ref().is_some_and(|p| !p.user.admin) {
                    return Err(ApiError::forbidden("This is for dashapp's platform team."));
                }
                // The operator's key has no person behind it.
                let who = c.person.as_ref().map_or(CLOCK, |p| p.user.email.as_str());
                let mut all = summary(&c.state.records, &tools, who).await?;
                if all["reachable"] == true {
                    let list = tools.get("/backups", who).await?;
                    all["backups"] = list["backups"].clone();
                }
                Ok(all)
            }
        },
    )
}
