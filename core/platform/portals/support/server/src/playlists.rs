//! Playlists: ordered groups of learnings (`learning-playlists`). A learning is in one playlist at most, and its
//! order inside it is its `sortOrder`. Playlists are made, changed, deleted and ordered through the routes here, which
//! keep their rules; the page of the editors and the MCP tools use the same functions. Whenever the audience, area,
//! playlist, chapters or status of a learning changes, `support.learning-audience.updated` tells the other portals,
//! so a player in another portal can show the learning to the right people.

use crate::audience::{self, Placed};
use crate::routes::{self, check, field_error, live, obj, person, refuse, remove, save};
use crate::rules::{number, text};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::Document;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// The event other portals listen to.
pub const AUDIENCE_EVENT: &str = "support.learning-audience.updated";
/// The most learnings one playlist holds.
pub const MOST_VIDEOS: usize = 200;
const LONGEST_TITLE: usize = 80;
const LONGEST_NOTE: usize = 300;

/// What a form or tool says about a playlist; what it leaves out stays as it is.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct PlaylistInput {
    /// The name people see, at most 80 characters.
    pub title: String,
    /// A line about it, at most 300 characters.
    pub description: Option<String>,
    /// A value of the Learning areas list; empty for none.
    pub area: Option<String>,
    /// Where it comes among the playlists, 0 to 9999.
    pub sort_order: Option<f64>,
    /// false hides it from the Learning console.
    pub active: Option<bool>,
    /// The version you read, so that somebody else's change is not lost.
    pub version: Option<i64>,
}

fn areas_of(records: &Records, org: &str) -> Vec<String> {
    records
        .choices(org, "learnings", "area")
        .into_iter()
        .map(|(v, _)| v)
        .collect()
}

pub async fn all_playlists(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = records.all(org, "learning-playlists", &Map::new()).await?;
    all.sort_by(|a, b| {
        let order = |p: &RecordView| number(&p.values, "sortOrder").unwrap_or(0.0);
        order(a)
            .total_cmp(&order(b))
            .then_with(|| title_of(a).to_lowercase().cmp(&title_of(b).to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(all)
}

pub fn title_of(r: &RecordView) -> String {
    text(&r.values, "title").unwrap_or_default()
}

/// The learnings in order: by their order, then newest first.
pub fn in_order(list: &mut [RecordView]) {
    list.sort_by(|a, b| {
        let order = |l: &RecordView| number(&l.values, "sortOrder").unwrap_or(0.0);
        order(a)
            .total_cmp(&order(b))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn whole_length(l: &RecordView) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    {
        number(&l.values, "durationSec").map_or(0, |n| n as i64)
    }
}

fn video_line(l: &RecordView) -> Value {
    json!({
        "id": l.id, "title": text(&l.values, "title"), "status": text(&l.values, "status"),
        "durationSec": whole_length(l),
    })
}

/// What the playlists page shows: every playlist with its learnings in order, and the learnings in none.
pub async fn overview(records: &Records, org: &str) -> ApiResult<Value> {
    let lists = all_playlists(records, org).await?;
    let mut videos = records.all(org, "learnings", &Map::new()).await?;
    in_order(&mut videos);
    let labels: std::collections::HashMap<String, String> = records
        .choices(org, "learnings", "area")
        .into_iter()
        .collect();
    let items: Vec<Value> = lists
        .iter()
        .map(|p| {
            let area = text(&p.values, "area").unwrap_or_default();
            json!({
                "id": p.id, "version": p.version, "title": title_of(p), "description": text(&p.values, "description"),
                "area": area, "areaLabel": labels.get(&area), "active": crate::rules::flag(&p.values, "active") != Some(false),
                "sortOrder": number(&p.values, "sortOrder").unwrap_or(0.0),
                "videos": videos.iter().filter(|l| text(&l.values, "playlist").as_deref() == Some(p.id.as_str())).map(video_line).collect::<Vec<_>>(),
            })
        })
        .collect();
    let unplaced: Vec<Value> = videos
        .iter()
        .filter(|l| {
            let at = text(&l.values, "playlist").unwrap_or_default();
            !lists.iter().any(|p| p.id == at)
        })
        .map(video_line)
        .collect();
    Ok(json!({ "items": items, "unplaced": unplaced }))
}

fn problems(input: &PlaylistInput, areas: &[String]) -> FieldErrors {
    let mut e = FieldErrors::new();
    let title = input.title.trim();
    if title.is_empty() {
        e.insert("title".into(), "Give the playlist a name".into());
    } else if title.chars().count() > LONGEST_TITLE {
        e.insert(
            "title".into(),
            format!("Use at most {LONGEST_TITLE} characters"),
        );
    }
    if input
        .description
        .as_deref()
        .is_some_and(|d| d.trim().chars().count() > LONGEST_NOTE)
    {
        e.insert(
            "description".into(),
            format!("Use at most {LONGEST_NOTE} characters"),
        );
    }
    if let Some(a) = input.area.as_deref().map(str::trim)
        && !a.is_empty()
        && !areas.iter().any(|x| x == a)
    {
        e.insert("area".into(), "Pick an area from the list".into());
    }
    if let Some(o) = input.sort_order
        && (o.fract() != 0.0 || !(0.0..=9999.0).contains(&o))
    {
        e.insert(
            "sortOrder".into(),
            "Use a whole number from 0 to 9999".into(),
        );
    }
    e
}

/// Makes a playlist (`id` None) or changes one.
pub async fn save_playlist(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &PlaylistInput,
    by: &str,
) -> ApiResult<RecordView> {
    let mut e = problems(input, &areas_of(records, org));
    let others = all_playlists(records, org).await?;
    let title = input.title.trim().to_lowercase();
    if !title.is_empty()
        && others
            .iter()
            .any(|p| Some(p.id.as_str()) != id && title_of(p).to_lowercase() == title)
    {
        e.insert(
            "title".into(),
            "A playlist with this name is there already".into(),
        );
    }
    check(e)?;
    let current = match id {
        Some(id) => Some(live(records, org, "learning-playlists", id).await?),
        None => None,
    };
    if let (Some(c), Some(v)) = (&current, input.version)
        && c.version != v
    {
        return Err(ApiError::conflict(c.json()));
    }
    let mut set = obj(json!({ "title": input.title.trim() }));
    if let Some(d) = &input.description {
        set.insert("description".into(), json!(d.trim()));
    }
    if let Some(a) = &input.area {
        let a = a.trim();
        set.insert(
            "area".into(),
            if a.is_empty() { Value::Null } else { json!(a) },
        );
    }
    if let Some(o) = input.sort_order {
        set.insert("sortOrder".into(), json!(o));
    }
    if let Some(a) = input.active {
        set.insert("active".into(), json!(a));
    }
    match current {
        Some(c) => save(records, org, "learning-playlists", &c, set, by).await,
        None => {
            set.entry("sortOrder").or_insert(json!(0));
            set.entry("active").or_insert(json!(true));
            routes::create(records, org, "learning-playlists", set, by).await
        }
    }
}

/// Deletes a playlist nobody is in.
pub async fn delete_playlist(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<()> {
    live(records, org, "learning-playlists", id).await?;
    let mut of = Map::new();
    of.insert("playlist".into(), json!(id));
    match records.all(org, "learnings", &of).await?.len() {
        0 => remove(records, org, "learning-playlists", id, by).await,
        1 => Err(refuse("1 learning is in this playlist. Take it out first.")),
        n => Err(refuse(format!(
            "{n} learnings are in this playlist. Take them out first."
        ))),
    }
}

/// Puts these learnings, in this order, in the playlist; learnings that were in it and are not named leave it.
pub async fn order(
    records: &Records,
    org: &str,
    playlist: &str,
    ids: &[String],
    by: &str,
) -> ApiResult<Value> {
    live(records, org, "learning-playlists", playlist).await?;
    if ids.len() > MOST_VIDEOS {
        return Err(field_error(
            "ids",
            format!("A playlist holds at most {MOST_VIDEOS} learnings"),
        ));
    }
    for (i, id) in ids.iter().enumerate() {
        if ids[..i].contains(id) {
            return Err(field_error("ids", "A learning is named twice"));
        }
    }
    let mut chosen = Vec::new();
    for id in ids {
        let found = live(records, org, "learnings", id).await;
        chosen.push(found.map_err(|_| field_error("ids", "A learning is not there any more"))?);
    }
    let mut of = Map::new();
    of.insert("playlist".into(), json!(playlist));
    let leaving: Vec<RecordView> = records
        .all(org, "learnings", &of)
        .await?
        .into_iter()
        .filter(|l| !ids.contains(&l.id))
        .collect();
    for (at, l) in chosen.iter().enumerate() {
        let same = text(&l.values, "playlist").as_deref() == Some(playlist)
            && number(&l.values, "sortOrder") == Some(f64::from(u32::try_from(at).unwrap_or(0)));
        if !same {
            let set = obj(json!({ "playlist": playlist, "sortOrder": at }));
            let saved = save(records, org, "learnings", l, set, by).await?;
            announce(records, org, &saved, false, by).await?;
        }
    }
    for l in &leaving {
        let saved = save(
            records,
            org,
            "learnings",
            l,
            obj(json!({ "playlist": null })),
            by,
        )
        .await?;
        announce(records, org, &saved, false, by).await?;
    }
    overview(records, org).await
}

/// Tells the other portals who may watch a learning and where it stands (`removed`: it is gone).
pub async fn announce(
    records: &Records,
    org: &str,
    l: &RecordView,
    removed: bool,
    by: &str,
) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let v = &l.values;
    let placed = Placed::of(v);
    let playlist = if placed.playlist.is_empty() {
        None
    } else {
        records
            .get(org, "learning-playlists", &placed.playlist)
            .await?
            .filter(|p| p.deleted_at.is_none())
            .map(|p| title_of(&p))
    };
    let link = if text(v, "videoFile").is_some() {
        None
    } else {
        text(v, "videoUrl")
    };
    let data = json!({
        "id": l.id, "title": text(v, "title"),
        "values": {
            "audience": placed.audience,
            "audienceEmails": if placed.audience == "chosen" { json!(placed.emails) } else { Value::Null },
            "audienceRoles": if placed.audience == "chosen" { json!(placed.roles) } else { Value::Null },
            "area": text(v, "area"), "playlist": text(v, "playlist"), "playlistTitle": playlist,
            "status": if removed { json!("removed") } else { json!(text(v, "status")) },
            "topic": text(v, "topic"), "language": text(v, "language"),
            "durationSec": whole_length(l), "videoUrl": link,
            "chapters": audience::chapters_public(v),
        },
    });
    let ev = Envelope::new(AUDIENCE_EVENT, "support", org, by, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// The audience, area and playlist a learning is saved with: what it holds now with what an edit changes, checked.
/// `current` is none for a new learning.
pub async fn place(
    records: &Records,
    org: &str,
    current: Option<&Map<String, Value>>,
    asked: &audience::Placement,
) -> ApiResult<(Map<String, Value>, FieldErrors)> {
    let empty = Map::new();
    let placed = Placed::of(current.unwrap_or(&empty)).with(asked);
    let mut e = placed.check(&areas_of(records, org));
    if !placed.playlist.is_empty() {
        let found = records
            .get(org, "learning-playlists", &placed.playlist)
            .await?;
        if found.is_none_or(|p| p.deleted_at.is_some()) {
            e.insert("playlist".into(), "Pick a playlist from the list".into());
        }
    }
    Ok((placed.values(), e))
}

/// The chapters a learning is saved with, checked against the video's length (0 when not known).
pub fn chapters(list: &[audience::Chapter], length: Option<f64>) -> (Value, FieldErrors) {
    (
        audience::chapters_stored(list),
        audience::check_chapters(list, length.unwrap_or(0.0)),
    )
}

// ---------- routes ----------

async fn list_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    Ok(Json(overview(&state.records, &org).await?))
}

async fn create_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<PlaylistInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let made = save_playlist(&state.records, &org, None, &input, &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "playlist": made.json() })),
    ))
}

async fn update_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<PlaylistInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = save_playlist(&state.records, &org, Some(&id), &input, &email).await?;
    Ok(Json(json!({ "playlist": saved.json() })))
}

async fn delete_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let (email, _) = person(&state, &headers, &org).await?;
    delete_playlist(&state.records, &org, &id, &email).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OrderInput {
    ids: Vec<String>,
}

async fn order_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<OrderInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    Ok(Json(
        order(&state.records, &org, &id, &input.ids, &email).await?,
    ))
}

pub fn router() -> Router<AppState> {
    let at = |rest: &str| format!("/o/{{org}}/support/playlists{rest}");
    Router::new()
        .route(&at(""), get(list_route).post(create_route))
        .route(&at("/{id}"), put(update_route).delete(delete_route))
        .route(&at("/{id}/order"), post(order_route))
}
