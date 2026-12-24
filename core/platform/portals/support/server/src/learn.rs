//! The Learning console: what a person of the organization may watch, with how far they got. Everything under
//! `/api/o/:org/support/learn` answers only the learnings the person's audience allows (`audience.rs`), so a page
//! that only gets this one route (a member limited to that page) can still read the video, its subtitles and its
//! thumbnail. A person's progress is kept per learning (`progress.rs`): where they stopped, and whether they finished.
//!
//! "Continue watching" is what was started and not finished, newest first. "Watch next" is, in each playlist the person
//! has started, the video after the last one they finished; then whatever they have not started, in the order of the
//! library.

use crate::audience::{self, Who, staff_sees};
use crate::playlists::{all_playlists, in_order, title_of};
use crate::progress::{self, Progress};
use crate::routes::{self, field_error, live};
use crate::rules::{number, text};
use crate::{feed, subtitles, team, versions, video};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const PAGE: usize = 12;
const MOST: usize = 50;
const CONTINUE: usize = 6;
const NEXT: usize = 5;

/// What the library is narrowed to.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct Ask {
    /// Words in the title or description.
    pub q: String,
    /// A topic's id.
    pub topic: String,
    /// A value of the Learning areas list.
    pub area: String,
    /// A playlist's id.
    pub playlist: String,
    /// A language code.
    pub language: String,
    /// all (default), todo (not finished), started or done.
    pub show: String,
    pub page: usize,
    /// 1 to 50, default 12.
    pub page_size: usize,
}

fn gone() -> ApiError {
    ApiError::not_found("This video is not here any more.")
}

/// The person looking, from the sign-in.
pub async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    let (user, access) = state.org(headers, org).await?;
    Ok(Who::of(&user, &access))
}

/// The learnings the person may watch, in the order of the library.
async fn watchable(records: &Records, org: &str, who: &Who) -> ApiResult<Vec<RecordView>> {
    let mut matching = Map::new();
    matching.insert("status".into(), json!("published"));
    let mut all: Vec<RecordView> = records
        .all(org, "learnings", &matching)
        .await?
        .into_iter()
        .filter(|l| staff_sees(&l.values, who))
        .collect();
    in_order(&mut all);
    Ok(all)
}

/// A learning the person may watch, or "not here any more".
pub async fn visible(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<RecordView> {
    let found = live(records, org, "learnings", id)
        .await
        .map_err(|_| gone())?;
    let open = text(&found.values, "status").as_deref() == Some("published")
        && staff_sees(&found.values, who);
    if open { Ok(found) } else { Err(gone()) }
}

/// The names the pages show instead of codes.
struct Names {
    topics: HashMap<String, String>,
    areas: Vec<(String, String)>,
    languages: Vec<(String, String)>,
    playlists: Vec<RecordView>,
}

impl Names {
    async fn load(records: &Records, org: &str) -> ApiResult<Self> {
        let topics = records.all(org, "learning-topics", &Map::new()).await?;
        Ok(Self {
            topics: topics
                .iter()
                .map(|t| (t.id.clone(), text(&t.values, "label").unwrap_or_default()))
                .collect(),
            areas: records.choices(org, "learnings", "area"),
            languages: records.choices(org, "learnings", "language"),
            playlists: all_playlists(records, org).await?,
        })
    }

    fn label(list: &[(String, String)], code: &str) -> String {
        list.iter()
            .find(|(c, _)| c == code)
            .map_or_else(|| code.to_owned(), |(_, l)| l.clone())
    }

    fn playlist(&self, id: &str) -> Option<&RecordView> {
        self.playlists
            .iter()
            .find(|p| p.id == id && crate::rules::flag(&p.values, "active") != Some(false))
    }
}

fn length_of(l: &RecordView) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    {
        number(&l.values, "durationSec").map_or(0, |n| n as i64)
    }
}

fn item(
    l: &RecordView,
    names: &Names,
    mine: &HashMap<String, Progress>,
    place: &HashMap<String, usize>,
) -> Value {
    let v = &l.values;
    let topic = text(v, "topic").unwrap_or_default();
    let area = text(v, "area").unwrap_or_default();
    let language = text(v, "language").unwrap_or_default();
    let playlist = text(v, "playlist").unwrap_or_default();
    let named = names.playlist(&playlist);
    let (w, h) = (number(v, "videoWidth"), number(v, "videoHeight"));
    json!({
        "id": l.id, "title": text(v, "title"), "description": text(v, "description"),
        "topic": topic, "topicLabel": names.topics.get(&topic),
        "area": area, "areaLabel": if area.is_empty() { None } else { Some(Names::label(&names.areas, &area)) },
        "language": language, "languageLabel": Names::label(&names.languages, &language),
        "durationSec": length_of(l), "audience": audience::audience_of(v),
        "playlist": named.map(|p| p.id.clone()), "playlistTitle": named.map(title_of),
        "position": named.and_then(|_| place.get(&l.id)),
        "thumbnail": feed::thumbnail_of(l), "vertical": w.zip(h).map(|(w, h)| h > w),
        "chapters": audience::chapters_of(v).len(),
        "progress": mine.get(&l.id).map(|p| p.json(length_of(l))),
    })
}

/// For each learning, its place (from 1) among the watchable ones of its playlist.
fn places(all: &[RecordView]) -> HashMap<String, usize> {
    let mut count: HashMap<String, usize> = HashMap::new();
    let mut out = HashMap::new();
    for l in all {
        if let Some(p) = text(&l.values, "playlist") {
            let n = count.entry(p).or_default();
            *n += 1;
            out.insert(l.id.clone(), *n);
        }
    }
    out
}

fn counted(list: Vec<(String, String)>, tally: &HashMap<String, usize>) -> Vec<Value> {
    list.into_iter()
        .filter_map(|(value, label)| {
            let n = tally.get(&value).copied().unwrap_or(0);
            (n > 0).then(|| json!({ "value": value, "label": label, "count": n }))
        })
        .collect()
}

fn tally(all: &[RecordView], key: &str) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for l in all {
        if let Some(k) = text(&l.values, key) {
            *out.entry(k).or_default() += 1;
        }
    }
    out
}

/// What to watch after what the person has done: the next one of each playlist they are in, then what is new to them.
fn watch_next<'a>(
    all: &'a [RecordView],
    names: &Names,
    mine: &HashMap<String, Progress>,
) -> Vec<&'a RecordView> {
    let mut picks: Vec<(i64, &RecordView)> = Vec::new();
    for p in &names.playlists {
        let inside: Vec<&RecordView> = all
            .iter()
            .filter(|l| text(&l.values, "playlist").as_deref() == Some(p.id.as_str()))
            .collect();
        let last = inside
            .iter()
            .rposition(|l| mine.get(&l.id).is_some_and(|m| m.done));
        let stamp = inside
            .iter()
            .filter_map(|l| mine.get(&l.id).map(|m| m.at))
            .max();
        if let (Some(last), Some(stamp)) = (last, stamp) {
            let after = inside[last + 1..]
                .iter()
                .find(|l| !mine.get(&l.id).is_some_and(|m| m.done || m.started()));
            if let Some(next) = after {
                picks.push((stamp, next));
            }
        }
    }
    picks.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut out: Vec<&RecordView> = picks.into_iter().map(|(_, l)| l).collect();
    for l in all {
        if out.len() >= NEXT {
            break;
        }
        let touched = mine.get(&l.id).is_some_and(|m| m.done || m.started());
        if !touched && !out.iter().any(|o| o.id == l.id) {
            out.push(l);
        }
    }
    out.truncate(NEXT);
    out
}

/// The library: what the person may watch, narrowed by `ask`, with the filters to narrow it more, what they
/// are in the middle of, and what to watch next.
pub async fn library(records: &Records, org: &str, who: &Who, ask: &Ask) -> ApiResult<Value> {
    let all = watchable(records, org, who).await?;
    let names = Names::load(records, org).await?;
    let mine = progress::of_person(records, org, &who.email).await?;
    let place = places(&all);
    let found = ask.q.trim().to_lowercase();
    let state = |l: &RecordView| mine.get(&l.id);
    let rows: Vec<&RecordView> = all
        .iter()
        .filter(|l| ask.topic.is_empty() || text(&l.values, "topic").as_deref() == Some(&ask.topic))
        .filter(|l| ask.area.is_empty() || text(&l.values, "area").as_deref() == Some(&ask.area))
        .filter(|l| {
            ask.playlist.is_empty() || text(&l.values, "playlist").as_deref() == Some(&ask.playlist)
        })
        .filter(|l| {
            ask.language.is_empty() || text(&l.values, "language").as_deref() == Some(&ask.language)
        })
        .filter(|l| {
            found.is_empty()
                || ["title", "description"]
                    .iter()
                    .any(|k| text(&l.values, k).is_some_and(|t| t.to_lowercase().contains(&found)))
        })
        .filter(|l| match ask.show.as_str() {
            "todo" => !state(l).is_some_and(|p| p.done),
            "started" => state(l).is_some_and(Progress::started),
            "done" => state(l).is_some_and(|p| p.done),
            _ => true,
        })
        .collect();
    let size = if ask.page_size == 0 {
        PAGE
    } else {
        ask.page_size.min(MOST)
    };
    let page = ask.page.max(1);
    let shown: Vec<Value> = rows
        .iter()
        .skip((page - 1) * size)
        .take(size)
        .map(|l| item(l, &names, &mine, &place))
        .collect();
    let mut started: Vec<&RecordView> = all
        .iter()
        .filter(|l| state(l).is_some_and(Progress::started))
        .collect();
    started.sort_by_key(|l| std::cmp::Reverse(state(l).map_or(0, |p| p.at)));
    let playlists: Vec<Value> =
        names
            .playlists
            .iter()
            .filter(|p| crate::rules::flag(&p.values, "active") != Some(false))
            .filter_map(|p| {
                let inside: Vec<&RecordView> = all
                    .iter()
                    .filter(|l| text(&l.values, "playlist").as_deref() == Some(p.id.as_str()))
                    .collect();
                (!inside.is_empty()).then(|| {
                let done = inside.iter().filter(|l| state(l).is_some_and(|m| m.done)).count();
                json!({ "value": p.id, "label": title_of(p), "count": inside.len(), "done": done })
            })
            })
            .collect();
    let topics: Vec<(String, String)> = names
        .topics
        .iter()
        .map(|(i, l)| (i.clone(), l.clone()))
        .collect();
    let mut topics = counted(topics, &tally(&all, "topic"));
    topics.sort_by_key(|t| t["label"].as_str().unwrap_or_default().to_lowercase());
    Ok(json!({
        "items": shown, "total": rows.len(), "page": page, "pageSize": size,
        "continue": started.iter().take(CONTINUE).map(|l| item(l, &names, &mine, &place)).collect::<Vec<_>>(),
        "next": watch_next(&all, &names, &mine).iter().map(|l| item(l, &names, &mine, &place)).collect::<Vec<_>>(),
        "facets": {
            "topics": topics, "areas": counted(names.areas.clone(), &tally(&all, "area")),
            "languages": counted(names.languages.clone(), &tally(&all, "language")), "playlists": playlists,
        },
        "stats": {
            "total": all.len(), "done": all.iter().filter(|l| state(l).is_some_and(|p| p.done)).count(),
            "started": all.iter().filter(|l| state(l).is_some_and(Progress::started)).count(),
        },
    }))
}

fn base(org: &str, id: &str) -> String {
    let org: String = url::form_urlencoded::byte_serialize(org.as_bytes()).collect();
    format!("/api/o/{org}/support/learn/{id}")
}

/// One video to watch: where it plays, its subtitles and other languages, its chapters, where the person stopped,
/// and its playlist with the video before and after.
pub async fn watch(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    let l = visible(records, org, who, id).await?;
    let all = watchable(records, org, who).await?;
    let names = Names::load(records, org).await?;
    let mine = progress::of_person(records, org, &who.email).await?;
    let place = places(&all);
    let v = &l.values;
    let at = base(org, id);
    let playlist = text(v, "playlist").and_then(|p| names.playlist(&p).map(|r| (p, title_of(r))));
    let line = playlist.as_ref().map(|(p, title)| {
        let inside: Vec<&RecordView> = all
            .iter()
            .filter(|x| text(&x.values, "playlist").as_deref() == Some(p.as_str()))
            .collect();
        let here = inside.iter().position(|x| x.id == l.id);
        let step = |at: Option<usize>| at.and_then(|i| inside.get(i)).map(|x| x.id.clone());
        json!({
            "id": p, "title": title,
            "items": inside.iter().map(|x| json!({
                "id": x.id, "title": text(&x.values, "title"), "durationSec": length_of(x),
                "done": mine.get(&x.id).is_some_and(|m| m.done), "current": x.id == l.id,
            })).collect::<Vec<_>>(),
            "previous": step(here.and_then(|h| h.checked_sub(1))), "next": step(here.map(|h| h + 1)),
        })
    });
    let tracks: Vec<Value> = records
        .all(org, "learning-subtitles", &Map::new())
        .await?
        .iter()
        .filter(|t| text(&t.values, "learning").as_deref() == Some(id))
        .filter_map(|t| {
            let language = text(&t.values, "language")?;
            Some(json!({ "language": language, "url": format!("{at}/subtitles/{language}?v={}", t.version) }))
        })
        .collect();
    let labels: HashMap<String, String> = names.languages.iter().cloned().collect();
    let sent = text(v, "videoFile").is_some();
    let next: Vec<Value> = watch_next(&all, &names, &mine)
        .into_iter()
        .filter(|x| x.id != l.id)
        .take(3)
        .map(|x| item(x, &names, &mine, &place))
        .collect();
    Ok(json!({
        "item": item(&l, &names, &mine, &place),
        "videoUrl": if sent { json!(format!("{at}/video")) } else { json!(text(v, "videoUrl")) },
        "audioVersions": versions::public(v, &at, &labels),
        "subtitles": tracks, "chapters": audience::chapters_public(v),
        "progress": mine.get(id).map(|p| p.json(length_of(&l))),
        "playlist": line, "next": next,
    }))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ProgressInput {
    /// The second the person is at.
    pub position_sec: Option<f64>,
    /// true marks it finished, false not finished; leave out to let the position say.
    pub done: Option<bool>,
}

/// Writes down how far the person got. The first save of a video counts a play and a view in the insights, a finish
/// marks the view as completed.
pub async fn save_progress(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    input: &ProgressInput,
) -> ApiResult<Value> {
    let l = visible(records, org, who, id).await?;
    let at = match input.position_sec {
        Some(p) if p.is_finite() && p >= 0.0 => Some(p),
        None if input.done.is_some() => None,
        _ => return Err(field_error("positionSec", "Use the second you are at")),
    };
    let before = progress::get(records, org, &who.email, id).await?;
    let position = at.unwrap_or_else(|| {
        #[allow(clippy::cast_precision_loss)]
        before.as_ref().map_or(0.0, |b| b.position_sec as f64)
    });
    let length = length_of(&l);
    let now = progress::moved(before.as_ref(), position, input.done, length);
    progress::put(records, org, &who.email, id, &now).await?;
    let s = routes::settings(records, org).await?;
    let step = (before.as_ref(), &now);
    team::keep(records, org, &who.email, id, step, s.utc_offset_minutes).await?;
    let today = crate::rules::day_at(now.at, s.utc_offset_minutes);
    let new_day = before
        .as_ref()
        .is_none_or(|b| crate::rules::day_at(b.at, s.utc_offset_minutes) != today);
    let finished = now.done && !before.as_ref().is_some_and(|b| b.done);
    if new_day || finished {
        feed::played(
            records,
            org,
            &l.id,
            &format!("staff:{}", who.email),
            Some(&who.email),
            &s,
            now.done,
        )
        .await?;
    }
    Ok(now.json(length))
}

/// Starts a video again: what was watched is forgotten.
pub async fn restart(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    visible(records, org, who, id).await?;
    progress::reset(records, org, &who.email, id).await?;
    Ok(json!({ "progress": null }))
}

// ---------- routes ----------

async fn library_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(ask): Query<Ask>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    Ok(Json(library(&state.records, &org, &who, &ask).await?))
}

async fn watch_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    Ok(Json(watch(&state.records, &org, &who, &id).await?))
}

async fn progress_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ProgressInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let p = save_progress(&state.records, &org, &who, &id, &input).await?;
    Ok(Json(json!({ "progress": p })))
}

async fn restart_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let who = viewer(&state, &headers, &org).await?;
    restart(&state.records, &org, &who, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn range(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::RANGE).and_then(|v| v.to_str().ok())
}

async fn video_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let who = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let l = visible(records, &org, &who, &id).await?;
    let none = || ApiError::not_found("This learning has no uploaded video.");
    let key = text(&l.values, "videoFile").ok_or_else(none)?;
    let meta = video::meta(records, &org, &key).await?.ok_or_else(none)?;
    video::serve(records, &meta, range(&headers), true).await
}

async fn version_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, language)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let who = viewer(&state, &headers, &org).await?;
    let l = visible(&state.records, &org, &who, &id).await?;
    video::serve_version(
        &state.records,
        &org,
        &l.values,
        &language,
        range(&headers),
        true,
    )
    .await
}

async fn subtitles_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, language)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let who = viewer(&state, &headers, &org).await?;
    visible(&state.records, &org, &who, &id).await?;
    subtitles::file_of(&state.records, &org, &id, &language).await
}

pub fn router() -> Router<AppState> {
    let at = |rest: &str| format!("/o/{{org}}/support/learn{rest}");
    Router::new()
        .route(&at(""), get(library_route))
        .route(&at("/{id}"), get(watch_route))
        .route(
            &at("/{id}/progress"),
            put(progress_route).delete(restart_route),
        )
        .route(&at("/{id}/video"), get(video_route))
        .route(&at("/{id}/video/{language}"), get(version_route))
        .route(&at("/{id}/subtitles/{language}"), get(subtitles_route))
}
