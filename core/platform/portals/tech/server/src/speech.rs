//! The transcription studio: recordings written down by the speech service in Integrations (`stt.transcribe`; Tech
//! holds no key), with the time of every line, edited by people and exported as text, SubRip or WebVTT.
//!
//! A job is a row of `_speech_jobs`; its file is kept with `portal_engine::blobs`. Integrations reads the file over a
//! link that works for an hour (`/api/public/speech/media/{token}`), then answers with the lines. The work runs on
//! after the upload is answered: the page follows the job (`queued`, `transcribing`, then `completed` or `failed`;
//! `cancelled` by a person). A job still transcribing after 15 minutes counts as failed and may be tried again.
//! The live recorder sends short standalone pieces of one `session` in order (`part`), each a job of its own.

use crate::clock::now_ms;
use crate::connect;
use crate::desk::Answer;
use crate::routes::{clash, field_error, member, refuse};
use crate::speech_review;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::doc;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::asks::Asked;
use portal_engine::blobs;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

pub const JOBS: &str = "_speech_jobs";
const KIND: &str = "speech";
/// Writing down a long recording takes minutes.
const WAIT: Duration = Duration::from_secs(900);
const STUCK_MS: i64 = 15 * 60_000;
/// How long Integrations may read the file.
const SHARED: Duration = Duration::from_secs(3600);
const NAME: usize = 120;
const LINE_CHARS: usize = 1000;
const PAGE: i64 = 200;

/// One line of a transcript, in milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub start: i64,
    pub end: i64,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub speaker: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    #[serde(rename = "_id")]
    id: String,
    org: String,
    name: String,
    mime: String,
    size: u64,
    blob: String,
    /// `auto` or a language code.
    language: String,
    /// What the speech service heard.
    heard: String,
    status: String,
    lines: Vec<Line>,
    duration_ms: i64,
    provider: String,
    model: String,
    error: String,
    attempts: i64,
    edited: bool,
    session: String,
    part: i64,
    by: String,
    created_at: i64,
    started_at: i64,
    finished_at: i64,
}

impl Job {
    fn status(&self, now: i64) -> (&str, &str) {
        if self.status == "transcribing" && now - self.started_at > STUCK_MS {
            return ("failed", "It took too long. Try again.");
        }
        (&self.status, &self.error)
    }

    fn row(&self, now: i64) -> Value {
        let (status, error) = self.status(now);
        json!({
            "id": self.id, "name": self.name, "mime": self.mime, "size": self.size, "language": self.language,
            "heard": self.heard, "status": status, "error": error, "durationMs": self.duration_ms,
            "provider": self.provider, "model": self.model, "attempts": self.attempts, "edited": self.edited,
            "session": self.session, "part": self.part, "by": self.by, "createdAt": self.created_at,
            "finishedAt": self.finished_at, "lines": self.lines.len(),
        })
    }

    fn full(&self, now: i64) -> Value {
        let mut v = self.row(now);
        v["lines"] = json!(self.lines);
        v["text"] = json!(text(&self.lines));
        v
    }
}

fn jobs(db: &Database) -> Collection<Job> {
    db.collection(JOBS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let by_org = IndexModel::builder()
        .keys(doc! { "org": 1, "createdAt": -1 })
        .build();
    let by_session = IndexModel::builder()
        .keys(doc! { "org": 1, "session": 1, "part": 1 })
        .build();
    jobs(db).create_indexes([by_org, by_session]).await?;
    blobs::ensure_indexes(db).await
}

fn bad(e: &mongodb::error::Error) -> ApiError {
    ApiError::internal(e)
}

/// `auto`, or a code like `en`, `hi` or `pt-br`.
fn language(code: &str) -> ApiResult<String> {
    let code = code.trim().to_lowercase();
    if code.is_empty() || code == "auto" {
        return Ok("auto".into());
    }
    let (base, region) = code.split_once('-').unwrap_or((&code, "xx"));
    let fits = (2..=3).contains(&base.len())
        && base.chars().all(|c| c.is_ascii_lowercase())
        && (2..=4).contains(&region.len())
        && region.chars().all(|c| c.is_ascii_alphanumeric());
    if fits {
        Ok(code)
    } else {
        Err(field_error(
            "language",
            "Choose a language, or let it be found",
        ))
    }
}

// ---- Exports ----

fn clock(ms: i64, comma: bool) -> String {
    let ms = ms.max(0);
    let sep = if comma { ',' } else { '.' };
    format!(
        "{:02}:{:02}:{:02}{sep}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn said(l: &Line) -> String {
    let words = l.text.replace("-->", "->");
    if l.speaker.is_empty() {
        words
    } else {
        format!("{}: {words}", l.speaker)
    }
}

/// The words alone, a line each.
pub fn text(lines: &[Line]) -> String {
    lines.iter().map(said).collect::<Vec<_>>().join("\n")
}

/// SubRip: numbered lines with times like `00:00:01,500`.
pub fn srt(lines: &[Line]) -> String {
    let blocks = lines.iter().enumerate().map(|(i, l)| {
        let (a, b) = (clock(l.start, true), clock(l.end, true));
        format!("{}\n{a} --> {b}\n{}\n", i + 1, said(l))
    });
    blocks.collect::<Vec<_>>().join("\n")
}

/// WebVTT, with the speaker as a voice.
pub fn vtt(lines: &[Line]) -> String {
    let mut out = String::from("WEBVTT\n");
    for (i, l) in lines.iter().enumerate() {
        let words = l.text.replace("-->", "->");
        let words = if l.speaker.is_empty() {
            words
        } else {
            format!("<v {}>{words}", l.speaker.replace(['<', '>'], ""))
        };
        let (a, b) = (clock(l.start, false), clock(l.end, false));
        out.push_str(&format!("\n{}\n{a} --> {b}\n{words}\n", i + 1));
    }
    out
}

/// The lines as a person reads them: `[00:00:01.500] Speaker 1: words`.
pub fn timed(lines: &[Line]) -> String {
    let all = lines
        .iter()
        .map(|l| format!("[{}] {}", clock(l.start, false), said(l)));
    all.collect::<Vec<_>>().join("\n")
}

// ---- Jobs ----

async fn get_job(records: &Records, org: &str, id: &str) -> ApiResult<Job> {
    let found = jobs(&records.db)
        .find_one(doc! { "_id": id, "org": org })
        .await
        .map_err(|e| bad(&e))?;
    found.ok_or_else(|| ApiError::not_found("This transcription does not exist."))
}

async fn keep(records: &Records, j: &Job) -> ApiResult<()> {
    let rows = jobs(&records.db);
    let done = rows.replace_one(doc! { "_id": &j.id }, j).await;
    done.map_err(|e| bad(&e))?;
    Ok(())
}

/// Where Integrations reads the file of a job.
fn link(token: &str) -> String {
    format!(
        "{}/api/public/speech/media/{token}",
        portal_engine::config::portal_url("tech")
    )
}

/// Asks Integrations to write the job's file down, and keeps what it says. A job cancelled meanwhile stays cancelled.
async fn transcribe(records: Records, org: String, id: String) -> ApiResult<Value> {
    let mut j = get_job(&records, &org, &id).await?;
    let token = blobs::share(&records.db, &org, &j.blob, SHARED)
        .await
        .map_err(|e| bad(&e))?
        .ok_or_else(|| refuse("The file of this transcription is gone."))?;
    let mut args = json!({ "url": link(&token) });
    if j.language != "auto" {
        args["language"] = json!(j.language.split('-').next());
    }
    let asked = Asked {
        kind: "stt.transcribe",
        connection: "",
        args,
        by: &j.by,
    };
    let answer = connect::LINE.ask_within(&records, &org, asked, WAIT).await;
    let now_job = get_job(&records, &org, &id).await?;
    if now_job.status == "cancelled" {
        return Ok(now_job.full(now_ms()));
    }
    match answer {
        Ok(heard) => {
            j.lines = lines_of(&heard);
            j.heard = heard["language"].as_str().unwrap_or_default().to_owned();
            j.duration_ms = heard["seconds"]
                .as_f64()
                .map_or(0, |s| (s * 1000.0).round() as i64);
            j.provider = heard["provider"].as_str().unwrap_or_default().to_owned();
            j.model = heard["model"].as_str().unwrap_or_default().to_owned();
            j.status = "completed".into();
            j.error = String::new();
        }
        Err(why) => {
            j.status = "failed".into();
            j.error = why.0;
        }
    }
    j.finished_at = now_ms();
    keep(&records, &j).await?;
    Ok(j.full(j.finished_at))
}

fn lines_of(heard: &Value) -> Vec<Line> {
    let segments = heard["segments"].as_array().cloned().unwrap_or_default();
    segments
        .iter()
        .filter_map(|s| {
            let text = s["text"].as_str()?.trim().to_owned();
            (!text.is_empty()).then(|| Line {
                start: s["start"].as_i64().unwrap_or(0),
                end: s["end"].as_i64().unwrap_or(0),
                text,
                speaker: s["speaker"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

/// Starts the work and answers at once; the work goes on by itself. With `wait`, answers when it is done.
async fn start(records: &Records, org: &str, j: &mut Job, wait: bool) -> ApiResult<Value> {
    let now = now_ms();
    j.status = "transcribing".into();
    j.attempts += 1;
    j.started_at = now;
    j.error = String::new();
    keep(records, j).await?;
    let work = transcribe(records.clone(), org.to_owned(), j.id.clone());
    if wait {
        return work.await;
    }
    tokio::spawn(async move {
        if let Err(e) = work.await {
            tracing::warn!(error = %e.message, "a transcription could not be kept");
        }
    });
    Ok(j.full(now))
}

/// What a recording is sent with.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Upload {
    /// The file's name.
    pub name: String,
    /// `auto`, or the language spoken, like en or hi.
    pub language: String,
    /// The live recorder's session, and the piece's place in it.
    pub session: String,
    pub part: i64,
}

/// Keeps a recording and starts writing it down.
pub async fn add(
    records: &Records,
    org: &str,
    up: &Upload,
    mime: &str,
    bytes: &[u8],
    by: &str,
    wait: bool,
) -> ApiResult<Value> {
    let language = language(&up.language)?;
    let mime = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !(mime.starts_with("audio/") || mime.starts_with("video/")) {
        return Err(refuse("Send a sound or video file."));
    }
    if bytes.is_empty() {
        return Err(refuse("The file is empty."));
    }
    if bytes.len() > blobs::MAX_BYTES {
        return Err(refuse("A recording can be at most 25 MB."));
    }
    let session = up.session.trim();
    if session.len() > 64
        || !session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(field_error("session", "The recording session is not one."));
    }
    let name: String = up.name.trim().chars().take(NAME).collect();
    let name = if name.is_empty() {
        "Recording".to_owned()
    } else {
        name
    };
    let kept = blobs::put(&records.db, org, KIND, &name, &mime, bytes, by)
        .await
        .map_err(|e| bad(&e))?;
    let now = now_ms();
    let mut j = Job {
        id: portal_engine::seal::token(12),
        org: org.to_owned(),
        name: kept.name,
        mime,
        size: kept.size,
        blob: kept.id,
        language,
        heard: String::new(),
        status: "queued".into(),
        lines: Vec::new(),
        duration_ms: 0,
        provider: String::new(),
        model: String::new(),
        error: String::new(),
        attempts: 0,
        edited: false,
        session: session.to_owned(),
        part: up.part.max(0),
        by: by.to_owned(),
        created_at: now,
        started_at: 0,
        finished_at: 0,
    };
    jobs(&records.db)
        .insert_one(&j)
        .await
        .map_err(|e| bad(&e))?;
    start(records, org, &mut j, wait).await
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// queued, transcribing, completed, failed or cancelled.
    pub status: String,
    /// Only the pieces of one live recording.
    pub session: String,
}

/// The jobs, newest first (a live session's pieces in order), with how many there are of each status.
pub async fn list(records: &Records, org: &str, f: &Filter) -> ApiResult<Value> {
    let mut find = doc! { "org": org };
    if !f.session.is_empty() {
        find.insert("session", &f.session);
    }
    let sort = if f.session.is_empty() {
        doc! { "createdAt": -1 }
    } else {
        doc! { "part": 1 }
    };
    let all: Vec<Job> = jobs(&records.db)
        .find(find)
        .sort(sort)
        .limit(PAGE)
        .await
        .map_err(|e| bad(&e))?
        .try_collect()
        .await
        .map_err(|e| bad(&e))?;
    let now = now_ms();
    let mut counts = serde_json::Map::new();
    for j in &all {
        let s = j.status(now).0.to_owned();
        let n = counts.get(&s).and_then(Value::as_i64).unwrap_or(0);
        counts.insert(s, json!(n + 1));
    }
    let shown = all
        .iter()
        .filter(|j| f.status.is_empty() || j.status(now).0 == f.status);
    let rows: Vec<Value> = shown
        .map(|j| {
            let mut row = j.row(now);
            // The live view reads the words as they come.
            if !f.session.is_empty() {
                row["text"] = json!(text(&j.lines));
            }
            row
        })
        .collect();
    Ok(json!({ "jobs": rows, "counts": counts }))
}

pub async fn one(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    Ok(get_job(records, org, id).await?.full(now_ms()))
}

/// Tries a failed or cancelled job again.
pub async fn retry(records: &Records, org: &str, id: &str, wait: bool) -> ApiResult<Value> {
    let mut j = get_job(records, org, id).await?;
    if matches!(
        j.status(now_ms()).0,
        "queued" | "transcribing" | "completed"
    ) {
        return Err(clash(
            "Only a failed or cancelled transcription is tried again.",
        ));
    }
    start(records, org, &mut j, wait).await
}

pub async fn cancel(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let mut j = get_job(records, org, id).await?;
    if !matches!(j.status(now_ms()).0, "queued" | "transcribing") {
        return Err(clash(
            "Only a transcription that is still running can be stopped.",
        ));
    }
    j.status = "cancelled".into();
    j.finished_at = now_ms();
    keep(records, &j).await?;
    Ok(j.full(j.finished_at))
}

/// The lines of a finished transcription.
pub async fn finished(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Line>> {
    let j = get_job(records, org, id).await?;
    if j.status != "completed" {
        return Err(clash("This recording is not written down yet."));
    }
    Ok(j.lines)
}

/// Keeps the lines as a person changed them: in order, each with words, ending after it starts.
pub async fn edit(records: &Records, org: &str, id: &str, lines: Vec<Line>) -> ApiResult<Value> {
    let mut j = get_job(records, org, id).await?;
    if j.status != "completed" {
        return Err(clash("Only a finished transcription can be changed."));
    }
    let mut wrong = portal_engine::values::FieldErrors::new();
    let mut last = 0;
    let lines: Vec<Line> = lines
        .into_iter()
        .map(|l| Line {
            text: l.text.trim().to_owned(),
            speaker: l.speaker.trim().chars().take(60).collect(),
            ..l
        })
        .collect();
    for (i, l) in lines.iter().enumerate() {
        let at = |f: &str| format!("lines.{i}.{f}");
        let n = l.text.chars().count();
        if n == 0 {
            wrong.insert(at("text"), "Write what is said".into());
        } else if n > LINE_CHARS {
            wrong.insert(at("text"), format!("At most {LINE_CHARS} characters"));
        }
        if l.start < last {
            wrong.insert(at("start"), "Start after the line before starts".into());
        }
        if l.end < l.start {
            wrong.insert(at("end"), "End after the start".into());
        }
        last = l.start.max(0);
    }
    if !wrong.is_empty() {
        return Err(ApiError::invalid(wrong));
    }
    j.lines = lines;
    j.edited = true;
    keep(records, &j).await?;
    Ok(j.full(now_ms()))
}

pub async fn remove(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let j = get_job(records, org, id).await?;
    blobs::remove(&records.db, org, &j.blob)
        .await
        .map_err(|e| bad(&e))?;
    speech_review::remove(records, org, id).await?;
    jobs(&records.db)
        .delete_one(doc! { "_id": id, "org": org })
        .await
        .map_err(|e| bad(&e))?;
    Ok(json!({ "removed": id }))
}

/// The transcript as a file: `txt`, `timestamped` (txt with times), `srt`, `vtt` or `json`.
pub async fn export(
    records: &Records,
    org: &str,
    id: &str,
    format: &str,
) -> ApiResult<(String, &'static str, String)> {
    let j = get_job(records, org, id).await?;
    let stem: String = j
        .name
        .rsplit_once('.')
        .map_or(j.name.as_str(), |(a, _)| a)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' '))
        .collect();
    let stem = if stem.trim().is_empty() {
        "transcript".into()
    } else {
        stem.trim().replace(' ', "-")
    };
    let (body, mime, ending) = match format {
        "txt" => (text(&j.lines), "text/plain; charset=utf-8", "txt"),
        "timestamped" => (timed(&j.lines), "text/plain; charset=utf-8", "txt"),
        "srt" => (srt(&j.lines), "application/x-subrip; charset=utf-8", "srt"),
        "vtt" => (vtt(&j.lines), "text/vtt; charset=utf-8", "vtt"),
        "json" => (j.full(now_ms()).to_string(), "application/json", "json"),
        _ => {
            return Err(ApiError::not_found(
                "Choose txt, timestamped, srt, vtt or json.",
            ));
        }
    };
    Ok((body, mime, format!("{stem}.{ending}")))
}

// ---- Routes ----

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/speech/jobs";
    Router::new()
        .route(t, get(list_route).post(add_route))
        .route(&format!("{t}/{{id}}"), get(one_route).delete(remove_route))
        .route(&format!("{t}/{{id}}/retry"), post(retry_route))
        .route(&format!("{t}/{{id}}/cancel"), post(cancel_route))
        .route(&format!("{t}/{{id}}/lines"), put(edit_route))
        .route(&format!("{t}/{{id}}/media"), get(media_route))
        .route(&format!("{t}/{{id}}/export/{{format}}"), get(export_route))
        .layer(DefaultBodyLimit::max(blobs::MAX_BYTES + 1024))
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/public/speech/media/{token}", get(shared_route))
}

type One = Path<(String, String)>;

async fn list_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Filter>,
) -> Answer {
    member(&s, &h, &org).await?;
    list(&s.records, &org, &f).await.map(Json)
}

async fn add_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(up): Query<Upload>,
    body: Bytes,
) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    let mime = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    add(&s.records, &org, &up, mime, &body, &user.email, false)
        .await
        .map(Json)
}

async fn one_route(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    member(&s, &h, &org).await?;
    one(&s.records, &org, &id).await.map(Json)
}

async fn retry_route(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    member(&s, &h, &org).await?;
    retry(&s.records, &org, &id, false).await.map(Json)
}

async fn cancel_route(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    member(&s, &h, &org).await?;
    cancel(&s.records, &org, &id).await.map(Json)
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Lines {
    /// Every line, in order: start and end in milliseconds, the words, and who speaks (may be empty).
    pub lines: Vec<Line>,
}

async fn edit_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(b): Json<Lines>,
) -> Answer {
    member(&s, &h, &org).await?;
    edit(&s.records, &org, &id, b.lines).await.map(Json)
}

async fn remove_route(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    member(&s, &h, &org).await?;
    remove(&s.records, &org, &id).await.map(Json)
}

async fn media_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
) -> ApiResult<Response> {
    member(&s, &h, &org).await?;
    let j = get_job(&s.records, &org, &id).await?;
    let (b, bytes) = blobs::read(&s.records.db, &org, &j.blob)
        .await
        .map_err(|e| bad(&e))?
        .ok_or_else(|| ApiError::not_found("The file of this transcription is gone."))?;
    Ok(blobs::respond(&b, bytes, &h))
}

async fn export_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, format)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    member(&s, &h, &org).await?;
    let (body, mime, file) = export(&s.records, &org, &id, &format).await?;
    let mut res = body.into_response();
    let hs = res.headers_mut();
    hs.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    let attach = format!("attachment; filename=\"{file}\"");
    if let Ok(v) = HeaderValue::from_str(&attach) {
        hs.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

async fn shared_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let (b, bytes) = blobs::shared(&s.records.db, &token)
        .await
        .map_err(|e| bad(&e))?
        .ok_or_else(|| ApiError::not_found("This link does not work any more."))?;
    Ok(blobs::respond(&b, bytes, &h))
}

// ---- Tools ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ById {
    /// The transcription's id.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct EditArgs {
    id: String,
    /// Every line, in order: start and end in milliseconds, the words, and who speaks (may be empty).
    lines: Vec<Line>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ExportArgs {
    id: String,
    /// txt, timestamped, srt, vtt or json.
    format: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_transcriptions",
            "The recordings of the transcription studio, newest first, with their status and how many of each status there are",
            |c: ToolCall, f: Filter| async move { list(&c.state.records, &c.org, &f).await },
        )
        .for_members(),
        McpTool::read(
            "get_transcription",
            "One transcription with every line, its times and speakers, and the whole text",
            |c: ToolCall, a: ById| async move { one(&c.state.records, &c.org, &a.id).await },
        )
        .for_members(),
        McpTool::read(
            "export_transcription",
            "A transcription as text, text with times, SubRip (srt), WebVTT (vtt) or JSON",
            |c: ToolCall, a: ExportArgs| async move {
                let (body, mime, file) = export(&c.state.records, &c.org, &a.id, &a.format).await?;
                Ok(json!({ "file": file, "mime": mime, "content": body }))
            },
        )
        .for_members(),
        McpTool::write(
            "retry_transcription",
            "Writes down a failed or cancelled recording again through the speech service in Integrations (it can cost money) and answers when it is done",
            |c: ToolCall, a: ById| async move { retry(&c.state.records, &c.org, &a.id, true).await },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "cancel_transcription",
            "Stops a transcription that is still running; what the speech service says afterwards is left out",
            |c: ToolCall, a: ById| async move { cancel(&c.state.records, &c.org, &a.id).await },
        )
        .for_members(),
        McpTool::write(
            "edit_transcription",
            "Keeps the lines of a finished transcription as given, in place of the ones before",
            |c: ToolCall, a: EditArgs| async move { edit(&c.state.records, &c.org, &a.id, a.lines).await },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "delete_transcription",
            "Deletes a transcription and its recording",
            |c: ToolCall, a: ById| async move { remove(&c.state.records, &c.org, &a.id).await },
        )
        .confirmed()
        .for_members(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: i64, end: i64, text: &str, speaker: &str) -> Line {
        Line {
            start,
            end,
            text: text.into(),
            speaker: speaker.into(),
        }
    }

    #[test]
    fn transcripts_are_written_as_files() {
        let lines = [
            line(0, 1500, "Hello --> all", "Speaker 1"),
            line(3_723_004, 3_725_000, "Bye", ""),
        ];
        assert_eq!(text(&lines), "Speaker 1: Hello -> all\nBye");
        assert_eq!(
            timed(&lines),
            "[00:00:00.000] Speaker 1: Hello -> all\n[01:02:03.004] Bye"
        );
        assert_eq!(
            srt(&lines),
            "1\n00:00:00,000 --> 00:00:01,500\nSpeaker 1: Hello -> all\n\n2\n01:02:03,004 --> 01:02:05,000\nBye\n"
        );
        assert_eq!(
            vtt(&[line(0, 1500, "Hi", "Asha <1>"), line(1500, 2000, "Yes", "")]),
            "WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.500\n<v Asha 1>Hi\n\n2\n00:00:01.500 --> 00:00:02.000\nYes\n"
        );
        assert_eq!(clock(-4, true), "00:00:00,000");
    }

    #[test]
    fn languages_are_codes_or_found() {
        assert_eq!(language("").unwrap(), "auto");
        assert_eq!(language(" AUTO ").unwrap(), "auto");
        assert_eq!(language("pt-BR").unwrap(), "pt-br");
        assert_eq!(language("hi").unwrap(), "hi");
        for wrong in ["english", "e", "en_us", "en-x", "1n"] {
            assert!(language(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn heard_lines_keep_their_speakers() {
        let heard = json!({ "segments": [
            { "start": 0, "end": 900, "text": " Hi ", "speaker": "Speaker 1" },
            { "start": 900, "end": 1000, "text": "  " },
            { "start": 1000, "end": 2000, "text": "Yes" },
            { "start": 2000 }
        ] });
        assert_eq!(
            lines_of(&heard),
            [line(0, 900, "Hi", "Speaker 1"), line(1000, 2000, "Yes", "")]
        );
        assert!(lines_of(&json!({})).is_empty());
    }
}
