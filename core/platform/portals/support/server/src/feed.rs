//! The learning videos on the public help page (under /api/public/o/<org>/support/learnings, no sign-in): the published
//! videos with a search, topics and languages, and what a visitor does with them: play, like, save, find helpful,
//! share and comment. A visitor is a random key the browser keeps (never an address); it is hashed here, and what a
//! visitor does is written down as learning activity under a made-up address of its own, so the counters, the
//! insights and the staff's tables all agree. Open while Settings offers "Learning videos" on the help page.
//!
//! Likes and saves switch on and off, one of each per visitor and video. Reads are limited to 120 a minute per address,
//! what a visitor does to 30, comments to 5.

use crate::help::{self, VISITOR};
use crate::progress::{self, Progress};
use crate::routes::{self, bump, create, field_error, live, remove};
use crate::rules::{self, Settings, now_ms, number, text};
use crate::{audience, subtitles, versions, video};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const REACTIONS: &str = "_learning_reactions";
const READS: Limit = Limit::per_minute(120, 6000);
const MEDIA: Limit = Limit::per_minute(600, 20_000);
const DOES: Limit = Limit::per_minute(30, 1500);
const COMMENTS: Limit = Limit::per_minute(5, 300);
const PAGE: usize = 10;
const MOST: usize = 30;

fn reactions(records: &Records) -> Collection<Document> {
    records.db.collection(REACTIONS)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "who": 1, "learning": 1 })
        .build();
    let made = reactions(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// Who a visitor is, from the key the browser keeps; None when it is not one.
fn who(org: &str, key: &str) -> Option<String> {
    let fits = (16..=64).contains(&key.len())
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    fits.then(|| token_hash(&format!("{org}|learnings|{key}")))
}

fn visitor_key(org: &str, key: &str) -> ApiResult<String> {
    who(org, key).ok_or_else(|| ApiError::bad_request("Open the page again."))
}

/// The made-up address the activity of a visitor is written under.
fn viewer(who: &str) -> String {
    format!("visitor-{}@viewers.invalid", &who[..who.len().min(12)])
}

/// A published learning of an organization; anything else is not there.
async fn published(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    let found = live(records, org, "learnings", id).await;
    found
        .ok()
        .filter(|l| text(&l.values, "status").as_deref() == Some("published"))
        .filter(|l| audience::public_sees(&l.values))
        .ok_or_else(|| ApiError::not_found("This video is not here any more."))
}

/// A whole video fact as a number the page can show.
fn count(v: &Map<String, Value>, key: &str) -> i64 {
    number(v, key).map_or(0, whole)
}

#[allow(clippy::cast_possible_truncation)]
fn whole(n: f64) -> i64 {
    n as i64
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Ask {
    visitor: String,
    q: String,
    topic: String,
    language: String,
    saved: Option<String>,
    focus: String,
    #[serde(rename = "ref")]
    via: String,
    page: usize,
    page_size: usize,
}

/// What each visitor has done with a set of learnings: kind to learning ids (and the rating).
async fn done_by(
    records: &Records,
    org: &str,
    who: &str,
    ids: &[String],
) -> ApiResult<HashMap<(String, String), Document>> {
    let mut rows = reactions(records)
        .find(doc! { "orgId": org, "who": who, "learning": { "$in": ids } })
        .await?;
    let mut out = HashMap::new();
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let key = (
            d.get_str("learning").unwrap_or_default().to_owned(),
            d.get_str("kind").unwrap_or_default().to_owned(),
        );
        out.insert(key, d);
    }
    Ok(out)
}

fn base(org: &str) -> String {
    format!("/api/public/o/{}/support/learnings", urlencode(org))
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

pub fn thumbnail_of(l: &RecordView) -> Option<String> {
    let t = l.values.get("thumbnail")?;
    t.get("id")
        .or(Some(t))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn item(
    org: &str,
    l: &RecordView,
    topic: &str,
    tracks: &[String],
    seen: &HashMap<(String, String), Document>,
    labels: &HashMap<String, String>,
    watched: &HashMap<String, Progress>,
) -> Value {
    let v = &l.values;
    let did = |kind: &str| seen.get(&(l.id.clone(), kind.to_owned()));
    let uploaded = text(v, "videoFile").is_some();
    let at = format!("{}/{}", base(org), l.id);
    let (w, h) = (number(v, "videoWidth"), number(v, "videoHeight"));
    json!({
        "id": l.id, "title": text(v, "title"), "description": text(v, "description"), "topic": text(v, "topic"),
        "topicLabel": topic, "language": text(v, "language"), "durationSec": count(v, "durationSec"),
        "videoUrl": if uploaded { json!(format!("{at}/video")) } else { json!(text(v, "videoUrl")) },
        "thumbnail": thumbnail_of(l).map(|_| format!("{at}/thumbnail")),
        "vertical": w.zip(h).map(|(w, h)| h > w), "subtitles": tracks,
        "languageLabel": text(v, "language").map(|l| labels.get(&l).cloned().unwrap_or(l)),
        "audioVersions": versions::public(v, &at, labels),
        "chapters": audience::chapters_public(v),
        "progress": watched.get(&l.id).map(|p| p.json(count(v, "durationSec"))),
        "views": count(v, "views"), "likes": count(v, "likes"), "comments": count(v, "comments"),
        "helpful": count(v, "helpful"), "notHelpful": count(v, "notHelpful"),
        "liked": did("like").is_some(), "saved": did("save").is_some(),
        "rating": did("rating").and_then(|d| d.get_bool("helpful").ok()),
    })
}

fn rules_told(s: &Settings) -> Value {
    let r = &s.learning;
    json!({ "comments": r.comments, "share": r.share, "save": r.save, "rating": r.rating })
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(ask): Query<Ask>,
) -> ApiResult<Json<Value>> {
    let s = help::offered(&state, &headers, &org, "learnings", "help-learnings", READS).await?;
    let records = &state.records;
    let me = if ask.visitor.is_empty() {
        None
    } else {
        Some(visitor_key(&org, &ask.visitor)?)
    };
    let topics = records.all(&org, "learning-topics", &Map::new()).await?;
    let label = |id: &str| {
        topics
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| text(&t.values, "label"))
            .unwrap_or_default()
    };
    let mut matching = Map::new();
    matching.insert("status".into(), json!("published"));
    let all: Vec<RecordView> = records
        .all(&org, "learnings", &matching)
        .await?
        .into_iter()
        .filter(|l| audience::public_sees(&l.values))
        .collect();
    let found = ask.q.trim().to_lowercase();
    let saved = if ask.saved.is_some() {
        me.as_deref()
    } else {
        None
    };
    let kept: HashSet<String> = match saved {
        Some(w) => {
            let ids: Vec<String> = all.iter().map(|l| l.id.clone()).collect();
            done_by(records, &org, w, &ids)
                .await?
                .into_keys()
                .filter(|(_, k)| k == "save")
                .map(|(l, _)| l)
                .collect()
        }
        None => HashSet::new(),
    };
    let mut rows: Vec<&RecordView> = all
        .iter()
        .filter(|l| {
            ask.topic.is_empty() || text(&l.values, "topic").as_deref() == Some(ask.topic.as_str())
        })
        .filter(|l| {
            ask.language.is_empty()
                || text(&l.values, "language").as_deref() == Some(ask.language.as_str())
        })
        .filter(|l| {
            found.is_empty()
                || ["title", "description"]
                    .iter()
                    .any(|k| text(&l.values, k).is_some_and(|t| t.to_lowercase().contains(&found)))
        })
        .filter(|l| saved.is_none() || kept.contains(&l.id))
        .collect();
    rows.sort_by(|a, b| {
        let order = |l: &RecordView| number(&l.values, "sortOrder").unwrap_or(0.0);
        order(a)
            .total_cmp(&order(b))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    // A video a shared link names comes first, whatever page it is on.
    if let Some(at) = rows.iter().position(|l| l.id == ask.focus) {
        let focus = rows.remove(at);
        rows.insert(0, focus);
        if ask.via == "share" {
            record_click(
                records,
                &org,
                &ask.focus,
                me.as_deref().unwrap_or_default(),
                &s,
            )
            .await?;
        }
    }
    let (size, page) = (ask.page_size.clamp(1, MOST), ask.page.max(1));
    let size = if ask.page_size == 0 { PAGE } else { size };
    let total = rows.len();
    let shown: Vec<&RecordView> = rows
        .into_iter()
        .skip((page - 1) * size)
        .take(size)
        .collect();
    let ids: Vec<String> = shown.iter().map(|l| l.id.clone()).collect();
    let seen = match &me {
        Some(w) => done_by(records, &org, w, &ids).await?,
        None => HashMap::new(),
    };
    let labels: HashMap<String, String> = records
        .choices(&org, "learnings", "language")
        .into_iter()
        .collect();
    let watched = match &me {
        Some(w) => progress::of_person(records, &org, w).await?,
        None => HashMap::new(),
    };
    let mut tracks: HashMap<String, Vec<String>> = HashMap::new();
    for t in records.all(&org, "learning-subtitles", &Map::new()).await? {
        let (of, language) = (text(&t.values, "learning"), text(&t.values, "language"));
        if let Some((of, language)) = of.zip(language) {
            tracks.entry(of).or_default().push(language);
        }
    }
    let items: Vec<Value> = shown
        .iter()
        .map(|l| {
            item(
                &org,
                l,
                &label(&text(&l.values, "topic").unwrap_or_default()),
                tracks.get(&l.id).map_or(&[][..], Vec::as_slice),
                &seen,
                &labels,
                &watched,
            )
        })
        .collect();
    let topics: Vec<Value> = topics
        .iter()
        .filter(|t| rules::flag(&t.values, "active") != Some(false))
        .map(|t| json!({ "value": t.id, "label": text(&t.values, "label") }))
        .collect();
    Ok(Json(json!({
        "items": items, "total": total, "page": page, "pageSize": size, "hasMore": page * size < total,
        "topics": topics, "rules": rules_told(&s),
    })))
}

/// Someone opened the page from a shared link: counted once a day for each visitor (or each page open without a key).
async fn record_click(
    records: &Records,
    org: &str,
    learning: &str,
    who: &str,
    s: &Settings,
) -> ApiResult<()> {
    let day = rules::day_at(now_ms(), s.utc_offset_minutes);
    let key = format!("{org}|{learning}|link|{who}|{day}");
    if !first(records, &key, org, learning, "link", who).await? {
        return Ok(());
    }
    note(records, org, learning, "link", who, s, None).await?;
    Ok(())
}

/// Writes a reaction down; false when it was there already.
async fn first(
    records: &Records,
    key: &str,
    org: &str,
    learning: &str,
    kind: &str,
    who: &str,
) -> ApiResult<bool> {
    let row = doc! { "_id": key, "orgId": org, "learning": learning, "kind": kind, "who": who };
    match reactions(records).insert_one(row).await {
        Ok(_) => Ok(true),
        Err(e) if matches!(*e.kind, mongodb::error::ErrorKind::Write(_)) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// One line of activity under the visitor's made-up address, and its counter. The id of the line.
async fn note(
    records: &Records,
    org: &str,
    learning: &str,
    kind: &str,
    who: &str,
    s: &Settings,
    extra: Option<Value>,
) -> ApiResult<String> {
    note_as(
        records,
        org,
        learning,
        kind,
        &viewer(who),
        VISITOR,
        s,
        extra,
    )
    .await
}

/// The same line under any address: a person of the organization writes it under their own.
#[allow(clippy::too_many_arguments)]
async fn note_as(
    records: &Records,
    org: &str,
    learning: &str,
    kind: &str,
    address: &str,
    actor: &str,
    s: &Settings,
    extra: Option<Value>,
) -> ApiResult<String> {
    let mut v = routes::obj(
        json!({ "viewer": address, "learning": learning, "kind": kind, "day": rules::day_at(now_ms(), s.utc_offset_minutes) }),
    );
    v.extend(routes::obj(extra.unwrap_or(Value::Null)));
    let made = create(records, org, "learning-activity", v, actor).await?;
    if let Some(metric) = rules::metric_of(kind) {
        bump(records, org, learning, metric, 1, actor).await?;
    }
    Ok(made.id)
}

/// Takes the line back and its count.
async fn unnote(
    records: &Records,
    org: &str,
    learning: &str,
    kind: &str,
    line: &str,
) -> ApiResult<()> {
    if !line.is_empty() {
        remove(records, org, "learning-activity", line, VISITOR)
            .await
            .ok();
    }
    if let Some(metric) = rules::metric_of(kind) {
        bump(records, org, learning, metric, -1, VISITOR).await?;
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Do {
    visitor: String,
    helpful: Option<bool>,
    completed: Option<bool>,
    name: String,
    text: String,
}

/// The settings of the open help page, the learning, and who is asking.
async fn start(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    id: &str,
    key: &str,
    limit: Limit,
) -> ApiResult<(Settings, RecordView, String)> {
    let s = help::offered(state, headers, org, "learnings", "help-learnings-do", limit).await?;
    let me = visitor_key(org, key)?;
    let l = published(&state.records, org, id).await?;
    Ok((s, l, me))
}

fn off(what: &str) -> ApiError {
    routes::refuse(format!("{what} are switched off for learnings"))
}

/// Likes and saves: the second press takes it back.
async fn switch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, kind)): Path<(String, String, String)>,
    Json(input): Json<Do>,
) -> ApiResult<Json<Value>> {
    let (s, l, me) = start(&state, &headers, &org, &id, &input.visitor, DOES).await?;
    let records = &state.records;
    let kind = kind.as_str();
    if !matches!(kind, "like" | "save") {
        return Err(ApiError::not_found("No such action."));
    }
    if kind == "save" && !s.learning.save {
        return Err(off("Saves"));
    }
    let key = format!("{org}|{id}|{kind}|{me}");
    let was = reactions(records)
        .find_one_and_delete(doc! { "_id": &key })
        .await?;
    let on = was.is_none();
    if let Some(row) = was {
        unnote(
            records,
            &org,
            &id,
            kind,
            row.get_str("line").unwrap_or_default(),
        )
        .await?;
    } else if first(records, &key, &org, &id, kind, &me).await? {
        let line = note(records, &org, &id, kind, &me, &s, None).await?;
        reactions(records)
            .update_one(doc! { "_id": &key }, doc! { "$set": { "line": line } })
            .await?;
    }
    let fresh = live(records, &org, "learnings", &id).await.unwrap_or(l);
    let metric = rules::metric_of(kind).unwrap_or("likes");
    Ok(Json(
        json!({ "on": on, "count": count(&fresh.values, metric) }),
    ))
}

/// "Was this helpful?": yes, no, or neither again.
async fn rate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Do>,
) -> ApiResult<Json<Value>> {
    let (s, _, me) = start(&state, &headers, &org, &id, &input.visitor, DOES).await?;
    let records = &state.records;
    if !s.learning.rating {
        return Err(off("Ratings"));
    }
    let key = format!("{org}|{id}|rating|{me}");
    let kind_of = |yes: bool| if yes { "helpful" } else { "not-helpful" };
    if let Some(old) = reactions(records)
        .find_one_and_delete(doc! { "_id": &key })
        .await?
    {
        let was = kind_of(old.get_bool("helpful").unwrap_or(false));
        unnote(
            records,
            &org,
            &id,
            was,
            old.get_str("line").unwrap_or_default(),
        )
        .await?;
    }
    if let Some(yes) = input.helpful {
        let row = doc! { "_id": &key, "orgId": &org, "learning": &id, "kind": "rating", "who": &me, "helpful": yes };
        reactions(records).insert_one(row).await?;
        let line = note(records, &org, &id, kind_of(yes), &me, &s, None).await?;
        reactions(records)
            .update_one(doc! { "_id": &key }, doc! { "$set": { "line": line } })
            .await?;
    }
    let fresh = live(records, &org, "learnings", &id).await?;
    Ok(Json(
        json!({ "rating": input.helpful, "helpful": count(&fresh.values, "helpful"), "notHelpful": count(&fresh.values, "notHelpful") }),
    ))
}

/// The video was played: one play a day and one view ever for each visitor; `completed` says it was watched to the end.
async fn play(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Do>,
) -> ApiResult<StatusCode> {
    let (s, _, me) = start(&state, &headers, &org, &id, &input.visitor, DOES).await?;
    let done = input.completed == Some(true);
    played(&state.records, &org, &id, &me, None, &s, done).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Somebody played a video: one play a day and one view ever for each person (`who`); `done` says it was watched to the
/// end. `address` is the email of a person of the organization, none for a help page visitor.
pub async fn played(
    records: &Records,
    org: &str,
    id: &str,
    me: &str,
    address: Option<&str>,
    s: &Settings,
    done: bool,
) -> ApiResult<()> {
    let (shown, actor) = match address {
        Some(a) => (a.to_owned(), a),
        None => (viewer(me), VISITOR),
    };
    let day = rules::day_at(now_ms(), s.utc_offset_minutes);
    if first(
        records,
        &format!("{org}|{id}|play|{me}|{day}"),
        org,
        id,
        "play",
        me,
    )
    .await?
    {
        note_as(records, org, id, "play", &shown, actor, s, None).await?;
    }
    let viewed = format!("{org}|{id}|view|{me}");
    if first(records, &viewed, org, id, "view", me).await? {
        let line = note_as(
            records,
            org,
            id,
            "view",
            &shown,
            actor,
            s,
            Some(json!({ "completed": done })),
        )
        .await?;
        reactions(records)
            .update_one(
                doc! { "_id": &viewed },
                doc! { "$set": { "line": line, "completed": done } },
            )
            .await?;
    } else if done {
        let row = reactions(records)
            .find_one_and_update(
                doc! { "_id": &viewed, "completed": { "$ne": true } },
                doc! { "$set": { "completed": true } },
            )
            .await?;
        if let Some(line) = row.and_then(|r| r.get_str("line").ok().map(str::to_owned)) {
            let at = live(records, org, "learning-activity", &line).await?;
            routes::save(
                records,
                org,
                "learning-activity",
                &at,
                routes::obj(json!({ "completed": true })),
                actor,
            )
            .await?;
        }
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Stopped {
    visitor: String,
    position_sec: f64,
    done: Option<bool>,
}

/// The visitor stopped at a second: kept, so that the video starts there next time. A video watched to nine tenths counts as
/// finished.
async fn remember(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Stopped>,
) -> ApiResult<Json<Value>> {
    let (_, l, me) = start(&state, &headers, &org, &id, &input.visitor, DOES).await?;
    if !input.position_sec.is_finite() || input.position_sec < 0.0 {
        return Err(field_error("positionSec", "Use the second you are at"));
    }
    let records = &state.records;
    let before = progress::get(records, &org, &me, &id).await?;
    let length = count(&l.values, "durationSec");
    let now = progress::moved(before.as_ref(), input.position_sec, input.done, length);
    progress::put(records, &org, &me, &id, &now).await?;
    Ok(Json(json!({ "progress": now.json(length) })))
}

/// The visitor shared the video; counted once for each visitor and day.
async fn share(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Do>,
) -> ApiResult<Json<Value>> {
    let (s, _, me) = start(&state, &headers, &org, &id, &input.visitor, DOES).await?;
    if !s.learning.share {
        return Err(off("Shares"));
    }
    let day = rules::day_at(now_ms(), s.utc_offset_minutes);
    if first(
        &state.records,
        &format!("{org}|{id}|share|{me}|{day}"),
        &org,
        &id,
        "share",
        &me,
    )
    .await?
    {
        note(&state.records, &org, &id, "share", &me, &s, None).await?;
    }
    Ok(Json(
        json!({ "path": format!("/help/{}?tab=learnings&learning={id}&ref=share", urlencode(&org)) }),
    ))
}

fn comment_line(r: &RecordView, mine: &str) -> Value {
    let v = &r.values;
    json!({
        "id": r.id, "author": text(v, "author").unwrap_or_else(|| "Visitor".into()), "text": text(v, "comment"),
        "at": r.created_at, "mine": text(v, "viewer").as_deref() == Some(mine),
    })
}

pub async fn comments_of(
    records: &Records,
    org: &str,
    learning: &str,
) -> ApiResult<Vec<RecordView>> {
    let mut matching = Map::new();
    matching.insert("learning".into(), json!(learning));
    matching.insert("kind".into(), json!("comment"));
    let mut all = records.all(org, "learning-activity", &matching).await?;
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    all.truncate(100);
    Ok(all)
}

async fn comments(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(ask): Query<Ask>,
) -> ApiResult<Json<Value>> {
    let s = help::offered(&state, &headers, &org, "learnings", "help-learnings", READS).await?;
    published(&state.records, &org, &id).await?;
    if !s.learning.comments {
        return Err(off("Comments"));
    }
    let mine = who(&org, &ask.visitor)
        .map(|w| viewer(&w))
        .unwrap_or_default();
    let all = comments_of(&state.records, &org, &id).await?;
    Ok(Json(
        json!({ "items": all.iter().map(|c| comment_line(c, &mine)).collect::<Vec<_>>() }),
    ))
}

async fn comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Do>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (s, _, me) = start(&state, &headers, &org, &id, &input.visitor, COMMENTS).await?;
    rules::check_activity("comment", &input.text, &s.learning)
        .map_err(|m| field_error("text", m))?;
    let name = input.name.trim();
    if name.chars().count() > 60 {
        return Err(field_error("name", "Use at most 60 characters"));
    }
    let name = if name.is_empty() { "Visitor" } else { name };
    let made = note(
        &state.records,
        &org,
        &id,
        "comment",
        &me,
        &s,
        Some(json!({ "comment": input.text.trim(), "author": name })),
    )
    .await?;
    let line = live(&state.records, &org, "learning-activity", &made).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "comment": comment_line(&line, &viewer(&me)) })),
    ))
}

async fn uncomment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, line)): Path<(String, String, String)>,
    Query(ask): Query<Ask>,
) -> ApiResult<StatusCode> {
    let (_, _, me) = start(&state, &headers, &org, &id, &ask.visitor, DOES).await?;
    let records = &state.records;
    let own = live(records, &org, "learning-activity", &line)
        .await
        .ok()
        .filter(|c| {
            text(&c.values, "learning").as_deref() == Some(id.as_str())
                && text(&c.values, "kind").as_deref() == Some("comment")
                && text(&c.values, "viewer").as_deref() == Some(viewer(&me).as_str())
        });
    let own = own.ok_or_else(|| ApiError::not_found("This comment is not here any more."))?;
    unnote(records, &org, &id, "comment", &own.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn media_start(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    id: &str,
) -> ApiResult<RecordView> {
    help::offered(
        state,
        headers,
        org,
        "learnings",
        "help-learnings-media",
        MEDIA,
    )
    .await?;
    published(&state.records, org, id).await
}

async fn video_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let l = media_start(&state, &headers, &org, &id).await?;
    let none = || ApiError::not_found("This video is not here any more.");
    let key = text(&l.values, "videoFile").ok_or_else(none)?;
    let meta = video::meta(&state.records, &org, &key)
        .await?
        .ok_or_else(none)?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    video::serve(&state.records, &meta, range, false).await
}

/// The video sent for one of the other languages of a learning.
async fn version_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, language)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let l = media_start(&state, &headers, &org, &id).await?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    video::serve_version(&state.records, &org, &l.values, &language, range, false).await
}

async fn thumbnail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let l = media_start(&state, &headers, &org, &id).await?;
    let none = || ApiError::not_found("There is no picture.");
    let file = thumbnail_of(&l).ok_or_else(none)?;
    let (meta, bytes) = files::bytes(&state.records.db, &org, &file)
        .await?
        .ok_or_else(none)?;
    if !meta.mime.starts_with("image/") {
        return Err(none());
    }
    let value = HeaderValue::from_str(&meta.mime).unwrap_or(HeaderValue::from_static("image/png"));
    let sealed = [
        (header::CONTENT_TYPE, value),
        (
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=300"),
        ),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
    ];
    Ok((sealed, bytes).into_response())
}

async fn subtitle_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, language)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    media_start(&state, &headers, &org, &id).await?;
    let vtt = subtitles::vtt_of(&state.records, &org, &id, &language).await?;
    let vtt = vtt.ok_or_else(|| ApiError::not_found("There are no subtitles in this language."))?;
    let sealed = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/vtt; charset=utf-8"),
        ),
        (
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=300"),
        ),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
    ];
    Ok((sealed, vtt).into_response())
}

pub fn public_router() -> Router<AppState> {
    let at = |rest: &str| format!("/public/o/{{org}}/support/learnings{rest}");
    Router::new()
        .route(&at(""), get(list))
        .route(&at("/{id}/video"), get(video_file))
        .route(&at("/{id}/video/{language}"), get(version_file))
        .route(&at("/{id}/thumbnail"), get(thumbnail))
        .route(&at("/{id}/subtitles/{language}"), get(subtitle_file))
        .route(&at("/{id}/comments"), get(comments).post(comment))
        .route(&at("/{id}/comments/{line}"), delete(uncomment))
        .route(&at("/{id}/rate"), post(rate))
        .route(&at("/{id}/play"), post(play))
        .route(&at("/{id}/progress"), post(remember))
        .route(&at("/{id}/share"), post(share))
        .route(&at("/{id}/{kind}"), post(switch))
}
