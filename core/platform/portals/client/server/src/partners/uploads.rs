//! Files of people who are no members. A request body holds at most 256 KB, so a file comes in pieces:
//! `POST files?name=&size=` with the first piece answers `{ upload, next }`, `POST files?upload=&at=<next>` adds the
//! others, and the last one answers the stored file `{ id, name, mime, size }`. A file nobody puts on a request is
//! removed within a day, and only who sent it can put it on one.

use super::{MINUTE, coll, now};
use crate::store::{field_error, refuse};
use axum::body::Bytes;
use futures::TryStreamExt;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde::Deserialize;
use serde_json::{Value, json};

pub const PARTS: &str = "_partner_parts";
pub const MAX_MB: i64 = 10;
const MAX: i64 = MAX_MB * 1024 * 1024;
pub const MAX_FILES: usize = 5;
/// How many files one person may be sending at once.
const OPEN: u64 = 5;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Piece {
    pub name: String,
    pub size: i64,
    pub upload: String,
    pub at: i64,
}

fn part(upload: &str, at: i64, bytes: &Bytes) -> Document {
    let data = Binary {
        subtype: BinarySubtype::Generic,
        bytes: bytes.to_vec(),
    };
    doc! {
        "_id": format!("{upload}:{at}"), "upload": upload, "at": at, "data": data,
        "until": DateTime::from_millis(now() + 60 * MINUTE),
    }
}

async fn begin(records: &Records, org: &str, by: &str, p: &Piece) -> ApiResult<(String, i64)> {
    if !(1..=MAX).contains(&p.size) {
        let m = format!("Use a file of at most {MAX_MB} MB that is not empty.");
        return Err(field_error("files", m));
    }
    let mine = doc! { "orgId": org, "by": by, "until": { "$gt": DateTime::now() } };
    if coll(records, PARTS).count_documents(mine).await? >= OPEN {
        return Err(refuse(
            "Some of your files are still on their way. Wait a little.",
        ));
    }
    let id = token(18);
    let head = doc! {
        "_id": &id, "orgId": org, "by": by, "name": files::clean_name(&p.name), "size": p.size, "got": 0_i64,
        "until": DateTime::from_millis(now() + 60 * MINUTE),
    };
    coll(records, PARTS).insert_one(head).await?;
    Ok((id, p.size))
}

/// Takes one piece of a file that `by` sends.
pub async fn take(
    records: &Records,
    org: &str,
    by: &str,
    p: &Piece,
    bytes: Bytes,
) -> ApiResult<Value> {
    let parts = coll(records, PARTS);
    let len = i64::try_from(bytes.len()).unwrap_or(MAX);
    let (id, at, size) = if p.upload.is_empty() {
        let (id, size) = begin(records, org, by, p).await?;
        (id, 0, size)
    } else {
        let mine = doc! { "_id": &p.upload, "orgId": org, "by": by };
        let head = parts.find_one(mine).await?;
        let head = head.ok_or_else(|| ApiError::not_found("Add the file again."))?;
        (p.upload.clone(), p.at, head.get_i64("size").unwrap_or(0))
    };
    if len == 0 || at + len > size {
        return Err(ApiError::bad_request("This piece is not part of the file."));
    }
    // Each piece counts once and in its turn, so two requests never add up to more than the file.
    let turn = doc! { "_id": &id, "got": at };
    let moved = parts.update_one(turn, doc! { "$set": { "got": at + len } });
    if moved.await?.matched_count == 0 {
        return Err(ApiError::bad_request("This piece is not the next one."));
    }
    parts.insert_one(part(&id, at, &bytes)).await?;
    if at + len < size {
        return Ok(json!({ "upload": id, "next": at + len }));
    }
    finish(records, org, by, &id).await
}

async fn finish(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<Value> {
    let parts = coll(records, PARTS);
    let head = parts.find_one_and_delete(doc! { "_id": id }).await?;
    let mine = doc! { "upload": id };
    let pieces = parts.find(mine.clone()).sort(doc! { "at": 1 });
    let pieces: Vec<Document> = pieces.await?.try_collect().await?;
    parts.delete_many(mine).await?;
    let mut bytes = Vec::new();
    for p in &pieces {
        let data = p.get_binary_generic("data").map(Vec::as_slice);
        bytes.extend_from_slice(data.unwrap_or_default());
    }
    let name = head.and_then(|h| h.get_str("name").ok().map(str::to_owned));
    let name = name.unwrap_or_else(|| "file".to_owned());
    let field = records.module(super::cases::MODULE)?.field("files");
    let mime = files::sniff(&bytes, &name).filter(|m| field.is_some_and(|f| f.accepts(m)));
    let mime = mime.ok_or_else(|| {
        let m = "This type of file is not allowed. Use an image, a PDF or an office document.";
        field_error("files", m)
    })?;
    // Not `save`: other portals never hear of these files.
    let saved = files::store(&records.db, org, by, &name, mime, &bytes).await?;
    Ok(saved.json())
}

/// Each of the files `ids` as a record keeps it; none when it is gone, or `by` did not send it to this organization.
pub async fn sent_by(
    records: &Records,
    org: &str,
    by: &str,
    ids: &[String],
) -> ApiResult<Vec<Option<Value>>> {
    let found = files::lookup(&records.db, org, ids).await?;
    let mine = doc! { "_id": { "$in": ids }, "metadata.orgId": org, "metadata.uploadedBy": by };
    let kept = coll(records, &format!("{}.files", files::BUCKET));
    let sent = kept.distinct("_id", mine).await?;
    let of = |id: &String| {
        let yes = sent.iter().any(|s| s.as_str() == Some(id));
        found.get(id).filter(|_| yes).map(files::FileMeta::json)
    };
    Ok(ids.iter().map(of).collect())
}

/// The files `ids`, all of them `by`'s own.
pub async fn own(records: &Records, org: &str, by: &str, ids: &[String]) -> ApiResult<Vec<Value>> {
    if ids.len() > MAX_FILES {
        let m = format!("Add at most {MAX_FILES} files.");
        return Err(field_error("files", m));
    }
    let all = sent_by(records, org, by, ids).await?;
    let all: Option<Vec<Value>> = all.into_iter().collect();
    all.ok_or_else(|| field_error("files", "A file is no longer there. Add it again."))
}
