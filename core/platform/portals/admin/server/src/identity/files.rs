//! The files of identity documents, sealed piece by piece as they arrive: no other collection, portal or event ever
//! holds them. A file nobody attached to a document is gone after an hour.

use super::{FILES, PARTS, coll};
use crate::routes::one;
use mongodb::IndexModel;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::{clean_name, sniff};
use portal_engine::records::Records;
use portal_engine::seal::{Sealer, token};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// A request of the API may hold 256 KB.
const PART: i64 = 192 * 1024;
const MAX_MB: i64 = 10;
const WAITS_MS: i64 = 60 * 60 * 1000;
/// Files of one person that wait to be attached.
const WAITING: u64 = 20;

/// A file a document holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Held {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
}

#[derive(Debug, Deserialize)]
pub struct New {
    name: String,
    size: i64,
}

pub fn unique(keys: Document) -> IndexModel {
    let once = IndexOptions::builder().unique(true).build();
    IndexModel::builder().keys(keys).options(once).build()
}

pub fn expiring() -> IndexModel {
    let at_once = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let at = doc! { "expireAt": 1 };
    IndexModel::builder().keys(at).options(at_once).build()
}

fn soon() -> DateTime {
    DateTime::from_millis(DateTime::now().timestamp_millis() + WAITS_MS)
}

fn gone() -> ApiError {
    one("files", "A file is no longer there. Add it again.")
}

pub async fn begin(records: &Records, org: &str, by: &str, new: &New) -> ApiResult<Value> {
    if new.size < 1 {
        return Err(one("files", "This file is empty."));
    }
    if new.size > MAX_MB * 1024 * 1024 {
        return Err(one("files", &format!("Use a file of at most {MAX_MB} MB.")));
    }
    let rows = coll(records, FILES);
    let waiting = doc! { "orgId": org, "by": by, "expireAt": { "$gt": DateTime::now() } };
    if rows.count_documents(waiting).await? >= WAITING {
        return Err(one(
            "files",
            "Many of your files wait already. Try again in an hour.",
        ));
    }
    let id = token(18);
    let row = doc! { "_id": &id, "orgId": org, "by": by, "name": clean_name(&new.name), "size": new.size, "mime": "", "expireAt": soon() };
    rows.insert_one(row).await?;
    Ok(json!({ "id": id, "partBytes": PART }))
}

fn place(file: &str, n: i64) -> String {
    format!("identity|{file}|{n}")
}

fn failed(e: &str) -> ApiError {
    ApiError::internal(&format!("identity file: {e}"))
}

/// One piece, counted from 0. The first one tells what the file is.
pub async fn part(
    records: &Records,
    sealer: &Sealer,
    (org, by): (&str, &str),
    (file, n): (&str, i64),
    bytes: &[u8],
) -> ApiResult<()> {
    let rows = coll(records, FILES);
    let open = doc! { "_id": file, "orgId": org, "by": by, "expireAt": { "$gt": DateTime::now() } };
    let row = rows.find_one(open.clone()).await?.ok_or_else(gone)?;
    let size = row.get_i64("size").unwrap_or_default();
    let room = (size - n.clamp(0, size) * PART).clamp(0, PART);
    let len = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    if n < 0 || len != room || len == 0 {
        return Err(one("files", "This piece is not part of the file."));
    }
    if n == 0 {
        let mime = sniff(bytes, row.get_str("name").unwrap_or_default());
        let mime = mime.filter(|m| m.starts_with("image/") || *m == "application/pdf");
        let mime = mime.ok_or_else(|| one("files", "Use a picture or a PDF."))?;
        rows.update_one(open, doc! { "$set": { "mime": mime } })
            .await?;
    }
    let sealed = sealer
        .seal_bytes(bytes, &place(file, n))
        .map_err(|e| failed(&e))?;
    let data = Binary {
        subtype: BinarySubtype::Generic,
        bytes: sealed,
    };
    let kept = doc! { "file": file, "n": n, "len": len, "sealed": data, "expireAt": soon() };
    coll(records, PARTS)
        .replace_one(doc! { "_id": format!("{file}:{n}") }, kept)
        .upsert(true)
        .await?;
    Ok(())
}

/// Keeps these files of `by` for a document, if they arrived whole.
pub async fn attach(
    records: &Records,
    org: &str,
    by: &str,
    ids: &[String],
) -> ApiResult<Vec<Held>> {
    let mut out: Vec<Held> = Vec::new();
    for id in ids {
        let open =
            doc! { "_id": id, "orgId": org, "by": by, "expireAt": { "$gt": DateTime::now() } };
        let row = coll(records, FILES)
            .find_one(open)
            .await?
            .ok_or_else(gone)?;
        let mut parts = coll(records, PARTS)
            .find(doc! { "file": id })
            .projection(doc! { "len": 1 })
            .await?;
        let mut there = 0;
        while parts.advance().await? {
            there += parts
                .deserialize_current()?
                .get_i64("len")
                .unwrap_or_default();
        }
        let size = row.get_i64("size").unwrap_or_default();
        if there != size {
            return Err(one(
                "files",
                "A file did not arrive completely. Add it again.",
            ));
        }
        let word = |k: &str| row.get_str(k).unwrap_or_default().to_owned();
        out.push(Held {
            id: id.clone(),
            name: word("name"),
            mime: word("mime"),
            size,
        });
    }
    until(records, &out, None).await?;
    Ok(out)
}

/// Keeps files for good, or lets them go at `at`.
async fn until(records: &Records, files: &[Held], at: Option<DateTime>) -> ApiResult<()> {
    let ids: Vec<&str> = files.iter().map(|f| f.id.as_str()).collect();
    let change = at.map_or_else(
        || doc! { "$unset": { "expireAt": "" } },
        |at| doc! { "$set": { "expireAt": at } },
    );
    for (name, key) in [(PARTS, "file"), (FILES, "_id")] {
        let theirs = doc! { key: { "$in": &ids } };
        coll(records, name)
            .update_many(theirs, change.clone())
            .await?;
    }
    Ok(())
}

/// A document was not saved after all: its files wait again.
pub async fn release(records: &Records, files: &[Held]) -> ApiResult<()> {
    until(records, files, Some(soon())).await
}

pub async fn erase(records: &Records, files: &[Held]) -> ApiResult<()> {
    let ids: Vec<&str> = files.iter().map(|f| f.id.as_str()).collect();
    for (name, key) in [(PARTS, "file"), (FILES, "_id")] {
        coll(records, name)
            .delete_many(doc! { key: { "$in": &ids } })
            .await?;
    }
    Ok(())
}

/// The whole file, opened.
pub async fn read(records: &Records, sealer: &Sealer, file: &str) -> ApiResult<Vec<u8>> {
    let mut parts = coll(records, PARTS)
        .find(doc! { "file": file })
        .sort(doc! { "n": 1 })
        .await?;
    let mut out = Vec::new();
    while parts.advance().await? {
        let d = parts.deserialize_current()?;
        let sealed = d
            .get_binary_generic("sealed")
            .map_err(|e| failed(&e.to_string()))?;
        let n = d.get_i64("n").unwrap_or_default();
        out.extend(
            sealer
                .open_bytes(sealed, &place(file, n))
                .map_err(|e| failed(&e))?,
        );
    }
    Ok(out)
}
