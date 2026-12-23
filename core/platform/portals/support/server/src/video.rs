//! A learning's video from a device. The browser says what it wants to send (`POST learnings/video`), sends it in pieces
//! (`POST learnings/video/:key/:n`, 200 KB each, the most a request holds) and ends it (`POST learnings/video/:key/done`).
//! Only then is the file looked at: its kind comes from its bytes, its length and picture size from the file itself (never
//! from what the browser says), and what the Settings rules do not allow is thrown away. A video nobody attached to a
//! learning is deleted within a day. The video is played from `GET learnings/:id/video` (and the public one of the help
//! page, `feed.rs`), which answers byte ranges so people can skip ahead.

use crate::probe::{self, Facts, Kind};
use crate::routes::{field_error, person, refuse};
use crate::rules::{LearningRules, now_ms, text};
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::Collection;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::seal;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};

const FILES: &str = "_learning_videos";
const PARTS: &str = "_learning_video_parts";
/// The most one piece holds (a request holds 256 KB).
pub const PART_BYTES: i64 = 200 * 1024;
/// How long an upload may take.
const OPEN_MS: i64 = 2 * 3_600_000;
/// How long a video waits for its learning.
const UNUSED_MS: i64 = 26 * 3_600_000;
/// The most one answer to a request for a range holds; the player asks for the rest.
const ANSWER_BYTES: i64 = 4 * 1024 * 1024;
/// A `moov` box larger than this is not read.
const MOOV_MAX: u64 = 32 * 1024 * 1024;
const MIB: i64 = 1024 * 1024;

fn files(records: &Records) -> Collection<Document> {
    records.db.collection(FILES)
}

fn parts(records: &Records) -> Collection<Document> {
    records.db.collection(PARTS)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let by_learning = doc! { "orgId": 1, "learning": 1 };
    crate::uploads::init_stored(
        records,
        FILES,
        by_learning,
        PARTS,
        doc! { "file": 1, "n": 1 },
    )
    .await
}

fn in_ms(ms: i64) -> DateTime {
    DateTime::from_millis(now_ms() + ms)
}

/// The extension of a file name, lower-cased.
fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default()
}

/// Whether a video of this kind, length, picture and size fits the Settings rules; the problems by field.
pub fn judge(
    name: &str,
    kind: Kind,
    facts: &Facts,
    bytes: i64,
    rules: &LearningRules,
) -> FieldErrors {
    let mut e = FieldErrors::new();
    let ext = extension(name);
    if !kind.extensions().contains(&ext.as_str()) || !rules.formats.contains(&ext) {
        e.insert(
            "video".into(),
            format!(
                "Video format not allowed (allowed: {})",
                rules.formats.join(", ")
            ),
        );
    }
    if bytes > rules.max_video_mb * MIB {
        e.insert(
            "video".into(),
            format!("Use a video of at most {} MB", rules.max_video_mb),
        );
    }
    if let Some(s) = facts.seconds {
        let secs = whole_seconds(s);
        if secs < rules.min_seconds {
            e.insert(
                "video".into(),
                format!(
                    "The video is too short (at least {} seconds)",
                    rules.min_seconds
                ),
            );
        } else if secs > rules.max_seconds {
            e.insert(
                "video".into(),
                format!(
                    "The video is too long (at most {} seconds)",
                    rules.max_seconds
                ),
            );
        }
    }
    if rules.vertical {
        match facts.size {
            Some((w, h)) if w >= h => {
                e.insert(
                    "video".into(),
                    "The video must be vertical (taller than it is wide)".into(),
                );
            }
            None => {
                e.insert(
                    "video".into(),
                    "The size of the picture could not be read".into(),
                );
            }
            Some(_) => {}
        }
    }
    e
}

/// A length in whole seconds, rounded up (a video of 0.4 seconds still runs).
#[allow(clippy::cast_possible_truncation)]
pub fn whole_seconds(s: f64) -> i64 {
    s.max(0.0).ceil() as i64
}

#[derive(Deserialize)]
struct Begin {
    name: String,
    size: i64,
}

async fn begin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Begin>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let rules = crate::routes::settings(records, &org).await?.learning;
    let name: String = input.name.trim().chars().take(200).collect();
    let ext = extension(&name);
    if !rules.formats.contains(&ext) {
        let allowed = rules.formats.join(", ");
        return Err(field_error(
            "video",
            format!("Video format not allowed (allowed: {allowed})"),
        ));
    }
    if input.size < 1 {
        return Err(field_error("video", "This file is empty."));
    }
    if input.size > rules.max_video_mb * MIB {
        return Err(field_error(
            "video",
            format!("Use a video of at most {} MB", rules.max_video_mb),
        ));
    }
    let key = seal::token(18);
    let row = doc! {
        "_id": &key, "orgId": &org, "by": &email, "name": &name, "size": input.size, "state": "open", "learning": null,
        "expireAt": in_ms(OPEN_MS),
    };
    files(records).insert_one(row).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "upload": key, "partBytes": PART_BYTES })),
    ))
}

fn over() -> ApiError {
    ApiError::not_found("This upload has ended. Add the video again.")
}

/// The upload `key` of `org` that `email` started and that is still being sent.
async fn open(records: &Records, org: &str, key: &str, email: &str) -> ApiResult<Document> {
    let which = doc! { "_id": key, "orgId": org, "by": email, "state": "open" };
    files(records).find_one(which).await?.ok_or_else(over)
}

async fn part(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key, n)): Path<(String, String, i64)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let row = open(records, &org, &key, &email).await?;
    let size = row.get_i64("size").unwrap_or(0);
    let room = (size - n.max(0).saturating_mul(PART_BYTES)).clamp(0, PART_BYTES);
    // Every piece is full but the last: that is how a range is found again.
    if n < 0 || i64::try_from(bytes.len()).ok() != Some(room) || room == 0 {
        return Err(refuse("This piece is not part of the video."));
    }
    let data = Binary {
        subtype: BinarySubtype::Generic,
        bytes: bytes.to_vec(),
    };
    parts(records)
        .replace_one(
            doc! { "_id": format!("{key}:{n}") },
            doc! { "file": &key, "orgId": &org, "n": n, "data": data, "expireAt": in_ms(OPEN_MS) },
        )
        .upsert(true)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `len` bytes of video `key` from `at`, or fewer at the end of the file.
pub async fn read(records: &Records, key: &str, at: u64, len: u64) -> ApiResult<Vec<u8>> {
    let part_bytes = u64::try_from(PART_BYTES).unwrap_or(1);
    if len == 0 {
        return Ok(Vec::new());
    }
    let (first, last) = (at / part_bytes, (at + len - 1) / part_bytes);
    let (first, last) = (
        i64::try_from(first).unwrap_or(0),
        i64::try_from(last).unwrap_or(0),
    );
    let mut rows = parts(records)
        .find(doc! { "file": key, "n": { "$gte": first, "$lte": last } })
        .sort(doc! { "n": 1 })
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        out.extend(
            rows.deserialize_current()?
                .get_binary_generic("data")
                .ok()
                .into_iter()
                .flatten(),
        );
    }
    let skip = usize::try_from(at - u64::try_from(first).unwrap_or(0) * part_bytes).unwrap_or(0);
    let end = skip
        .saturating_add(usize::try_from(len).unwrap_or(usize::MAX))
        .min(out.len());
    Ok(out.get(skip..end).map(<[u8]>::to_vec).unwrap_or_default())
}

/// The kind, length and picture size of a stored file.
async fn probe_of(records: &Records, key: &str, size: u64) -> ApiResult<Option<(Kind, Facts)>> {
    let head = read(records, key, 0, 16).await?;
    let Some(kind) = probe::kind_of(&head) else {
        return Ok(None);
    };
    if kind == Kind::Webm {
        let start = read(records, key, 0, size.min(1 << 20)).await?;
        return Ok(Some((kind, probe::webm_facts(&start))));
    }
    let mut at = 0;
    while at < size {
        let Some((header, whole, name)) = probe::box_head(&read(records, key, at, 16).await?)
        else {
            break;
        };
        let whole = whole.unwrap_or(size - at);
        if &name == b"moov" && whole > header && whole - header <= MOOV_MAX {
            let inside = read(records, key, at + header, whole - header).await?;
            return Ok(Some((kind, probe::moov_facts(&inside))));
        }
        if whole <= header {
            break;
        }
        at += whole;
    }
    Ok(Some((kind, Facts::default())))
}

/// A video that cannot be kept goes, and the person is told why.
async fn throw_away(records: &Records, key: &str, why: &str) -> ApiResult<Json<Value>> {
    discard(records, key).await;
    Err(field_error("video", why))
}

/// All pieces are sent: the video is looked at and kept, once.
async fn done(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let row = open(records, &org, &key, &email).await?;
    let (size, name) = (
        row.get_i64("size").unwrap_or(0),
        row.get_str("name").unwrap_or("video"),
    );
    let expected = (size + PART_BYTES - 1) / PART_BYTES;
    let sent = i64::try_from(
        parts(records)
            .count_documents(doc! { "file": &key })
            .await?,
    )
    .unwrap_or(0);
    if sent != expected {
        return throw_away(
            records,
            &key,
            "The video did not arrive completely. Add it again.",
        )
        .await;
    }
    let rules = crate::routes::settings(records, &org).await?.learning;
    let Some((kind, facts)) = probe_of(records, &key, u64::try_from(size).unwrap_or(0)).await?
    else {
        return throw_away(
            records,
            &key,
            "This is not a video the portal can play. Use MP4, MOV or WebM.",
        )
        .await;
    };
    let problems = judge(name, kind, &facts, size, &rules);
    if let Some(why) = problems.get("video") {
        return throw_away(records, &key, why).await;
    }
    let seconds = facts.seconds.map(whole_seconds);
    let (w, h) = facts.size.unzip();
    let set = doc! { "state": "kept", "mime": kind.mime(), "seconds": seconds, "width": w.map(i64::from), "height": h.map(i64::from), "expireAt": in_ms(UNUSED_MS) };
    files(records)
        .update_one(doc! { "_id": &key }, doc! { "$set": set })
        .await?;
    parts(records)
        .update_many(
            doc! { "file": &key },
            doc! { "$set": { "expireAt": in_ms(UNUSED_MS) } },
        )
        .await?;
    Ok(Json(json!({
        "video": { "id": key, "name": name, "mime": kind.mime(), "size": size },
        "durationSec": seconds, "width": w, "height": h, "vertical": facts.size.map(|(w, h)| h > w),
    })))
}

/// Throws a video away, pieces and all.
pub async fn discard(records: &Records, key: &str) {
    let gone = async {
        parts(records).delete_many(doc! { "file": key }).await?;
        files(records).delete_one(doc! { "_id": key }).await
    };
    // A video that stays is one nobody can reach; it is not worth failing the person's save.
    let _: Result<_, mongodb::error::Error> = gone.await;
}

/// What a stored, kept video of `org` is.
pub async fn meta(records: &Records, org: &str, key: &str) -> ApiResult<Option<Document>> {
    let which = doc! { "_id": key, "orgId": org, "state": "kept" };
    Ok(files(records).find_one(which).await?)
}

/// The learning a video belongs to from now on: it no longer expires.
pub async fn attach(records: &Records, key: &str, learning: &str) -> ApiResult<()> {
    let set = doc! { "$set": { "learning": learning }, "$unset": { "expireAt": "" } };
    files(records).update_one(doc! { "_id": key }, set).await?;
    parts(records)
        .update_many(doc! { "file": key }, doc! { "$unset": { "expireAt": "" } })
        .await?;
    Ok(())
}

/// What the learning holds of its video, as record values.
pub fn values(meta: &Document) -> Value {
    json!({
        "videoFile": meta.get_str("_id").ok(), "videoMime": meta.get_str("mime").ok(),
        "videoWidth": meta.get_i64("width").ok(), "videoHeight": meta.get_i64("height").ok(),
        "videoBytes": meta.get_i64("size").ok(),
    })
}

/// A byte range as a request names it: `bytes=0-99`, `bytes=100-`, `bytes=-50`.
fn range_of(header: &str, size: i64) -> Option<(i64, i64)> {
    let (from, to) = header.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.trim(), to.trim()) {
        ("", n) => (size - n.parse::<i64>().ok()?.min(size), size - 1),
        (a, "") => (a.parse().ok()?, size - 1),
        (a, b) => (a.parse().ok()?, b.parse::<i64>().ok()?.min(size - 1)),
    };
    (0 <= from && from <= to && from < size).then_some((from, to))
}

/// Video `key` as an answer to a request for all of it or a range of it.
pub async fn serve(
    records: &Records,
    meta: &Document,
    asked: Option<&str>,
    private: bool,
) -> ApiResult<Response> {
    let key = meta.get_str("_id").unwrap_or_default();
    let size = meta.get_i64("size").unwrap_or(0);
    let which = match asked {
        Some(h) => range_of(h, size).ok_or_else(|| {
            ApiError::new(
                StatusCode::RANGE_NOT_SATISFIABLE,
                "That part of the video does not exist.",
            )
        })?,
        None => (0, size - 1),
    };
    let to = which.1.min(which.0 + ANSWER_BYTES - 1);
    let bytes = read(
        records,
        key,
        u64::try_from(which.0).unwrap_or(0),
        u64::try_from(to - which.0 + 1).unwrap_or(0),
    )
    .await?;
    let value = |v: &str| HeaderValue::from_str(v).unwrap_or(HeaderValue::from_static("video/mp4"));
    let mut res = Response::new(Body::from(bytes));
    let partial = asked.is_some() || to < size - 1;
    *res.status_mut() = if partial {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        value(meta.get_str("mime").unwrap_or("video/mp4")),
    );
    h.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from(u64::try_from(to - which.0 + 1).unwrap_or(0)),
    );
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if partial {
        h.insert(
            header::CONTENT_RANGE,
            value(&format!("bytes {}-{to}/{size}", which.0)),
        );
    }
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if private {
            "private, max-age=300"
        } else {
            "public, max-age=300"
        }),
    );
    Ok(res)
}

/// The video sent for the version of a learning in `language` (`versions.rs`).
pub async fn serve_version(
    records: &Records,
    org: &str,
    values: &serde_json::Map<String, Value>,
    language: &str,
    range: Option<&str>,
    private: bool,
) -> ApiResult<Response> {
    let none = || ApiError::not_found("There is no video in this language.");
    let key = crate::versions::file_of(values, language).ok_or_else(none)?;
    let meta = meta(records, org, &key).await?.ok_or_else(none)?;
    serve(records, &meta, range, private).await
}

/// The video of one of the other languages, for members.
async fn play_version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, language)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    person(&state, &headers, &org).await?;
    let learning = crate::routes::live(&state.records, &org, "learnings", &id).await?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    serve_version(
        &state.records,
        &org,
        &learning.values,
        &language,
        range,
        true,
    )
    .await
}

/// The stored video of a learning, for people who may see the learning's page (a member of the organization).
async fn play(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    person(&state, &headers, &org).await?;
    let records = &state.records;
    let learning = crate::routes::live(records, &org, "learnings", &id).await?;
    let none = || ApiError::not_found("This learning has no uploaded video.");
    let key = text(&learning.values, "videoFile").ok_or_else(none)?;
    let meta = meta(records, &org, &key).await?.ok_or_else(none)?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    serve(records, &meta, range, true).await
}

pub fn router() -> Router<AppState> {
    let at = |step: &str| format!("/o/{{org}}/support/learnings{step}");
    Router::new()
        .route(&at("/video"), post(begin))
        .route(&at("/video/{key}/done"), post(done))
        .route(&at("/video/{key}/{n}"), post(part))
        .route(&at("/{id}/video"), get(play))
        .route(&at("/{id}/video/{language}"), get(play_version))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> LearningRules {
        crate::rules::Settings::from_values(None).learning
    }

    #[test]
    fn the_rules_judge_a_video() {
        let facts = |s: f64, w: u32, h: u32| Facts {
            seconds: Some(s),
            size: Some((w, h)),
        };
        let r = rules();
        assert!(judge("a.mp4", Kind::Mp4, &facts(30.0, 720, 1280), MIB, &r).is_empty());
        assert!(judge("a.mp4", Kind::Mp4, &Facts::default(), MIB, &r).is_empty());
        let bad = |name: &str, kind, facts: &Facts, bytes, r: &LearningRules| {
            judge(name, kind, facts, bytes, r)["video"].clone()
        };
        assert!(bad("a.mov", Kind::Mp4, &facts(1.0, 1, 2), 1, &r).starts_with("Video format"));
        assert!(bad("a.avi", Kind::Mp4, &facts(1.0, 1, 2), 1, &r).starts_with("Video format"));
        assert_eq!(
            bad("a.mp4", Kind::Mp4, &facts(1.0, 1, 2), 101 * MIB, &r),
            "Use a video of at most 100 MB"
        );
        assert_eq!(
            bad("a.mp4", Kind::Mp4, &facts(901.0, 1, 2), 1, &r),
            "The video is too long (at most 900 seconds)"
        );
        let strict = LearningRules {
            min_seconds: 5,
            vertical: true,
            ..r
        };
        assert_eq!(
            bad("a.mp4", Kind::Mp4, &facts(3.2, 1, 2), 1, &strict),
            "The video is too short (at least 5 seconds)"
        );
        assert!(
            bad("a.mp4", Kind::Mp4, &facts(9.0, 1280, 720), 1, &strict)
                .starts_with("The video must be vertical")
        );
        assert!(
            bad(
                "a.mp4",
                Kind::Mp4,
                &Facts {
                    seconds: None,
                    size: None
                },
                1,
                &strict
            )
            .starts_with("The size")
        );
        assert_eq!(whole_seconds(0.4), 1);
        assert_eq!(whole_seconds(-3.0), 0);
        assert_eq!(extension("My.Clip.MP4"), "mp4");
        assert_eq!(extension("clip"), "");
    }

    #[test]
    fn byte_ranges_are_read_as_players_ask_them() {
        assert_eq!(range_of("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(range_of("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(range_of("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(range_of("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(range_of("bytes=1000-", 1000), None);
        assert_eq!(range_of("bytes=5-2", 1000), None);
        assert_eq!(range_of("items=0-1", 1000), None);
        assert_eq!(range_of("bytes=a-b", 1000), None);
    }
}
