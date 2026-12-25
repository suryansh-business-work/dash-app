//! Files of team chat: photos, videos, documents and voice notes. The bytes are kept with `portal_engine::blobs`, never
//! with the files of records, so the address every member of the organization may open does not serve them: a file is
//! read only by the people who read its conversation, and before it is sent only by who added it.
//!
//! A row of `_chat_files` says which conversation and message a file belongs to. A message that is taken back, and a
//! file nobody sent for a day, take their bytes with them. A forwarded file is a row of its own over the same bytes.

use crate::chat::{self, Gather, Me, coll};
use crate::routes::one;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Database, IndexModel};
use portal_engine::blobs;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::{content_disposition, sniff};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::seal::token;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

pub const FILES: &str = "_chat_files";
/// What the bytes are kept as in the blobs.
pub const KIND: &str = "chat";
/// At most this many files in one message.
pub const MOST: usize = 10;
/// The longest voice note, and the most steps of its waveform.
const MOST_SECONDS: f64 = 300.0;
const MOST_PEAKS: usize = 100;
/// A file nobody sent is removed after a day.
const UNSENT_MS: i64 = 24 * 3_600_000;

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    blobs::ensure_indexes(&records.db).await?;
    coll(&records.db, FILES)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "message": 1 })
                .build(),
            IndexModel::builder().keys(doc! { "blob": 1 }).build(),
            IndexModel::builder().keys(doc! { "at": 1 }).build(),
        ])
        .await
        .map(|_| ())
}

/// What a voice note says of itself when it is sent: how long it is, and how loud it is along the way (0 to 100), for
/// the waveform. A file with `seconds` is a voice note.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub seconds: Option<f64>,
    pub peaks: String,
}

impl Voice {
    fn doc(&self) -> ApiResult<Option<Document>> {
        self.within(MOST_SECONDS)
    }

    /// How long and how loud, when it is not longer than `most` seconds.
    pub fn within(&self, most: f64) -> ApiResult<Option<Document>> {
        let Some(seconds) = self.seconds else {
            return Ok(None);
        };
        if !(seconds > 0.0 && seconds <= most) {
            let why = format!(
                "A recording here lasts at most {:.0} minutes.",
                (most / 60.0).floor()
            );
            return Err(one("file", &why));
        }
        let peaks: Vec<i64> = self
            .peaks
            .split(',')
            .filter_map(|p| p.trim().parse::<i64>().ok())
            .map(|p| p.clamp(0, 100))
            .take(MOST_PEAKS)
            .collect();
        Ok(Some(doc! { "seconds": seconds, "peaks": peaks }))
    }
}

/// The type of a recording a browser made: WebM (Chrome, Edge), Ogg (Firefox) or MP4 (Safari).
pub fn sound_of(b: &[u8]) -> Option<&'static str> {
    if sniff(b, "") == Some("video/webm") {
        return Some("audio/webm");
    }
    if b.starts_with(b"OggS") {
        return Some("audio/ogg");
    }
    (b.get(4..8) == Some(b"ftyp")).then_some("audio/mp4")
}

/// A file as a message shows it.
pub fn file_json(f: &Document) -> Value {
    let text = |k: &str| f.get_str(k).unwrap_or_default();
    json!({
        "id": text("_id"), "name": text("name"), "mime": text("mime"), "size": f.get_i64("size").unwrap_or(0),
        "voice": f.get_document("voice").ok().map(|v| json!({ "seconds": v.get_f64("seconds").unwrap_or(0.0),
            "peaks": v.get_array("peaks").map(|p| p.iter().filter_map(Bson::as_i64).collect::<Vec<_>>()).unwrap_or_default() })),
    })
}

/// Keeps a file for a conversation `me` may write in. It belongs to no message until one is sent with it.
pub async fn add(
    records: &Records,
    org: &str,
    me: &Me,
    thread: &str,
    name: &str,
    bytes: &[u8],
    voice: &Voice,
) -> ApiResult<Value> {
    let db = &records.db;
    let t = chat::thread(db, org, thread, &me.email).await?;
    chat::still_open(&t)?;
    if bytes.is_empty() {
        return Err(one("file", "This file is empty."));
    }
    if bytes.len() > blobs::MAX_BYTES {
        return Err(one("file", "Use a file of at most 25 MB."));
    }
    let voice = voice.doc()?;
    let mime = if voice.is_some() {
        sound_of(bytes).ok_or_else(|| one("file", "This is not a voice recording."))?
    } else {
        sniff(bytes, name).ok_or_else(|| {
            one(
                "file",
                "This type of file is not allowed. Use a photo, a video, a PDF, an office document or a text file.",
            )
        })?
    };
    let kept = blobs::put(db, org, KIND, name, mime, bytes, &me.email).await?;
    let mut row = doc! { "_id": token(12), "blob": &kept.id, "orgId": org, "thread": thread, "message": Bson::Null, "by": &me.email,
    "name": &kept.name, "mime": mime, "size": i64::try_from(kept.size).unwrap_or(i64::MAX), "at": DateTime::now() };
    if let Some(voice) = voice {
        row.insert("voice", voice);
    }
    coll(db, FILES).insert_one(&row).await?;
    Ok(file_json(&row))
}

/// The files `me` added to this conversation and did not send yet, in the order of `ids`.
pub async fn unsent(
    db: &Database,
    org: &str,
    me: &Me,
    thread: &str,
    ids: &[String],
) -> ApiResult<Vec<Document>> {
    if ids.len() > MOST {
        return Err(one("files", &format!("Send at most {MOST} files at once.")));
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mine = doc! { "_id": { "$in": ids }, "orgId": org, "thread": thread, "by": &me.email, "message": Bson::Null };
    let mut rows = coll(db, FILES).find(mine).await?.gather().await?;
    if rows.len() != ids.len() {
        return Err(one("files", "One of the files is gone. Add it again."));
    }
    rows.sort_by_key(|r| ids.iter().position(|i| r.get_str("_id") == Ok(i.as_str())));
    Ok(rows)
}

/// Says which message these files went with.
pub async fn sent(db: &Database, rows: &[Document], message: &str) -> ApiResult<()> {
    let ids: Vec<&str> = rows.iter().filter_map(|r| r.get_str("_id").ok()).collect();
    coll(db, FILES)
        .update_many(
            doc! { "_id": { "$in": ids } },
            doc! { "$set": { "message": message } },
        )
        .await?;
    Ok(())
}

/// The files of message `m` once more, for the conversation it is forwarded to: new rows over the same bytes.
pub async fn again(
    db: &Database,
    org: &str,
    me: &Me,
    thread: &str,
    m: &Document,
) -> ApiResult<Vec<Document>> {
    let message = m.get_str("_id").unwrap_or_default();
    let of = doc! { "orgId": org, "message": message };
    let mut rows = coll(db, FILES).find(of).await?.gather().await?;
    // In the order the message shows them.
    let shown = m.get_array("files").cloned().unwrap_or_default();
    rows.sort_by_key(|r| {
        shown.iter().position(|f| {
            f.as_document()
                .is_some_and(|f| f.get_str("_id") == r.get_str("_id"))
        })
    });
    for r in &mut rows {
        r.extend(doc! { "_id": token(12), "thread": thread, "message": Bson::Null, "by": &me.email, "at": DateTime::now() });
        coll(db, FILES).insert_one(&*r).await?;
    }
    Ok(rows)
}

/// Removes file rows, and the bytes no other row uses.
async fn drop_rows(db: &Database, which: Document) -> ApiResult<u64> {
    let rows = coll(db, FILES).find(which).await?.gather().await?;
    for r in &rows {
        let text = |k: &str| r.get_str(k).unwrap_or_default();
        coll(db, FILES)
            .delete_one(doc! { "_id": text("_id") })
            .await?;
        let blob = text("blob");
        if coll(db, FILES)
            .find_one(doc! { "blob": blob })
            .await?
            .is_none()
        {
            blobs::remove(db, text("orgId"), blob).await?;
        }
    }
    Ok(rows.len() as u64)
}

/// A message was taken back: its files go too.
pub async fn taken_back(db: &Database, org: &str, message: &str) -> ApiResult<()> {
    drop_rows(db, doc! { "orgId": org, "message": message })
        .await
        .map(|_| ())
}

/// Removes the files added before `before` that nobody sent.
pub async fn sweep(records: &Records, before: DateTime) -> ApiResult<u64> {
    drop_rows(
        &records.db,
        doc! { "message": Bson::Null, "at": { "$lt": before } },
    )
    .await
}

pub fn schedule() -> Schedule {
    Schedule::every(
        "admin.chat-files",
        Duration::from_secs(3600),
        |records| async move {
            let day_ago = DateTime::from_millis(DateTime::now().timestamp_millis() - UNSENT_MS);
            sweep(&records, day_ago)
                .await
                .map(|_| ())
                .map_err(|e| e.message)
        },
    )
}

/// One file `me` may read: of a conversation they read, and sent, unless they added it themselves.
async fn readable(db: &Database, org: &str, me: &Me, id: &str) -> ApiResult<Document> {
    let gone = || ApiError::not_found("This file is gone, or it is not yours.");
    let f = coll(db, FILES)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(gone)?;
    let text = |k: &str| f.get_str(k).unwrap_or_default();
    if f.get_str("message").is_err() && text("by") != me.email {
        return Err(gone());
    }
    chat::thread(db, org, text("thread"), &me.email)
        .await
        .map_err(|_| gone())?;
    Ok(f)
}

/// The bytes as an answer: photos, PDFs, sound and video open in the browser, everything else is saved.
fn answer(b: &blobs::Blob, bytes: Vec<u8>, headers: &HeaderMap) -> Response {
    let mut res = blobs::respond(b, bytes, headers);
    let h = res.headers_mut();
    if !b.mime.starts_with("audio/") && !b.mime.starts_with("video/") {
        let named = content_disposition(&b.mime, &b.name);
        h.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&named).unwrap_or(HeaderValue::from_static("attachment")),
        );
    }
    if b.mime == "application/pdf" {
        // The browser's own PDF viewer does not open in a sandbox.
        let csp = "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; object-src 'self'";
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(csp),
        );
    }
    res
}

type OrgId = Path<(String, String)>;

async fn upload(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Query(voice): Query<Voice>,
    mut parts: Multipart,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let me = chat::me(&s, &h, &org).await?;
    let bad = |e: axum::extract::multipart::MultipartError| ApiError::bad_request(e.body_text());
    while let Some(part) = parts.next_field().await.map_err(bad)? {
        if part.name() != Some("file") {
            continue;
        }
        let name = part.file_name().unwrap_or("file").to_owned();
        let bytes = part.bytes().await.map_err(bad)?;
        let kept = add(&s.records, &org, &me, &id, &name, &bytes, &voice).await?;
        return Ok((StatusCode::CREATED, Json(kept)));
    }
    Err(ApiError::bad_request("Send the file in a part named file."))
}

async fn read(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Response> {
    let me = chat::me(&s, &h, &org).await?;
    let f = readable(&s.records.db, &org, &me, &id).await?;
    let (b, bytes) = blobs::read(&s.records.db, &org, f.get_str("blob").unwrap_or_default())
        .await?
        .ok_or_else(|| ApiError::not_found("This file is gone."))?;
    Ok(answer(&b, bytes, &h))
}

/// `me` takes off a file they added and did not send.
async fn take_off(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    let mine = doc! { "_id": &id, "orgId": &org, "by": &me.email, "message": Bson::Null };
    if drop_rows(&s.records.db, mine).await? == 0 {
        return Err(ApiError::not_found("This file is gone, or it was sent."));
    }
    Ok(Json(json!({ "removed": id })))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/admin/chat/files/{id}", get(read).delete(take_off))
}

/// The upload route apart: it takes bodies larger than JSON.
pub fn uploads() -> Router<AppState> {
    Router::new().route("/o/{org}/admin/chat/threads/{id}/files", post(upload))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn a_recording_is_known_by_its_bytes() {
        assert_eq!(
            sound_of(b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm"),
            Some("audio/webm")
        );
        assert_eq!(sound_of(b"OggS\0\x02"), Some("audio/ogg"));
        assert_eq!(sound_of(b"\0\0\0\x18ftypiso5"), Some("audio/mp4"));
        assert_eq!(sound_of(b"%PDF-1.7"), None);
    }

    #[test]
    fn the_waveform_is_kept_within_bounds() {
        let v = |seconds: Option<f64>, peaks: &str| Voice {
            seconds,
            peaks: peaks.into(),
        };
        assert!(v(None, "1").doc().unwrap().is_none());
        assert!(v(Some(0.0), "").doc().is_err());
        assert!(v(Some(300.5), "").doc().is_err());
        assert!(v(Some(f64::NAN), "").doc().is_err());
        let kept = v(Some(2.5), "5, 250,-3,x").doc().unwrap().unwrap();
        assert_eq!(
            kept,
            doc! { "seconds": 2.5, "peaks": [5_i64, 100_i64, 0_i64] }
        );
        let many = vec!["7"; 500].join(",");
        let kept = v(Some(1.0), &many).doc().unwrap().unwrap();
        assert_eq!(kept.get_array("peaks").unwrap().len(), MOST_PEAKS);
    }
}
