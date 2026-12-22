//! The shop's own collections (`_shop_…`): what is not a list the engine keeps, such as the store credit log, gift
//! cards, carts and postal codes. Every document has its organization, and every question asks for one.

use crate::stock::pattern;
use crate::tx::Tx;
use crate::util::{bad_field, conflict};
use futures::TryStreamExt;
use mongodb::bson::{self, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::BoxFuture;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// One page of a list.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Find {
    /// Part of a name, an email or a number.
    pub q: String,
    /// Only this status or kind; empty for all.
    pub status: String,
    /// Only what belongs to this customer (a record id).
    pub customer: String,
    pub page: Option<i64>,
    /// 1 to 100, 25 when left out.
    pub page_size: Option<i64>,
}

impl Find {
    /// Narrows `filter` to what `q` finds in one of `fields`.
    pub fn words(&self, filter: &mut Document, fields: &[&str]) {
        if !self.q.trim().is_empty() {
            let any: Vec<Document> = fields
                .iter()
                .map(|f| doc! { *f: pattern(&self.q) })
                .collect();
            filter.insert("$or", any);
        }
    }

    /// The status asked for, when it is one of `known`.
    pub fn status(&self, known: &[&str]) -> ApiResult<Option<&str>> {
        let status = self.status.as_str();
        if status.is_empty() {
            Ok(None)
        } else if known.contains(&status) {
            Ok(Some(status))
        } else {
            Err(bad_field("status", format!("Use {}.", known.join(", "))))
        }
    }

    /// What a list asks of one organization: the status asked for (one of `known`), the seller when the list is of
    /// one, and what `q` finds in one of `fields`.
    pub fn narrow(
        &self,
        org: &str,
        known: &[&str],
        vendor: Option<&str>,
        fields: &[&str],
    ) -> ApiResult<Document> {
        let mut filter = doc! { "orgId": org };
        if let Some(st) = self.status(known)? {
            filter.insert("status", st);
        }
        if let Some(v) = vendor {
            filter.insert("vendor", v);
        }
        self.words(&mut filter, fields);
        Ok(filter)
    }

    /// The documents of this page and how many there are.
    pub async fn of<T: DeserializeOwned>(
        &self,
        records: &Records,
        coll: &str,
        filter: Document,
        sort: Document,
    ) -> ApiResult<(Vec<T>, u64)> {
        let coll = records.db.collection::<Document>(coll);
        let size = self.page_size.unwrap_or(25).clamp(1, 100);
        let skip = (self.page.unwrap_or(1).clamp(1, 100_000) - 1) * size;
        let total = coll.count_documents(filter.clone()).await?;
        let docs: Vec<Document> = coll
            .find(filter)
            .sort(sort)
            .skip(skip.unsigned_abs())
            .limit(size)
            .await?
            .try_collect()
            .await?;
        Ok((docs.into_iter().map(read).collect::<ApiResult<_>>()?, total))
    }
}

pub fn read<T: DeserializeOwned>(d: Document) -> ApiResult<T> {
    bson::from_document(d).map_err(|e| ApiError::internal(&e))
}

pub fn write<T: Serialize>(v: &T) -> ApiResult<Document> {
    bson::to_document(v).map_err(|e| ApiError::internal(&e))
}

/// Puts `next` in the place of the document with its `_id`, unless somebody else did since `seen`, the version that was
/// read before. Answers the one that stood there.
pub async fn replace(
    tx: &mut Tx<'_>,
    coll: &str,
    seen: i64,
    mut next: Document,
) -> ApiResult<Option<Document>> {
    let filter = doc! { "_id": next.get("_id"), "orgId": tx.org };
    let found = tx.find_one(coll, filter.clone()).await?;
    if found.as_ref().map_or(0, |d| whole(d, "version")) != seen {
        return Err(conflict(
            "Somebody else changed this meanwhile. Reload the page and try again.",
        ));
    }
    if found.is_none() {
        tx.insert(coll, next).await?;
    } else {
        next.remove("_id");
        tx.update(coll, filter, doc! { "$set": next }).await?;
    }
    Ok(found)
}

/// The rows of an aggregation over one collection.
pub async fn rows(
    records: &Records,
    coll: &str,
    pipeline: Vec<Document>,
) -> ApiResult<Vec<Document>> {
    Ok(records
        .db
        .collection::<Document>(coll)
        .aggregate(pipeline)
        .await?
        .try_collect()
        .await?)
}

/// How many documents of the organization have each of the `known` statuses (0 when none), by status.
pub async fn status_counts(
    records: &Records,
    coll: &str,
    org: &str,
    known: &[&str],
) -> ApiResult<serde_json::Map<String, serde_json::Value>> {
    let counts = rows(
        records,
        coll,
        vec![
            doc! { "$match": { "orgId": org } },
            doc! { "$group": { "_id": "$status", "n": { "$sum": 1_i64 } } },
        ],
    )
    .await?;
    let mut by = serde_json::Map::new();
    for st in known {
        by.insert((*st).into(), serde_json::json!(0));
    }
    for r in &counts {
        by.insert(
            r.get_str("_id").unwrap_or("").into(),
            serde_json::json!(whole(r, "n")),
        );
    }
    Ok(by)
}

/// A whole number of a row, 0 when absent.
pub fn whole(d: &Document, k: &str) -> i64 {
    d.get_i64(k)
        .or_else(|_| d.get_i32(k).map(i64::from))
        .unwrap_or(0)
}

/// The documents of a list inside a row, none when it is not there.
pub fn list(d: Option<&Document>, k: &str) -> Vec<Document> {
    let all = d.and_then(|d| d.get_array(k).ok()).into_iter().flatten();
    all.filter_map(|b| b.as_document().cloned()).collect()
}

/// Up to `limit` documents that match, always in the same order.
pub async fn some(
    records: &Records,
    coll: &str,
    filter: Document,
    limit: i64,
) -> ApiResult<Vec<Document>> {
    Ok(records
        .db
        .collection::<Document>(coll)
        .find(filter)
        .sort(doc! { "_id": 1 })
        .limit(limit)
        .await?
        .try_collect()
        .await?)
}

/// Runs a job of the clock for every organization. One that fails does not keep the others waiting; the last failure
/// is what the schedule logs.
pub async fn every_shop<F>(records: &Records, job: F) -> Result<(), String>
where
    F: for<'a> Fn(&'a Records, &'a str) -> BoxFuture<'a, ApiResult<()>> + Send + Sync,
{
    let mut failed = None;
    for org in portal_engine::schedule::orgs(records).await? {
        if let Err(e) = job(records, &org).await {
            failed = Some(format!("{org}: {}", e.message));
        }
    }
    failed.map_or(Ok(()), Err)
}
