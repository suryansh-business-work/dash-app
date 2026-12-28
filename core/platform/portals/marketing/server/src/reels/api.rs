//! The reel studio's routes and, for AI clients, the same work as tools. Everybody of the organization who may open the
//! portal works with reels; only an owner or admin reports on an export (that is what a renderer does).

use super::ai::{self, Wish};
use super::exports::{self, Progress};
use super::timeline::{ASPECTS, Op, Timeline};
use super::{
    Begin, Reel, Saved, begin, checks, library, load, made, platform_ok, results, save_timeline,
    some, variants, versions,
};
use crate::common::{fields, live, manager, save, viewer};
use crate::store;
use crate::util::text;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post, routing::put};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::internal;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};

type Res = ApiResult<Json<Value>>;
const FORMATS: [&str; 2] = ["mp4", "webm"];
const SIZES: [&str; 2] = ["720p", "1080p"];
const STATUSES: [&str; 4] = ["draft", "ready", "exported", "archived"];

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct NewReel {
    /// Up to 80 characters.
    pub name: String,
    /// 9:16 (the default), 1:1, 4:5 or 16:9.
    #[serde(default)]
    pub aspect: Option<String>,
    /// The network it is for: instagram, facebook, threads, youtube, linkedin or x.
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub caption: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct Meta {
    #[serde(default)]
    pub name: Option<String>,
    /// A network, or empty for none.
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub caption: Option<String>,
    /// draft, ready, exported or archived.
    #[serde(default)]
    pub status: Option<String>,
    /// The `posts` record this reel was posted as, to read its results; empty to unlink.
    #[serde(default)]
    pub post: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct TimelineIn {
    /// The whole timeline: `{ aspect, tracks: [{ id, kind, name, clips }], subtitles, voice }`.
    pub timeline: Value,
    /// The reel's `version` you worked from; the save is refused when it has moved on.
    #[serde(default)]
    pub rev: Option<i64>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct VariantIn {
    /// What sets the copy apart, like "Square" or "Short".
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub aspect: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct VoiceIn {
    /// What the voice says; its subtitles are made from it.
    pub script: String,
    /// Words a minute, 60 to 260; 150 when left out.
    #[serde(default)]
    pub wpm: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct CreateIn {
    /// What the reel is about, in up to 2,000 characters.
    pub prompt: String,
    #[serde(default)]
    pub aspect: Option<String>,
    /// How long it should be, 5 to 180; 30 when left out.
    #[serde(default)]
    pub seconds: Option<i64>,
    #[serde(default)]
    pub platform: Option<String>,
    /// A reel to put the plan into as a new version; empty makes a new reel.
    #[serde(default)]
    pub reel: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct ChatIn {
    /// What to change, in up to 2,000 characters.
    pub message: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct AcceptIn {
    /// The `ops` of a proposal.
    pub ops: Vec<Op>,
    /// The `rev` of the proposal.
    #[serde(default)]
    pub rev: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct ExportIn {
    /// mp4 (the default) or webm.
    #[serde(default)]
    pub format: Option<String>,
    /// 720p or 1080p (the default).
    #[serde(default)]
    pub resolution: Option<String>,
    /// Burn the subtitle cues into the picture (the default), or leave them out.
    #[serde(default)]
    pub subtitles: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct StockIn {
    /// Words to look for.
    pub query: String,
    /// photos or videos.
    pub kind: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct UrlIn {
    /// The https address of a picture, video or sound file.
    pub url: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Deserialize, JsonSchema, Default)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct LibraryQ {
    /// image, video or audio; empty for all.
    pub kind: String,
    pub q: String,
    pub page: i64,
}

#[derive(Deserialize, JsonSchema, Default)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct ListQ {
    pub q: String,
    pub status: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Id {
    /// A `reels` record.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct VersionIn {
    pub id: String,
    /// A `reel-versions` record of this reel.
    pub version: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct JobIn {
    /// A `reel-exports` record.
    pub id: String,
    #[serde(flatten)]
    pub progress: Progress,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/reels", get(list_route).post(create_route))
        .route("/o/{org}/reels/library", get(library_route))
        .route("/o/{org}/reels/stock", post(stock_route))
        .route("/o/{org}/reels/source-url", post(url_route))
        .route("/o/{org}/reels/results", get(results_route))
        .route("/o/{org}/reels/ai-create", post(ai_create_route))
        .route("/o/{org}/reels/exports/{job}", put(job_route))
        .route("/internal/reel-exports/{org}/{job}", get(renderer_route))
        .route("/o/{org}/reels/{id}", get(detail_route).put(meta_route))
        .route("/o/{org}/reels/{id}/timeline", put(timeline_route))
        .route("/o/{org}/reels/{id}/variants", post(variant_route))
        .route(
            "/o/{org}/reels/{id}/versions/{version}/restore",
            post(restore_route),
        )
        .route("/o/{org}/reels/{id}/voice", post(voice_route))
        .route("/o/{org}/reels/{id}/voice/speak", post(speak_route))
        .route("/o/{org}/reels/{id}/picture", post(picture_route))
        .route("/o/{org}/reels/files/{file}", get(file_route))
        .route("/o/{org}/reels/{id}/chat", post(chat_route))
        .route("/o/{org}/reels/{id}/chat/accept", post(accept_route))
        .route("/o/{org}/reels/{id}/checks", get(checks_route))
        .route("/o/{org}/reels/{id}/results", get(one_results_route))
        .route(
            "/o/{org}/reels/{id}/exports",
            get(exports_route).post(export_route),
        )
}

pub(super) fn out(reel: &Reel) -> Value {
    json!({ "reel": reel.rec.json(), "timeline": reel.timeline })
}

fn aspect(a: Option<&str>) -> ApiResult<&str> {
    let a = a.unwrap_or("9:16");
    if ASPECTS.contains(&a) {
        Ok(a)
    } else {
        Err(fields(&[("aspect", "Pick a shape")]))
    }
}

pub async fn list(records: &Records, org: &str, q: &ListQ) -> ApiResult<Value> {
    let all = crate::common::every(records, org, super::REELS).await?;
    let mut counts = std::collections::HashMap::<String, i64>::new();
    for r in &all {
        if let Some(parent) = text(&r.values, "variantOf") {
            *counts.entry(parent).or_insert(0) += 1;
        }
    }
    let words = q.q.trim().to_lowercase();
    let mut items: Vec<Value> = all
        .iter()
        .filter(|r| {
            q.status.is_empty() || text(&r.values, "status").as_deref() == Some(q.status.as_str())
        })
        .filter(|r| {
            words.is_empty()
                || text(&r.values, "name").is_some_and(|n| n.to_lowercase().contains(&words))
        })
        .map(|r| {
            let mut v = r.json();
            v["variants"] = json!(counts.get(&r.id).copied().unwrap_or(0));
            v["values"]["timeline"] = Value::Null;
            v
        })
        .collect();
    items.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
    Ok(json!({ "items": items, "total": items.len() }))
}

pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    let parent = match text(&reel.rec.values, "variantOf") {
        Some(p) => live(records, org, super::REELS, &p)
            .await
            .ok()
            .map(|r| json!({ "id": r.id, "name": r.values.get("name") })),
        None => None,
    };
    let mut v = out(&reel);
    v["reel"]["values"]["timeline"] = Value::Null;
    v["versions"] = json!(versions(records, org, id).await?);
    v["variants"] = json!(variants(records, org, id).await?);
    v["parent"] = json!(parent);
    v["exports"] = json!(exports::list(records, org, id).await?);
    Ok(v)
}

async fn create(records: &Records, org: &str, a: &NewReel, by: &str) -> ApiResult<Value> {
    let shape = aspect(a.aspect.as_deref())?;
    let b = Begin {
        name: &a.name,
        aspect: shape,
        platform: a.platform.as_deref().unwrap_or_default(),
        caption: a.caption.as_deref().unwrap_or_default(),
        origin: "save",
        note: "",
    };
    let reel = begin(records, org, &b, Timeline::blank(shape), Map::new(), by).await?;
    Ok(out(&reel))
}

pub async fn change_meta(
    records: &Records,
    org: &str,
    id: &str,
    m: &Meta,
    by: &str,
) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    let mut set = Map::new();
    if let Some(n) = &m.name {
        set.insert("name".into(), json!(super::name_of(n)?));
    }
    if let Some(p) = &m.platform {
        platform_ok(p)?;
        set.insert("platform".into(), some(p));
    }
    if let Some(c) = &m.caption {
        set.insert(
            "caption".into(),
            json!(c.trim().chars().take(5000).collect::<String>()),
        );
    }
    if let Some(s) = &m.status {
        if !STATUSES.contains(&s.as_str()) {
            return Err(fields(&[(
                "status",
                "Pick draft, ready, exported or archived",
            )]));
        }
        set.insert("status".into(), json!(s));
    }
    if let Some(p) = &m.post {
        if !p.is_empty() {
            live(records, org, "posts", p)
                .await
                .map_err(|_| fields(&[("post", "Pick a post of this organization")]))?;
        }
        set.insert("post".into(), some(p));
    }
    let saved = save(records, org, super::REELS, &reel.rec, set, by).await?;
    let reel = load(records, org, &saved.id).await?;
    Ok(out(&reel))
}

pub async fn put_timeline(
    records: &Records,
    org: &str,
    id: &str,
    a: &TimelineIn,
    by: &str,
) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    let t: Timeline = serde_json::from_value(a.timeline.clone())
        .map_err(|_| fields(&[("timeline", "The timeline is not readable.")]))?;
    let s = Saved {
        rev: a.rev,
        origin: "save",
        note: a.note.as_deref().unwrap_or_default(),
        by,
    };
    Ok(out(&save_timeline(records, org, &reel, t, &s).await?))
}

async fn write_voice(
    records: &Records,
    org: &str,
    id: &str,
    a: &VoiceIn,
    by: &str,
) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    let mut t = reel.timeline.clone();
    super::voice::write(&mut t, &a.script, a.wpm);
    let s = Saved {
        rev: None,
        origin: "voice",
        note: "Voiceover script and subtitles",
        by,
    };
    let mut v = out(&save_timeline(records, org, &reel, t, &s).await?);
    v["voice"] = json!({ "audio": false, "note": "Have the script read aloud with read_reel_voiceover_aloud, or put a recording on the audio track." });
    Ok(v)
}

async fn ai_create(records: &Records, org: &str, a: &CreateIn, by: &str) -> ApiResult<Value> {
    let into = match a.reel.as_deref().filter(|r| !r.is_empty()) {
        Some(id) => Some(load(records, org, id).await?),
        None => None,
    };
    let own = into.as_ref().map(|r| {
        (
            r.timeline.aspect.clone(),
            text(&r.rec.values, "platform").unwrap_or_default(),
        )
    });
    let (shape, plat) = (
        a.aspect.clone().or(own.as_ref().map(|o| o.0.clone())),
        a.platform.clone().or(own.map(|o| o.1)),
    );
    let w = Wish {
        prompt: &a.prompt,
        aspect: aspect(shape.as_deref())?,
        seconds: a.seconds.unwrap_or(30),
        platform: plat.as_deref().unwrap_or_default(),
    };
    Ok(out(&ai::create(records, org, &w, into.as_ref(), by).await?))
}

async fn run_export(
    records: &Records,
    org: &str,
    id: &str,
    a: &ExportIn,
    by: &str,
) -> ApiResult<Value> {
    let (f, s) = (
        a.format.as_deref().unwrap_or("mp4"),
        a.resolution.as_deref().unwrap_or("1080p"),
    );
    if !FORMATS.contains(&f) {
        return Err(fields(&[("format", "Pick mp4 or webm")]));
    }
    if !SIZES.contains(&s) {
        return Err(fields(&[("resolution", "Pick 720p or 1080p")]));
    }
    let reel = load(records, org, id).await?;
    let subtitles = a.subtitles.unwrap_or(true);
    exports::ask(records, org, &reel, f, s, subtitles, by).await
}

pub async fn check(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    let v = &reel.rec.values;
    let r = checks::run(
        &reel.timeline,
        &text(v, "platform").unwrap_or_default(),
        &text(v, "caption").unwrap_or_default(),
    );
    Ok(json!(r))
}

async fn restore_version(
    records: &Records,
    org: &str,
    id: &str,
    version: &str,
    by: &str,
) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    Ok(out(&super::restore(records, org, &reel, version, by).await?))
}

async fn make_variant(
    records: &Records,
    org: &str,
    id: &str,
    a: &VariantIn,
    by: &str,
) -> ApiResult<Value> {
    let reel = load(records, org, id).await?;
    if let Some(s) = &a.aspect {
        aspect(Some(s))?;
    }
    let made = super::variant(
        records,
        org,
        &reel,
        &a.label,
        a.aspect.as_deref(),
        a.platform.as_deref(),
        by,
    )
    .await?;
    Ok(out(&made))
}

fn bad_job(id: &str, org: &str) -> ApiError {
    ApiError::not_found(format!("{id} is no export of {org}."))
}

async fn set_job(records: &Records, org: &str, a: &JobIn, by: &str) -> ApiResult<Value> {
    store::seek::<super::Export>(records, org, &a.id)
        .await?
        .ok_or_else(|| bad_job(&a.id, org))?;
    exports::update(records, org, &a.id, &a.progress, by).await
}

// ---- Routes ----

async fn list_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<ListQ>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(list(&st.records, &org, &q).await?))
}

async fn create_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<NewReel>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(create(&st.records, &org, &a, &who.email).await?))
}

async fn library_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<LibraryQ>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        library::files(&st.records, &org, &q.kind, &q.q, q.page).await?,
    ))
}

async fn stock_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<StockIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        library::stock(&st.records, &org, &a.query, &a.kind, &who.email).await?,
    ))
}

async fn url_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<UrlIn>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        json!({ "source": library::from_url(&a.url, &a.name)? }),
    ))
}

async fn results_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(results::of_all(&st.records, &org).await?))
}

async fn ai_create_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<CreateIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(ai_create(&st.records, &org, &a, &who.email).await?))
}

async fn job_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, job)): Path<(String, String)>,
    Json(p): Json<Progress>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    let a = JobIn {
        id: job,
        progress: p,
    };
    Ok(Json(set_job(&st.records, &org, &a, &who.email).await?))
}

async fn detail_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(detail(&st.records, &org, &id).await?))
}

async fn meta_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(m): Json<Meta>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        change_meta(&st.records, &org, &id, &m, &who.email).await?,
    ))
}

async fn timeline_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<TimelineIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        put_timeline(&st.records, &org, &id, &a, &who.email).await?,
    ))
}

async fn variant_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<VariantIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        make_variant(&st.records, &org, &id, &a, &who.email).await?,
    ))
}

async fn restore_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, version)): Path<(String, String, String)>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        restore_version(&st.records, &org, &id, &version, &who.email).await?,
    ))
}

async fn voice_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<VoiceIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        write_voice(&st.records, &org, &id, &a, &who.email).await?,
    ))
}

async fn speak_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<made::SpeakIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        made::speak(&st.records, &org, &id, &a, &who.email).await?,
    ))
}

async fn picture_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<made::DrawIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        made::draw(&st.records, &org, &id, &a, &who.email).await?,
    ))
}

async fn file_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, file)): Path<(String, String)>,
) -> ApiResult<axum::response::Response> {
    viewer(&st, &h, &org).await?;
    let (b, bytes) = made::file(&st.records, &org, &file).await?;
    Ok(portal_engine::blobs::respond(&b, bytes, &h))
}

async fn chat_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<ChatIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        ai::propose(&st.records, &org, &id, &a.message, &who.email).await?,
    ))
}

async fn accept_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<AcceptIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        ai::accept(&st.records, &org, &id, &a.ops, a.rev, &who.email).await?,
    ))
}

async fn checks_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(check(&st.records, &org, &id).await?))
}

async fn one_results_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    let reel = load(&st.records, &org, &id).await?;
    Ok(Json(results::of_one(&st.records, &org, &reel).await?))
}

async fn exports_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    viewer(&st, &h, &org).await?;
    load(&st.records, &org, &id).await?;
    Ok(Json(
        json!({ "items": exports::list(&st.records, &org, &id).await? }),
    ))
}

async fn export_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(a): Json<ExportIn>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        run_export(&st.records, &org, &id, &a, &who.email).await?,
    ))
}

/// The reel renderer reads a job with its timeline (`portal_engine::internal`: only the platform's own services, never
/// from outside).
async fn renderer_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, job)): Path<(String, String)>,
) -> Res {
    internal::only(&st, &h)?;
    store::seek::<super::Export>(&st.records, &org, &job)
        .await?
        .ok_or_else(|| bad_job(&job, &org))?;
    Ok(Json(exports::for_renderer(&st.records, &org, &job).await?))
}

// ---- Tools ----

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("list_reels", "The reels of the studio, newest change first, with how many variants each has. Filter by words in the name or by status.",
            |c: ToolCall, a: ListQ| async move { list(&c.state.records, &c.org, &a).await }).for_members(),
        McpTool::read("get_reel", "One reel with its timeline, versions, variants, exports and the reel it is a variant of.",
            |c: ToolCall, a: Id| async move { detail(&c.state.records, &c.org, &a.id).await }).for_members(),
        McpTool::write("create_reel", "Makes an empty reel with a blank timeline (video, audio and text tracks).",
            |c: ToolCall, a: NewReel| async move { create(&c.state.records, &c.org, &a, &c.actor.email).await }).for_members(),
        McpTool::write("update_reel", "Changes a reel's name, network, caption, status or the post it was posted as. Not its timeline: use save_reel_timeline.",
            |c: ToolCall, a: UpdateIn| async move { change_meta(&c.state.records, &c.org, &a.id, &a.meta, &c.actor.email).await }).for_members(),
        McpTool::write("save_reel_timeline", "Saves a whole timeline for a reel and keeps it as a new version. Tracks are video, audio or text; times are milliseconds.",
            |c: ToolCall, a: TimelineTool| async move { put_timeline(&c.state.records, &c.org, &a.id, &a.body, &c.actor.email).await }).for_members(),
        McpTool::write("duplicate_reel_as_variant", "Copies a reel as a variant: the same timeline with its own versions, optionally in another shape or for another network.",
            |c: ToolCall, a: VariantTool| async move { make_variant(&c.state.records, &c.org, &a.id, &a.body, &c.actor.email).await }).for_members(),
        McpTool::write("restore_reel_version", "Puts an older version of a reel back as a new version.",
            |c: ToolCall, a: VersionIn| async move { restore_version(&c.state.records, &c.org, &a.id, &a.version, &c.actor.email).await }).for_members(),
        McpTool::read("list_reel_library", "Pictures, videos and sounds of the Uploads library that a reel can use, 48 a page.",
            |c: ToolCall, a: LibraryQ| async move { library::files(&c.state.records, &c.org, &a.kind, &a.q, a.page).await }).for_members(),
        McpTool::write("search_reel_stock", "Looks for stock photos or videos with the organization's connected stock service. Each item has a `source` to put on a clip.",
            |c: ToolCall, a: StockIn| async move { library::stock(&c.state.records, &c.org, &a.query, &a.kind, &c.actor.email).await }).for_members(),
        McpTool::read("make_reel_source_from_url", "Checks the https address of a picture, video or sound file and gives the `source` to put on a clip.",
            |_: ToolCall, a: UrlIn| async move { Ok(json!({ "source": library::from_url(&a.url, &a.name)? })) }).for_members(),
        McpTool::write("write_reel_voiceover", "Sets the voiceover script of a reel and makes its subtitles from the script's timing. read_reel_voiceover_aloud then has it read aloud.",
            |c: ToolCall, a: VoiceTool| async move { write_voice(&c.state.records, &c.org, &a.id, &a.body, &c.actor.email).await }).for_members(),
        McpTool::write("read_reel_voiceover_aloud", "Has the organization's speech provider (through Integrations) read the reel's script aloud, puts the voice on the sound track in place of the last one and times the subtitles to it. A new version; it costs money.",
            |c: ToolCall, a: SpeakTool| async move { made::speak(&c.state.records, &c.org, &a.id, &a.body, &c.actor.email).await }).for_members(),
        McpTool::write("make_reel_picture", "Has the organization's image service (through Integrations) make a picture from words for a reel. The answer's `source` goes on a clip with save_reel_timeline or apply_reel_edit. It costs money.",
            |c: ToolCall, a: DrawTool| async move { made::draw(&c.state.records, &c.org, &a.id, &a.body, &c.actor.email).await }).for_members(),
        McpTool::write("create_reel_from_plan", "Makes a reel from a plan you wrote yourself: name, caption and scenes with what the picture shows, words on the screen, narration, seconds and the address of the media. Use this when the person wants you to make the reel: it needs no AI key of the organization. For the media, put files in the library with the Uploads tools (upload_file up to 4 MB, or import_file_from_link) and take their address from list_reel_library. Then check_reel, export_reel, and list_reel_exports until it is done. Its fileUrl can go straight into compose_social_post as media_url.",
            |c: ToolCall, a: ai::PlanIn| async move { Ok(out(&ai::from_plan(&c.state.records, &c.org, a, &c.actor.email).await?)) }).for_members(),
        McpTool::write("create_reel_with_ai", "Asks the organization's own AI provider (it needs an AI key in Integrations) to plan a reel from a prompt: scenes, words on the screen, narration and subtitles. Makes a new reel, or a new version of `reel`. Scenes have no media yet.",
            |c: ToolCall, a: CreateIn| async move { ai_create(&c.state.records, &c.org, &a, &c.actor.email).await }).for_members(),
        McpTool::write("suggest_reel_edit", "Asks AI how to change a reel's timeline for a request. Nothing is saved: the answer lists the changes and the `ops` to pass to apply_reel_edit.",
            |c: ToolCall, a: ChatTool| async move { ai::propose(&c.state.records, &c.org, &a.id, &a.body.message, &c.actor.email).await }).for_members(),
        McpTool::write("apply_reel_edit", "Takes the changes of suggest_reel_edit and saves them as a new version.",
            |c: ToolCall, a: AcceptTool| async move { ai::accept(&c.state.records, &c.org, &a.id, &a.body.ops, a.body.rev, &c.actor.email).await }).for_members(),
        McpTool::read("check_reel", "Checks a reel before it goes out: length, shape, missing media, subtitles, caption length and what its network takes.",
            |c: ToolCall, a: Id| async move { check(&c.state.records, &c.org, &a.id).await }).for_members(),
        McpTool::read("get_reel_results", "How a posted reel did: views, likes, comments, shares and engagement of its post, next to the other reels.",
            |c: ToolCall, a: Id| async move {
                let reel = load(&c.state.records, &c.org, &a.id).await?;
                results::of_one(&c.state.records, &c.org, &reel).await
            }).for_members(),
        McpTool::write("export_reel", "Asks for a video file of a reel (mp4 or webm, 720p or 1080p, subtitles burnt in or not). The reel renderer makes it and keeps it in Uploads; a reel with errors in its check is refused.",
            |c: ToolCall, a: ExportTool| async move { run_export(&c.state.records, &c.org, &a.id, &a.body, &c.actor.email).await }).for_members(),
        McpTool::read("list_reel_exports", "The export jobs of a reel, newest first, with their status.",
            |c: ToolCall, a: Id| async move { Ok(json!({ "items": exports::list(&c.state.records, &c.org, &a.id).await? })) }).for_members(),
        McpTool::write("update_reel_export", "What a renderer reports of an export job: rendering, done (with the https address of the file), failed or cancelled.",
            |c: ToolCall, a: JobIn| async move { set_job(&c.state.records, &c.org, &a, &c.actor.email).await }),
    ]
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct UpdateIn {
    id: String,
    #[serde(flatten)]
    meta: Meta,
}

macro_rules! with_id {
    ($name:ident, $body:ty) => {
        #[derive(Deserialize, JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        struct $name {
            /// A `reels` record.
            id: String,
            #[serde(flatten)]
            body: $body,
        }
    };
}
with_id!(TimelineTool, TimelineIn);
with_id!(VariantTool, VariantIn);
with_id!(VoiceTool, VoiceIn);
with_id!(SpeakTool, made::SpeakIn);
with_id!(DrawTool, made::DrawIn);
with_id!(ChatTool, ChatIn);
with_id!(AcceptTool, AcceptIn);
with_id!(ExportTool, ExportIn);
