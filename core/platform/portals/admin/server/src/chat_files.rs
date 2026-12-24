//! Files of team chat: photos, videos, documents and voice notes. The bytes are kept with `portal_engine::blobs`, never
//! with the files of records, so the address every member of the organization may open does not serve them: a file is
//! read only by the people who read its conversation, and before it is sent only by who added it.
//!
//! A row of `_chat_files` says which conversation and message a file belongs to. A message that is taken back, and a
//! file nobody sent for a day, take their bytes with them. A forwarded file is a row of its own over the same bytes.

use crate::chat::{self, Gather, Me, coll};
use crate::routes::one;
use axum::extract::{Multipart, Path, State};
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
use serde_json::{Value, json};
use std::time::Duration;

pub const FILES: &str = "_chat_files";
/// What the bytes are kept as in the blobs.
pub const KIND: &str = "chat";
/// At most this many files in one message.
pub const MOST: usize = 10;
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

/// A file as a message shows it.
pub fn file_json(f: &Document) -> Value {
    let text = |k: &str| f.get_str(k).unwrap_or_default();
    json!({
        "id": text("_id"), "name": text("name"), "mime": text("mime"), "size": f.get_i64("size").unwrap_or(0),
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
    let mime = sniff(bytes, name).ok_or_else(|| {
        one(
            "file",
            "This type of file is not allowed. Use a photo, a video, a PDF, an office document or a text file.",
        )
    })?;
    let kept = blobs::put(db, org, KIND, name, mime, bytes, &me.email).await?;
    let row = doc! { "_id": token(12), "blob": &kept.id, "orgId": org, "thread": thread, "message": Bson::Null, "by": &me.email,
    "name": &kept.name, "mime": mime, "size": i64::try_from(kept.size).unwrap_or(i64::MAX), "at": DateTime::now() };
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
        let kept = add(&s.records, &org, &me, &id, &name, &bytes).await?;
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
