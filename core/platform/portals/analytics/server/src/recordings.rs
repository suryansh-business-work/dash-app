//! Screen recordings of the organization's own apps: an app that asked its user sends what the screen showed, one JPEG
//! frame at a time, with its ingestion key. Frames are taken only where owners switched recordings on and only when the
//! app says the person agreed (`consent=true`); a website's key is refused, because anyone can copy it from the page.
//! Frames are kept as the portal's own files (the engine's blobs) for the days the organization chose, then removed.
//! Watching a recording needs a reason, which goes to the audit trail.

use crate::intake;
use crate::period::{DAY_MS, iso};
use crate::routes::manager;
use crate::store::{self, coll};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::blobs;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const RECORDINGS: &str = "_recordings";
const FRAMES: &str = "_recording_frames";
const SETTINGS: &str = "_recording_settings";
/// One frame at most, and frames one recording keeps.
pub const MOST_BYTES: usize = 512 * 1024;
pub const MOST_FRAMES: i64 = 3000;
const PAGE: u64 = 50;
const KIND: &str = "recording-frame";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct RecordingSettings {
    pub on: bool,
    /// Days a recording is kept, 1 to 30.
    pub days: i64,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        Self { on: false, days: 7 }
    }
}

pub async fn settings(db: &Database, org: &str) -> ApiResult<RecordingSettings> {
    let found = coll(db, SETTINGS).find_one(doc! { "_id": org }).await?;
    Ok(found
        .and_then(|d| {
            d.get_str("v")
                .ok()
                .and_then(|v| serde_json::from_str(v).ok())
        })
        .unwrap_or_default())
}

pub async fn save_settings(
    records: &Records,
    org: &str,
    by: &str,
    s: RecordingSettings,
) -> ApiResult<RecordingSettings> {
    if !(1..=30).contains(&s.days) {
        let mut e = FieldErrors::new();
        e.insert("days".into(), "Keep recordings 1 to 30 days.".into());
        return Err(ApiError::invalid(e));
    }
    let v = serde_json::to_string(&s).unwrap_or_default();
    coll(&records.db, SETTINGS)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { "v": v, "by": by, "at": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    crate::audit::publish(
        records,
        org,
        by,
        "recording-settings.updated",
        (org, "Screen recordings"),
        json!(s),
    )
    .await;
    Ok(s)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    blobs::ensure_indexes(db).await?;
    coll(db, RECORDINGS)
        .create_indexes([
            store::index(doc! { "orgId": 1, "started": -1 }, false),
            store::index(doc! { "endsAt": 1 }, false),
        ])
        .await?;
    coll(db, FRAMES)
        .create_index(store::index(doc! { "recording": 1, "at": 1 }, false))
        .await
        .map(|_| ())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Frame {
    pub session: String,
    pub screen: String,
    pub platform: String,
    /// When the frame was shown, epoch milliseconds.
    pub at: i64,
    pub consent: bool,
}

fn image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// Keeps one frame; the answer says whether it was taken.
pub async fn take(
    db: &Database,
    (org, source): (&str, &str),
    f: &Frame,
    bytes: &[u8],
) -> ApiResult<Value> {
    let mut e = FieldErrors::new();
    let session: String = f.session.trim().chars().take(64).collect();
    if session.is_empty() {
        e.insert("session".into(), "Send the session the frame is of.".into());
    }
    if !image(bytes) || bytes.len() > MOST_BYTES {
        e.insert(
            "body".into(),
            format!("Send one JPEG picture of at most {} KB.", MOST_BYTES / 1024),
        );
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let set = settings(db, org).await?;
    if !f.consent || !set.on {
        let why = if set.on {
            "The person did not agree to be recorded."
        } else {
            "Recordings are off for this organization."
        };
        return Ok(json!({ "accepted": 0, "reason": why }));
    }
    let id = format!("{org}|{source}|{session}");
    let had = coll(db, RECORDINGS).find_one(doc! { "_id": &id }).await?;
    if had
        .as_ref()
        .is_some_and(|d| d.get_i64("frames").unwrap_or(0) >= MOST_FRAMES)
    {
        return Ok(json!({ "accepted": 0, "reason": "This recording is full." }));
    }
    let at = if f.at > 0 { f.at } else { store::now() };
    let blob = blobs::put(db, org, KIND, "frame.jpg", "image/jpeg", bytes, "recording").await?;
    let ends = DateTime::from_millis(store::now() + set.days * DAY_MS);
    let screen: String = f.screen.chars().take(120).collect();
    let platform: String = f.platform.chars().take(20).collect();
    coll(db, RECORDINGS)
        .update_one(
            doc! { "_id": &id },
            doc! {
                "$setOnInsert": { "orgId": org, "source": source, "session": &session, "platform": platform },
                "$min": { "started": DateTime::from_millis(at) },
                "$max": { "ended": DateTime::from_millis(at) },
                "$inc": { "frames": 1_i64, "bytes": bytes.len() as i64 },
                "$addToSet": { "screens": screen },
                "$set": { "endsAt": ends },
            },
        )
        .upsert(true)
        .await?;
    coll(db, FRAMES)
        .insert_one(doc! { "recording": &id, "orgId": org, "at": DateTime::from_millis(at), "blob": &blob.id })
        .await?;
    Ok(json!({ "accepted": 1 }))
}

async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(f): Query<Frame>,
    body: Bytes,
) -> ApiResult<Response> {
    let from = intake::source_of(&state, &headers).await?;
    let kind = from.values.get("kind").and_then(Value::as_str);
    if matches!(kind, Some("website" | "web-app")) {
        return Err(ApiError::forbidden(
            "Send screen recordings with the key of an app, not of a website.",
        ));
    }
    let said = take(&state.records.db, (&from.org, &from.source), &f, &body).await?;
    Ok((StatusCode::ACCEPTED, Json(said)).into_response())
}

/// Removes recordings and their frames: one, or every one whose days are over.
async fn drop_where(db: &Database, f: Document) -> mongodb::error::Result<u64> {
    let gone: Vec<Document> = coll(db, RECORDINGS).find(f).await?.try_collect().await?;
    for r in &gone {
        let (id, org) = (
            r.get_str("_id").unwrap_or_default(),
            r.get_str("orgId").unwrap_or_default(),
        );
        let frames: Vec<Document> = coll(db, FRAMES)
            .find(doc! { "recording": id })
            .await?
            .try_collect()
            .await?;
        for fr in &frames {
            blobs::remove(db, org, fr.get_str("blob").unwrap_or_default()).await?;
        }
        coll(db, FRAMES)
            .delete_many(doc! { "recording": id })
            .await?;
        coll(db, RECORDINGS).delete_one(doc! { "_id": id }).await?;
    }
    Ok(gone.len() as u64)
}

/// The hourly sweep: recordings whose days are over.
pub async fn sweep(db: &Database, now: i64) -> mongodb::error::Result<u64> {
    drop_where(db, doc! { "endsAt": { "$lt": DateTime::from_millis(now) } }).await
}

fn row(d: &Document) -> Value {
    let at = |k: &str| d.get_datetime(k).map(|t| t.timestamp_millis()).unwrap_or(0);
    let screens: Vec<&str> = d
        .get_array("screens")
        .map(|a| a.iter().filter_map(|p| p.as_str()).collect())
        .unwrap_or_default();
    json!({ "id": d.get_str("_id").unwrap_or_default(), "source": d.get_str("source").unwrap_or_default(),
        "platform": d.get_str("platform").unwrap_or_default(), "screens": screens, "frames": d.get_i64("frames").unwrap_or(0),
        "bytes": d.get_i64("bytes").unwrap_or(0), "started": iso(at("started")), "ended": iso(at("ended")),
        "durationMs": at("ended") - at("started") })
}

pub async fn list(db: &Database, org: &str, page: u64) -> ApiResult<Value> {
    let f = doc! { "orgId": org };
    let total = coll(db, RECORDINGS).count_documents(f.clone()).await?;
    let rows: Vec<Document> = coll(db, RECORDINGS)
        .find(f)
        .sort(doc! { "started": -1 })
        .skip(page.saturating_sub(1) * PAGE)
        .limit(PAGE as i64)
        .await?
        .try_collect()
        .await?;
    Ok(
        json!({ "total": total, "page": page.max(1), "pageSize": PAGE, "items": rows.iter().map(row).collect::<Vec<_>>(), "settings": settings(db, org).await? }),
    )
}

pub async fn watch(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    reason: &str,
) -> ApiResult<Value> {
    if reason.trim().chars().count() < 3 {
        let mut e = FieldErrors::new();
        e.insert(
            "reason".into(),
            "Say in a few words why you watch it.".into(),
        );
        return Err(ApiError::invalid(e));
    }
    let db = &records.db;
    let d = coll(db, RECORDINGS)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("This recording is gone."))?;
    let frames: Vec<Document> = coll(db, FRAMES)
        .find(doc! { "recording": id })
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let frames: Vec<Value> = frames
        .iter()
        .map(|f| json!({ "at": iso(f.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(0)), "file": f.get_str("blob").unwrap_or_default() }))
        .collect();
    crate::audit::publish(
        records,
        org,
        by,
        "recordings.watched",
        (id, "Screen recording"),
        json!({ "reason": reason.trim() }),
    )
    .await;
    Ok(json!({ "recording": row(&d), "frames": frames }))
}

pub async fn remove(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<Value> {
    if drop_where(&records.db, doc! { "_id": id, "orgId": org }).await? == 0 {
        return Err(ApiError::not_found("This recording is gone."));
    }
    crate::audit::publish(
        records,
        org,
        by,
        "recordings.deleted",
        (id, "Screen recording"),
        json!({}),
    )
    .await;
    Ok(json!({ "deleted": true }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Paged {
    page: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Why {
    reason: String,
}

const WHAT: &str = "watch screen recordings";

async fn listed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<Paged>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(list(&state.records.db, &org, p.page).await?))
}

async fn watched(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(why): Json<Why>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(
        watch(&state.records, &org, &user.email, &id, &why.reason).await?,
    ))
}

async fn frame(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    manager(&state, &headers, &org, WHAT).await?;
    let (b, bytes) = blobs::read(&state.records.db, &org, &file)
        .await?
        .filter(|(b, _)| b.kind == KIND)
        .ok_or_else(|| ApiError::not_found("This frame is gone."))?;
    Ok(blobs::respond(&b, bytes, &headers))
}

async fn removed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(remove(&state.records, &org, &user.email, &id).await?))
}

async fn read_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<RecordingSettings>> {
    manager(&state, &headers, &org, WHAT).await?;
    Ok(Json(settings(&state.records.db, &org).await?))
}

async fn write_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<RecordingSettings>,
) -> ApiResult<Json<RecordingSettings>> {
    let user = manager(&state, &headers, &org, "switch screen recordings").await?;
    Ok(Json(
        save_settings(&state.records, &org, &user.email, s).await?,
    ))
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/analytics/recordings/frames", post(receive))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/recordings", get(listed))
        .route(
            "/o/{org}/analytics/recordings/settings",
            get(read_settings).put(write_settings),
        )
        .route("/o/{org}/analytics/recordings/frames/{file}", get(frame))
        .route("/o/{org}/analytics/recordings/{id}", delete(removed))
        .route("/o/{org}/analytics/recordings/{id}/watch", post(watched))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_jpeg_pictures_are_frames() {
        assert!(image(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(!image(b"\x89PNG"));
        assert_eq!(
            RecordingSettings::default(),
            RecordingSettings { on: false, days: 7 }
        );
    }
}
