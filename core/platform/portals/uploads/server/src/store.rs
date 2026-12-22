//! Where things are kept: `files` (one row per file), `file_chunks` (the bytes of the library's files, in parts of
//! [`PART`] bytes), `file_history`, `folders`, `upload_sessions` and `upload_links`; and what other portals hear
//! about the library's files (`uploads.files.*`).
//!
//! The library keeps its own bytes instead of using the engine's file store: the engine serves a stored file to any
//! member who has its id and removes files no record holds, while files here are private, versioned and counted.

use crate::model::{FileRow, LIBRARY, iso};
use axum::body::Bytes;
use futures::{Stream, StreamExt, TryStreamExt};
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The size of every part but the last. One part fits the engine's limit on a request's body (256 KB).
pub const PART: usize = 240 * 1024;

const CHUNKS: &str = "file_chunks";
const HISTORY: &str = "file_history";

pub fn files(db: &Database) -> Collection<FileRow> {
    db.collection("files")
}

pub fn coll(db: &Database, name: &str) -> Collection<Document> {
    db.collection(name)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let index = |keys: Document| IndexModel::builder().keys(keys).build();
    files(db)
        .create_indexes([
            index(doc! { "org": 1, "deletedAt": 1, "createdAt": -1 }),
            index(doc! { "org": 1, "portal": 1, "folder": 1 }),
            index(doc! { "org": 1, "sha256": 1 }),
            index(doc! { "org": 1, "size": 1 }),
            index(doc! { "deletedAt": 1 }),
            index(doc! { "blob": 1 }),
            index(doc! { "versions.blob": 1 }),
            IndexModel::builder()
                .keys(doc! { "publicKey": 1 })
                .options(
                    IndexOptions::builder()
                        .unique(true)
                        .partial_filter_expression(doc! { "publicKey": { "$type": "string" } })
                        .build(),
                )
                .build(),
        ])
        .await?;
    coll(db, CHUNKS)
        .create_index(index(doc! { "blob": 1, "n": 1 }))
        .await?;
    coll(db, HISTORY)
        .create_index(index(doc! { "org": 1, "file": 1, "at": -1 }))
        .await?;
    coll(db, crate::folders::FOLDERS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "parent": 1, "key": 1 })
                .options(IndexOptions::builder().unique(true).build())
                .build(),
        )
        .await?;
    coll(db, crate::upload::SESSIONS)
        .create_indexes([
            index(doc! { "createdAt": 1 }),
            index(doc! { "org": 1, "status": 1 }),
        ])
        .await?;
    coll(db, crate::organizer::RUNS)
        .create_index(index(doc! { "org": 1, "startedAt": -1 }))
        .await?;
    coll(db, crate::organizer::MOVES)
        .create_index(index(doc! { "org": 1, "run": 1, "status": 1 }))
        .await?;
    coll(db, crate::share::LINKS)
        .create_index(index(doc! { "org": 1, "createdAt": -1 }))
        .await?;
    Ok(())
}

// Bytes

fn part_doc(blob: &str, n: i64, bytes: &[u8]) -> Document {
    doc! {
        "_id": format!("{blob}:{n}"), "blob": blob, "n": n,
        "data": Binary { subtype: BinarySubtype::Generic, bytes: bytes.to_vec() },
    }
}

/// Stores part `n` of a blob; sending the same part again replaces it.
pub async fn put_part(db: &Database, blob: &str, n: i64, bytes: &[u8]) -> ApiResult<()> {
    coll(db, CHUNKS)
        .replace_one(
            doc! { "_id": format!("{blob}:{n}") },
            part_doc(blob, n, bytes),
        )
        .upsert(true)
        .await?;
    Ok(())
}

pub async fn parts_stored(db: &Database, blob: &str) -> ApiResult<u64> {
    Ok(coll(db, CHUNKS)
        .count_documents(doc! { "blob": blob })
        .await?)
}

/// Which parts of a blob are here.
pub async fn part_numbers(db: &Database, blob: &str) -> ApiResult<Vec<i64>> {
    let rows: Vec<Document> = coll(db, CHUNKS)
        .find(doc! { "blob": blob })
        .projection(doc! { "n": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().filter_map(|d| d.get_i64("n").ok()).collect())
}

pub async fn drop_blobs(db: &Database, blobs: &[String]) -> ApiResult<()> {
    if !blobs.is_empty() {
        coll(db, CHUNKS)
            .delete_many(doc! { "blob": { "$in": blobs } })
            .await?;
    }
    Ok(())
}

#[allow(clippy::cast_possible_wrap)]
const PART_I: i64 = PART as i64;

/// The bytes `from..=to` of a blob, part by part.
pub async fn read(
    db: &Database,
    blob: &str,
    from: i64,
    to: i64,
) -> ApiResult<impl Stream<Item = Result<Bytes, std::io::Error>> + Send + use<>> {
    let (first, last) = (from / PART_I, to / PART_I);
    let rows = coll(db, CHUNKS)
        .find(doc! { "blob": blob, "n": { "$gte": first, "$lte": last } })
        .sort(doc! { "n": 1 })
        .batch_size(8)
        .await?;
    let mut want = first;
    Ok(rows.map(move |row| {
        let row = row.map_err(std::io::Error::other)?;
        let n = row.get_i64("n").unwrap_or(-1);
        let data = row
            .get_binary_generic("data")
            .map_err(std::io::Error::other)?;
        if n != want {
            return Err(std::io::Error::other("a part of the file is missing"));
        }
        want += 1;
        let start = usize::try_from((from - n * PART_I).max(0)).unwrap_or(0);
        let end = usize::try_from(to - n * PART_I + 1)
            .unwrap_or(0)
            .min(data.len());
        Ok(Bytes::copy_from_slice(data.get(start..end).unwrap_or(&[])))
    }))
}

/// A whole range in memory, for looking at the first or last bytes.
pub async fn read_all(db: &Database, blob: &str, from: i64, to: i64) -> ApiResult<Vec<u8>> {
    let mut out = Vec::new();
    let mut parts = Box::pin(read(db, blob, from, to).await?);
    while let Some(part) = parts.try_next().await.map_err(|e| ApiError::internal(&e))? {
        out.extend_from_slice(&part);
    }
    Ok(out)
}

/// The fingerprint of a blob, read part by part: two files with the same one are the same file.
pub async fn fingerprint(db: &Database, blob: &str, size: i64) -> ApiResult<String> {
    let mut hash = Sha256::new();
    let mut parts = Box::pin(read(db, blob, 0, size - 1).await?);
    while let Some(part) = parts.try_next().await.map_err(|e| ApiError::internal(&e))? {
        hash.update(&part);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// History

/// What happened to a file, by whom and why.
#[derive(Debug, Clone, Default)]
pub struct Entry<'a> {
    pub action: &'a str,
    pub by: &'a str,
    pub detail: Option<String>,
    pub reason: Option<String>,
    /// When, if not now (an event that arrived later).
    pub at: Option<DateTime>,
}

impl<'a> Entry<'a> {
    pub fn new(action: &'a str, by: &'a str) -> Self {
        Self {
            action,
            by,
            ..Self::default()
        }
    }

    pub fn detail(mut self, text: impl Into<String>) -> Self {
        self.detail = Some(text.into());
        self
    }

    pub fn reason(mut self, why: Option<&str>) -> Self {
        self.reason = why.map(str::to_owned);
        self
    }
}

pub async fn note(db: &Database, org: &str, file: &str, e: Entry<'_>) -> ApiResult<()> {
    coll(db, HISTORY)
        .insert_one(doc! {
            "_id": new_id(), "org": org, "file": file, "action": e.action, "by": e.by,
            "at": e.at.unwrap_or_else(DateTime::now), "detail": e.detail, "reason": e.reason,
        })
        .await?;
    Ok(())
}

/// [`note`], unless the same person did the same to this file in the last day.
pub async fn note_daily(db: &Database, org: &str, file: &str, e: Entry<'_>) -> ApiResult<()> {
    let day_ago = DateTime::from_millis(DateTime::now().timestamp_millis() - 86_400_000);
    let same = doc! { "org": org, "file": file, "action": e.action, "by": e.by, "at": { "$gte": day_ago } };
    if coll(db, HISTORY).find_one(same).await?.is_none() {
        note(db, org, file, e).await?;
    }
    Ok(())
}

/// What happened to a file, newest first (the last 200 things).
pub async fn history(db: &Database, org: &str, file: &str) -> ApiResult<Vec<Value>> {
    let rows: Vec<Document> = coll(db, HISTORY)
        .find(doc! { "org": org, "file": file })
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| {
            let text = |k| d.get_str(k).ok();
            json!({
                "action": text("action"), "by": text("by"), "detail": text("detail"), "reason": text("reason"),
                "at": d.get_datetime("at").ok().copied().and_then(iso),
            })
        })
        .collect())
}

pub async fn forget_history(db: &Database, org: &str, files: &[String]) -> ApiResult<()> {
    coll(db, HISTORY)
        .delete_many(doc! { "org": org, "file": { "$in": files } })
        .await?;
    Ok(())
}

// Events

/// Where a file of the library opens, behind this portal's own sign-in.
pub fn content_url(org: &str, id: &str) -> String {
    format!(
        "{}/api/o/{org}/library/files/{id}/content",
        portal_url(LIBRARY)
    )
}

/// Tells the other portals about a file of the library: `created`, `updated` or `deleted`. Nobody hears about a
/// private file, except that it is gone when it becomes private. The change itself is saved: a word that cannot be
/// queued is only logged.
pub async fn tell(
    records: &Records,
    action: &str,
    f: &FileRow,
    actor: &str,
    changed: &[&str],
    reason: Option<&str>,
) {
    let private = f.visibility == "private";
    if !records.events || (private && !changed.contains(&"visibility")) {
        return;
    }
    let name = if private { "Private file" } else { &f.name };
    let url = (!private).then(|| content_url(&f.org, &f.id));
    let ev = Envelope::new(
        &format!("{LIBRARY}.files.{action}"),
        LIBRARY,
        &f.org,
        actor,
        0,
        json!({ "id": f.id, "title": name, "changed": changed, "source": null, "reason": reason, "values": {
            "name": name, "mime": f.mime, "size": f.size, "width": f.width, "height": f.height,
            "module": null, "field": null, "record": null, "uploadedBy": f.owner, "url": url,
            "visibility": f.visibility,
        } }),
    );
    match coll(&records.db, OUTBOX).insert_one(ev.outbox_doc()).await {
        Ok(_) => records.outbox_ready.notify_one(),
        Err(e) => tracing::warn!(error = %e, file = %f.id, "telling about a file failed"),
    }
}
