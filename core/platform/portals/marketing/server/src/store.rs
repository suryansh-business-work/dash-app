//! Typed documents of the portal's own collections, for what is not a record: competitors, website campaigns, seasonal
//! looks. Every read and write names the organization, and a change needs the revision it started from.

use crate::common::conflict;
use crate::util::{instant, now_ms};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub trait Kept: Serialize + DeserializeOwned + Clone + Send + Sync + Unpin {
    const COLL: &'static str;
    /// The answer to an id that is not there.
    const GONE: &'static str;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: DeserializeOwned"))]
pub struct Row<T> {
    #[serde(rename = "_id")]
    pub id: String,
    #[serde(rename = "orgId")]
    pub org: String,
    /// Goes up by one with every change.
    pub rev: i64,
    pub by: String,
    /// When it was made and last changed.
    pub at: i64,
    pub updated: i64,
    pub data: T,
}

impl<T: Kept> Row<T> {
    /// The document with its id, revision and times beside its own values.
    pub fn json(&self) -> Value {
        let mut v = json!(self.data);
        v["id"] = json!(self.id);
        v["rev"] = json!(self.rev);
        v["by"] = json!(self.by);
        v["createdAt"] = json!(instant(self.at));
        v["updatedAt"] = json!(instant(self.updated));
        v
    }
}

fn coll<T: Kept>(records: &Records) -> Collection<Row<T>> {
    records.db.collection(T::COLL)
}

/// The documents of an organization that match, newest first.
pub async fn find<T: Kept>(
    records: &Records,
    org: &str,
    filter: Document,
) -> ApiResult<Vec<Row<T>>> {
    let mut f = filter;
    f.insert("orgId", org);
    Ok(coll::<T>(records)
        .find(f)
        .sort(doc! { "at": -1, "_id": 1 })
        .await?
        .try_collect()
        .await?)
}

/// One document, or 404.
pub async fn get<T: Kept>(records: &Records, org: &str, id: &str) -> ApiResult<Row<T>> {
    coll::<T>(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found(T::GONE))
}

pub async fn add<T: Kept>(records: &Records, org: &str, data: T, by: &str) -> ApiResult<Row<T>> {
    let now = now_ms();
    let row = Row {
        id: uuid::Uuid::new_v4().simple().to_string(),
        org: org.to_owned(),
        rev: 1,
        by: by.to_owned(),
        at: now,
        updated: now,
        data,
    };
    coll::<T>(records).insert_one(&row).await?;
    Ok(row)
}

/// The id of a document that is there once for what it is about: the portal's own name for a thing of another system.
pub fn key(org: &str, about: &str) -> String {
    format!("{org}:{about}")
}

/// Adds a document under [`key`]; `None` when it is there already.
pub async fn once<T: Kept>(
    records: &Records,
    org: &str,
    about: &str,
    data: T,
    by: &str,
) -> ApiResult<Option<Row<T>>> {
    let now = now_ms();
    let row = Row {
        id: key(org, about),
        org: org.to_owned(),
        rev: 1,
        by: by.to_owned(),
        at: now,
        updated: now,
        data,
    };
    match coll::<T>(records).insert_one(&row).await {
        Err(e) if e.to_string().contains("E11000") => Ok(None),
        r => {
            r?;
            Ok(Some(row))
        }
    }
}

/// One document if it is there.
pub async fn seek<T: Kept>(records: &Records, org: &str, id: &str) -> ApiResult<Option<Row<T>>> {
    let filter = doc! { "_id": id, "orgId": org };
    Ok(coll::<T>(records).find_one(filter).await?)
}

/// Changes a document whoever else changes it at the same moment: `with` runs again on what is there then.
pub async fn change<T: Kept>(
    records: &Records,
    org: &str,
    id: &str,
    with: impl Fn(&mut T) + Send + Sync,
) -> ApiResult<Row<T>> {
    let mut tries = 0;
    loop {
        let mut row = get::<T>(records, org, id).await?;
        with(&mut row.data);
        match put(records, &row).await {
            Err(e) if e.status == axum::http::StatusCode::CONFLICT && tries < 20 => tries += 1,
            r => return r,
        }
    }
}

/// A part of the documents that match, in the order of `sort`.
pub async fn some<T: Kept>(
    records: &Records,
    org: &str,
    filter: Document,
    sort: Document,
    skip: u64,
    limit: i64,
) -> ApiResult<Vec<Row<T>>> {
    let mut f = filter;
    f.insert("orgId", org);
    let coll = coll::<T>(records);
    let found = coll.find(f).sort(sort).skip(skip).limit(limit);
    Ok(found.await?.try_collect().await?)
}

pub async fn count<T: Kept>(records: &Records, org: &str, filter: Document) -> ApiResult<i64> {
    let mut f = filter;
    f.insert("orgId", org);
    let n = coll::<T>(records).count_documents(f).await?;
    Ok(i64::try_from(n).unwrap_or(i64::MAX))
}

/// Writes a row back; 409 when someone else changed it since it was read.
pub async fn put<T: Kept>(records: &Records, row: &Row<T>) -> ApiResult<Row<T>> {
    let next = Row {
        rev: row.rev + 1,
        updated: now_ms(),
        ..row.clone()
    };
    let done = coll::<T>(records)
        .replace_one(
            doc! { "_id": &row.id, "orgId": &row.org, "rev": row.rev },
            &next,
        )
        .await?;
    if done.matched_count == 0 {
        return Err(conflict(
            "This was changed a moment ago. Reload it and try again.",
        ));
    }
    Ok(next)
}

/// Refuses a change that started from an older revision (none given: the caller did not look).
pub fn fresh<T>(row: &Row<T>, rev: Option<i64>) -> ApiResult<()> {
    match rev {
        Some(r) if r != row.rev => Err(conflict(
            "This was changed a moment ago. Reload it and try again.",
        )),
        _ => Ok(()),
    }
}

/// Deletes the documents of an organization that match; returns how many.
pub async fn remove(
    records: &Records,
    org: &str,
    collection: &str,
    filter: Document,
) -> ApiResult<u64> {
    let mut f = filter;
    f.insert("orgId", org);
    Ok(records
        .db
        .collection::<Document>(collection)
        .delete_many(f)
        .await?
        .deleted_count)
}
