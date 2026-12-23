//! Captions of the website's videos: written from what is said in a video file (`stt.transcribe`, asked of
//! Integrations: this portal holds no key), changed line by line by a person, and shown in the site's players.
//!
//! One set of captions per video and language is kept in `_video_captions`: `pending` while Integrations writes them,
//! then `ready` (made by the speech service: `auto`; changed by a person: `edited`) or `failed` with the reason. A
//! visitor's browser reads the ready ones of a published video at
//! `/api/public/o/{org}/videos/{id}/captions/{language}.vtt` (or `.json`), and the site's video lists put them on
//! their players. YouTube and Vimeo make captions of their own, so only video files get them here.

use crate::live::{self, Player};
use crate::public::open_org;
use crate::routes::{internal, live as live_record, member};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::doc;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::asks::{Asked, Line};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub const CAPTIONS: &str = "_video_captions";
/// How Website asks Integrations.
pub const LINE: Line = Line {
    portal: "website",
    table: "website_connection_requests",
    fallback: "Integrations could not write the captions.",
};
/// Writing down a long video takes minutes.
const WAIT: Duration = Duration::from_secs(600);
/// Captions still being made after this long are taken as failed: the server stopped meanwhile.
const STUCK_MS: i64 = 15 * 60_000;
pub const MAX_CUES: usize = 2000;
pub const CUE_CHARS: usize = 200;
/// The languages captions are asked in, by name; any other code shows as itself.
const LANGUAGES: [(&str, &str); 24] = [
    ("en", "English"),
    ("hi", "Hindi"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("pt", "Portuguese"),
    ("it", "Italian"),
    ("nl", "Dutch"),
    ("ar", "Arabic"),
    ("bn", "Bengali"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("mr", "Marathi"),
    ("gu", "Gujarati"),
    ("kn", "Kannada"),
    ("ml", "Malayalam"),
    ("pa", "Punjabi"),
    ("ur", "Urdu"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("zh", "Chinese"),
    ("ru", "Russian"),
    ("tr", "Turkish"),
    ("id", "Indonesian"),
];

/// One line of captions: shown from `start` to `end`, in milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Caption {
    #[serde(rename = "_id")]
    id: String,
    org: String,
    video: String,
    language: String,
    /// `pending`, `ready` or `failed`.
    status: String,
    /// `auto` (the speech service) or `edited` (a person).
    source: String,
    cues: Vec<Cue>,
    error: String,
    provider: String,
    by: String,
    at: i64,
}

impl Caption {
    fn json(&self, now: i64) -> Value {
        let stuck = self.status == "pending" && now - self.at > STUCK_MS;
        let (status, error) = if stuck {
            ("failed", "It took too long. Make the captions again.")
        } else {
            (self.status.as_str(), self.error.as_str())
        };
        json!({
            "language": self.language, "label": label(&self.language), "status": status, "source": self.source,
            "cues": self.cues, "error": error, "provider": self.provider, "by": self.by, "at": self.at,
        })
    }
}

fn rows(db: &Database) -> Collection<Caption> {
    db.collection(CAPTIONS)
}

fn key(org: &str, video: &str, language: &str) -> String {
    format!("{org}|{video}|{language}")
}

fn now_ms() -> i64 {
    mongodb::bson::DateTime::now().timestamp_millis()
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let by_video = IndexModel::builder()
        .keys(doc! { "org": 1, "video": 1 })
        .build();
    rows(db).create_index(by_video).await?;
    LINE.ensure_indexes(db).await
}

/// A language's name, or its code.
pub fn label(code: &str) -> String {
    let base = code.split('-').next().unwrap_or(code);
    LANGUAGES
        .iter()
        .find(|(c, _)| *c == base)
        .map_or_else(|| code.to_uppercase(), |(_, name)| (*name).to_owned())
}

/// A language code like `en`, `hi` or `pt-br`, in small letters.
fn language(code: &str) -> ApiResult<String> {
    let code = code.trim().to_lowercase();
    let (base, region) = code.split_once('-').unwrap_or((&code, "x"));
    let fits = (2..=3).contains(&base.len())
        && base.chars().all(|c| c.is_ascii_lowercase())
        && (region == "x"
            || ((2..=4).contains(&region.len())
                && region.chars().all(|c| c.is_ascii_alphanumeric())));
    if fits {
        Ok(code)
    } else {
        Err(invalid("language", "Choose a language"))
    }
}

fn invalid(field: &str, why: &str) -> ApiError {
    ApiError::invalid(FieldErrors::from([(field.to_owned(), why.to_owned())]))
}

fn refuse(why: &str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, why)
}

/// Lines that follow each other without overlapping, each with words: every mistake by its line.
pub fn check(cues: &[Cue]) -> ApiResult<()> {
    if cues.len() > MAX_CUES {
        return Err(invalid(
            "cues",
            &format!("Captions have at most {MAX_CUES} lines"),
        ));
    }
    let mut wrong = FieldErrors::new();
    let mut last_end = 0;
    for (i, c) in cues.iter().enumerate() {
        let at = |f: &str| format!("cues.{i}.{f}");
        let words = c.text.trim().chars().count();
        if words == 0 {
            wrong.insert(at("text"), "Write what is said".into());
        } else if words > CUE_CHARS {
            wrong.insert(at("text"), format!("At most {CUE_CHARS} characters"));
        }
        if c.start < 0 {
            wrong.insert(at("start"), "Start at 0 or later".into());
        } else if c.start < last_end {
            wrong.insert(at("start"), "Start after the line before ends".into());
        }
        if c.end <= c.start {
            wrong.insert(at("end"), "End after the start".into());
        }
        last_end = last_end.max(c.end);
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(wrong))
    }
}

fn stamp(ms: i64) -> String {
    let ms = ms.max(0);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// The captions as WebVTT.
pub fn vtt(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n");
    for (i, c) in cues.iter().enumerate() {
        // A line holds no arrow and no empty line, which would end it.
        let text = c.text.replace("-->", "->");
        let text = text.lines().filter(|l| !l.trim().is_empty());
        let text = text.collect::<Vec<_>>().join("\n");
        out.push_str(&format!(
            "\n{}\n{} --> {}\n{text}\n",
            i + 1,
            stamp(c.start),
            stamp(c.end)
        ));
    }
    out
}

/// What the speech service heard, as lines short enough to read: a long stretch is cut between words, its time
/// shared by the words.
fn lines(segments: &[Value]) -> Vec<Cue> {
    let mut out: Vec<Cue> = Vec::new();
    for s in segments {
        let (start, end) = (
            s["start"].as_i64().unwrap_or(0),
            s["end"].as_i64().unwrap_or(0),
        );
        let words: Vec<&str> = s["text"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        if words.is_empty() || end <= start {
            continue;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut line = String::new();
        for w in &words {
            let w: String = w.chars().take(CUE_CHARS).collect();
            if !line.is_empty() && line.chars().count() + 1 + w.chars().count() > 84 {
                parts.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&w);
        }
        parts.push(line);
        let total: usize = parts.iter().map(|p| p.split_whitespace().count()).sum();
        let mut from = start.max(out.last().map_or(0, |c| c.end));
        let mut said = 0;
        for p in parts {
            said += p.split_whitespace().count();
            let to = start + (end - start) * said as i64 / total as i64;
            if to > from {
                out.push(Cue {
                    start: from,
                    end: to,
                    text: p,
                });
                from = to;
            }
        }
    }
    out.truncate(MAX_CUES);
    out
}

/// The video, and its file when it is one (not YouTube or Vimeo).
async fn video(records: &Records, org: &str, id: &str) -> ApiResult<(RecordView, Option<String>)> {
    let r = live_record(records, org, "videos", id, "This video does not exist.").await?;
    let url = r
        .values
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let file = match live::player(url) {
        Some(Player::File(f)) => Some(f),
        _ => None,
    };
    Ok((r, file))
}

async fn all_of(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Caption>> {
    let found = rows(&records.db)
        .find(doc! { "org": org, "video": id })
        .sort(doc! { "language": 1 })
        .await
        .map_err(|e| internal(&e))?;
    found.try_collect().await.map_err(|e| internal(&e))
}

async fn one(records: &Records, org: &str, id: &str, lang: &str) -> ApiResult<Option<Caption>> {
    let rows = rows(&records.db);
    let found = rows.find_one(doc! { "_id": key(org, id, lang) }).await;
    found.map_err(|e| internal(&e))
}

async fn put(records: &Records, c: &Caption) -> ApiResult<()> {
    let rows = rows(&records.db);
    let put = rows
        .replace_one(doc! { "_id": &c.id }, c)
        .upsert(true)
        .await;
    put.map_err(|e| internal(&e))?;
    Ok(())
}

/// The captions of a video in every language, and the languages to ask for.
pub async fn list(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let (r, file) = video(records, org, id).await?;
    let now = now_ms();
    let captions: Vec<Value> = all_of(records, org, id)
        .await?
        .iter()
        .map(|c| c.json(now))
        .collect();
    let languages: Vec<Value> = LANGUAGES
        .iter()
        .map(|(value, label)| json!({ "value": value, "label": label }))
        .collect();
    Ok(json!({
        "video": { "id": r.id, "title": crate::rules::text(&r.values, "title").unwrap_or_default(), "url": crate::rules::text(&r.values, "url").unwrap_or_default(), "file": file.is_some() },
        "captions": captions, "languages": languages,
    }))
}

/// Asks Integrations to write the captions of a video file in `language` and keeps them, in place of the ones before.
/// Captions whose writer stopped waiting stay `pending` until they count as failed.
pub async fn make(
    records: &Records,
    org: &str,
    id: &str,
    lang: &str,
    by: &str,
) -> ApiResult<Value> {
    let lang = language(lang)?;
    let (_, file) = video(records, org, id).await?;
    let Some(url) = file else {
        return Err(refuse(
            "Captions are made for video files. YouTube and Vimeo make their own: turn them on there.",
        ));
    };
    let now = now_ms();
    let before = one(records, org, id, &lang).await?;
    if before
        .as_ref()
        .is_some_and(|c| c.status == "pending" && now - c.at <= STUCK_MS)
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "These captions are being made. Wait for them.",
        ));
    }
    let mut c = Caption {
        id: key(org, id, &lang),
        org: org.to_owned(),
        video: id.to_owned(),
        language: lang.clone(),
        status: "pending".into(),
        source: "auto".into(),
        cues: before.map(|b| b.cues).unwrap_or_default(),
        error: String::new(),
        provider: String::new(),
        by: by.to_owned(),
        at: now,
    };
    put(records, &c).await?;
    let asked = Asked {
        kind: "stt.transcribe",
        connection: "",
        args: json!({ "url": url, "language": lang.split('-').next() }),
        by,
    };
    match LINE.ask_within(records, org, asked, WAIT).await {
        Ok(heard) => {
            let segments = heard["segments"].as_array().cloned().unwrap_or_default();
            c.cues = lines(&segments);
            c.status = "ready".into();
            c.provider = heard["provider"].as_str().unwrap_or_default().to_owned();
            if c.cues.is_empty() {
                c.status = "failed".into();
                c.error = "Nobody speaks in this video, or it could not be heard.".into();
            }
        }
        Err(why) => {
            c.status = "failed".into();
            c.error = why.0;
        }
    }
    c.at = now_ms();
    put(records, &c).await?;
    Ok(c.json(c.at))
}

/// Keeps the lines a person wrote or changed.
pub async fn save(
    records: &Records,
    org: &str,
    id: &str,
    lang: &str,
    cues: Vec<Cue>,
    by: &str,
) -> ApiResult<Value> {
    let lang = language(lang)?;
    let (_, file) = video(records, org, id).await?;
    if file.is_none() {
        return Err(refuse(
            "Captions are made for video files. YouTube and Vimeo make their own: turn them on there.",
        ));
    }
    let cues: Vec<Cue> = cues
        .into_iter()
        .map(|c| Cue {
            text: c.text.trim().to_owned(),
            ..c
        })
        .collect();
    check(&cues)?;
    let now = now_ms();
    if one(records, org, id, &lang)
        .await?
        .is_some_and(|c| c.status == "pending" && now - c.at <= STUCK_MS)
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "These captions are being made. Wait for them.",
        ));
    }
    let c = Caption {
        id: key(org, id, &lang),
        org: org.to_owned(),
        video: id.to_owned(),
        language: lang,
        status: "ready".into(),
        source: "edited".into(),
        cues,
        error: String::new(),
        provider: String::new(),
        by: by.to_owned(),
        at: now,
    };
    put(records, &c).await?;
    Ok(c.json(now))
}

pub async fn remove(records: &Records, org: &str, id: &str, lang: &str) -> ApiResult<Value> {
    let lang = language(lang)?;
    video(records, org, id).await?;
    let gone = rows(&records.db)
        .delete_one(doc! { "_id": key(org, id, &lang) })
        .await
        .map_err(|e| internal(&e))?;
    if gone.deleted_count == 0 {
        return Err(ApiError::not_found(
            "There are no captions in this language.",
        ));
    }
    Ok(json!({ "ok": true }))
}

/// The languages each of `videos` has ready captions in.
pub async fn ready(
    records: &Records,
    org: &str,
    videos: &[String],
) -> ApiResult<HashMap<String, Vec<String>>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    if videos.is_empty() {
        return Ok(out);
    }
    let found = rows(&records.db)
        .find(doc! { "org": org, "video": { "$in": videos }, "status": "ready" })
        .sort(doc! { "language": 1 })
        .await
        .map_err(|e| internal(&e))?;
    let found: Vec<Caption> = found.try_collect().await.map_err(|e| internal(&e))?;
    for c in found {
        out.entry(c.video).or_default().push(c.language);
    }
    Ok(out)
}

/// Where a visitor's browser reads a video's captions.
pub fn address(org: &str, video: &str, lang: &str, ending: &str) -> String {
    format!(
        "{}/api/public/o/{org}/videos/{video}/captions/{lang}.{ending}",
        portal_engine::config::portal_url("website")
    )
}

/// The captions of a video for the page's script (` data-cms-captions="…"` on its player).
pub fn attribute(org: &str, video: &str, langs: &[String]) -> String {
    if langs.is_empty() {
        return String::new();
    }
    let list: Vec<Value> = langs
        .iter()
        .map(|l| json!({ "lang": l, "label": label(l), "src": address(org, video, l, "json") }))
        .collect();
    format!(
        " data-cms-captions=\"{}\"",
        escape(&Value::from(list).to_string())
    )
}

/// The captions as the site's script draws them on its player.
pub const SCRIPT: &str = include_str!("captions.js");

// ---- Routes ----

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/videos/{id}/captions",
            get(list_route).post(make_route),
        )
        .route(
            "/o/{org}/videos/{id}/captions/{language}",
            axum::routing::put(save_route).delete(remove_route),
        )
}

pub fn public_routes() -> Router<AppState> {
    Router::new().route(
        "/public/o/{org}/videos/{id}/captions/{file}",
        get(public_file),
    )
}

async fn list_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(list(&state.records, &org, &id).await?))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct MakeBody {
    /// The language spoken in the video, like en or hi.
    pub language: String,
}

async fn make_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<MakeBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let made = make(&state.records, &org, &id, &body.language, &user.email).await?;
    Ok(Json(made))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct SaveBody {
    /// Every line, in order: `start` and `end` in milliseconds, and the words.
    pub cues: Vec<Cue>,
}

async fn save_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, lang)): Path<(String, String, String)>,
    Json(body): Json<SaveBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let saved = save(&state.records, &org, &id, &lang, body.cues, &user.email).await?;
    Ok(Json(saved))
}

async fn remove_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, lang)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(remove(&state.records, &org, &id, &lang).await?))
}

/// `GET …/videos/{id}/captions/{language}.vtt` or `.json`: the ready captions of a published video.
async fn public_file(
    State(state): State<AppState>,
    Path((org, id, file)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let records = &state.records;
    let missing = || ApiError::not_found("These captions do not exist.");
    open_org(records, &org).await.map_err(|_| missing())?;
    let (lang, ending) = file.rsplit_once('.').ok_or_else(missing)?;
    let lang = language(lang).map_err(|_| missing())?;
    let shown = records
        .get(&org, "videos", &id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .filter(|r| r.values.get("status").and_then(Value::as_str) == Some("published"));
    shown.ok_or_else(missing)?;
    let c = one(records, &org, &id, &lang)
        .await?
        .filter(|c| c.status == "ready")
        .ok_or_else(missing)?;
    let (body, kind) = match ending {
        "vtt" => (vtt(&c.cues), "text/vtt; charset=utf-8"),
        "json" => (
            json!({ "language": c.language, "label": label(&c.language), "cues": c.cues })
                .to_string(),
            "application/json",
        ),
        _ => return Err(missing()),
    };
    let mut res = body.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    Ok(res)
}

// ---- Tools ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct VideoArgs {
    /// The video's record id.
    video: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct LanguageArgs {
    video: String,
    /// The language of the captions, like en or hi.
    language: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    video: String,
    language: String,
    /// Every line, in order: `start` and `end` in milliseconds, and the words (at most 200 characters).
    cues: Vec<Cue>,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_video_captions",
            "The captions of a video in every language: their lines, whether they are ready, made by the speech service or changed by a person.",
            |call: ToolCall, a: VideoArgs| async move { list(&call.state.records, &call.org, &a.video).await },
        )
        .for_members(),
        McpTool::write(
            "make_video_captions",
            "Writes the captions of a video file from what is said in it, through the speech service in Integrations (it can cost money). Replaces the captions in that language; may take minutes.",
            |call: ToolCall, a: LanguageArgs| async move {
                let by = &call.actor.email;
                make(&call.state.records, &call.org, &a.video, &a.language, by).await
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "save_video_captions",
            "Keeps the lines of a video's captions in one language as given, in place of the ones before. Visitors see them at once.",
            |call: ToolCall, a: SaveArgs| async move {
                let by = &call.actor.email;
                save(&call.state.records, &call.org, &a.video, &a.language, a.cues, by).await
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "delete_video_captions",
            "Takes a video's captions in one language away.",
            |call: ToolCall, a: LanguageArgs| async move {
                remove(&call.state.records, &call.org, &a.video, &a.language).await
            },
        )
        .confirmed()
        .for_members(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: i64, end: i64, text: &str) -> Cue {
        Cue {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn languages_are_codes_and_have_names() {
        assert_eq!(language(" EN ").unwrap(), "en");
        assert_eq!(language("pt-BR").unwrap(), "pt-br");
        for wrong in ["", "e", "english", "en_us", "en-", "e1", "en-toolong"] {
            assert!(language(wrong).is_err(), "{wrong}");
        }
        assert_eq!(label("hi"), "Hindi");
        assert_eq!(label("pt-br"), "Portuguese");
        assert_eq!(label("sw"), "SW");
    }

    #[test]
    fn lines_follow_each_other_with_words() {
        assert!(check(&[cue(0, 900, "Hello"), cue(900, 2000, "there")]).is_ok());
        let long = "a".repeat(CUE_CHARS + 1);
        let e = check(&[
            cue(-1, -1, " "),
            cue(500, 400, &long),
            cue(300, 600, "Back"),
        ])
        .unwrap_err();
        let fields = e.extra.unwrap().1;
        assert_eq!(fields["cues.0.text"], "Write what is said");
        assert_eq!(fields["cues.0.start"], "Start at 0 or later");
        assert_eq!(fields["cues.0.end"], "End after the start");
        assert_eq!(fields["cues.1.text"], "At most 200 characters");
        assert_eq!(fields["cues.1.end"], "End after the start");
        assert_eq!(fields["cues.2.start"], "Start after the line before ends");
        let many = vec![cue(0, 1, "x"); MAX_CUES + 1];
        assert_eq!(
            check(&many).unwrap_err().extra.unwrap().1["cues"],
            "Captions have at most 2000 lines"
        );
    }

    #[test]
    fn webvtt_is_written_by_the_clock() {
        let out = vtt(&[
            cue(0, 1500, "Hi --> there\n\nfriend"),
            cue(3_723_004, 3_725_000, "Later"),
        ]);
        assert_eq!(
            out,
            "WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.500\nHi -> there\nfriend\n\n2\n01:02:03.004 --> 01:02:05.000\nLater\n"
        );
        assert_eq!(stamp(-5), "00:00:00.000");
    }

    #[test]
    fn long_stretches_are_cut_between_words() {
        let words = vec!["word"; 40].join(" ");
        let got = lines(&[
            json!({ "start": 0, "end": 4000, "text": words }),
            json!({ "start": 5000, "end": 5000, "text": "Empty time" }),
            json!({ "start": 6000, "end": 7000, "text": "  " }),
            json!({ "start": 3500, "end": 9000, "text": "Overlaps the one before" }),
        ]);
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!((got[0].start, got[2].end), (0, 4000));
        assert!(got.iter().all(|c| c.text.chars().count() <= 84));
        assert_eq!(got[1].start, got[0].end);
        assert_eq!((got[3].start, got[3].end), (4000, 9000));
        assert_eq!(got[3].text, "Overlaps the one before");
        // A word longer than a line is cut to what a line holds.
        let one = lines(&[json!({ "start": 0, "end": 10, "text": "x".repeat(300) })]);
        assert_eq!(one[0].text.len(), CUE_CHARS);
    }

    #[test]
    fn players_are_told_where_the_captions_are() {
        assert_eq!(attribute("acme", "v1", &[]), "");
        let a = attribute("acme", "v1", &["en".into()]);
        assert!(a.starts_with(" data-cms-captions=\"[{&quot;"), "{a}");
        assert!(
            a.contains("/api/public/o/acme/videos/v1/captions/en.json"),
            "{a}"
        );
        assert!(a.contains("English"), "{a}");
    }
}
