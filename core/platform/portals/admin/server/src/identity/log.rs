//! Every step of a check, and every time somebody opened a number or a file. Nothing here is ever changed or removed,
//! also not when the document itself is erased; it never holds a number.

use super::{LOG, chosen, coll, paged};
use crate::onboarding::literal;
use crate::people::Caller;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde::Deserialize;
use serde_json::{Value, json};

const DAY: i64 = 24 * 60 * 60 * 1000;

/// What can be in the log.
pub const WHAT: [&str; 11] = [
    "asked",
    "sent",
    "limit",
    "withdrew",
    "approved",
    "rejected",
    "again",
    "saw-number",
    "saw-file",
    "erased",
    "moved",
];

pub struct Line<'a> {
    pub org: &'a str,
    pub by: &'a str,
    pub person: &'a str,
    pub document: &'a str,
    pub label: &'a str,
    pub what: &'a str,
    pub text: &'a str,
}

pub async fn write(records: &Records, l: Line<'_>) -> ApiResult<()> {
    let row = doc! { "orgId": l.org, "at": DateTime::now(), "by": l.by, "person": l.person, "document": l.document,
    "label": l.label, "what": l.what, "text": l.text };
    coll(records, LOG).insert_one(row).await?;
    Ok(())
}

/// How often this person sent something themselves in the last 24 hours.
pub async fn sent_today(records: &Records, org: &str, person: &str) -> ApiResult<u64> {
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - DAY);
    let sent = doc! { "orgId": org, "by": person, "person": person, "what": "sent", "at": { "$gte": since } };
    Ok(coll(records, LOG).count_documents(sent).await?)
}

pub async fn rename(records: &Records, org: &str, from: &str, to: &str) -> ApiResult<()> {
    let set = doc! { "$set": { "person": to } };
    coll(records, LOG)
        .update_many(doc! { "orgId": org, "person": from }, set)
        .await?;
    Ok(())
}

fn view(d: &Document) -> Value {
    let word = |k: &str| d.get_str(k).unwrap_or_default();
    json!({
        "id": d.get_object_id("_id").map(|i| i.to_hex()).unwrap_or_default(), "at": d.get_datetime("at").ok().map(|a| stamp(*a)),
        "by": word("by"), "person": word("person"), "document": word("document"), "label": word("label"), "what": word("what"), "text": word("text"),
    })
}

/// Everything that happened to one document, oldest first.
pub async fn of(records: &Records, document: &str) -> ApiResult<Vec<Value>> {
    let mut rows = coll(records, LOG)
        .find(doc! { "document": document })
        .sort(doc! { "at": 1, "_id": 1 })
        .limit(500)
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        out.push(view(&rows.deserialize_current()?));
    }
    Ok(out)
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct LogQuery {
    /// Part of the address of the person, or of who did it.
    pub q: String,
    /// asked, sent, limit (sent too often), withdrew, approved, rejected, again, saw-number, saw-file, erased or moved
    /// (they sign in with another address), or more of them with a comma between; left out, everything.
    pub what: String,
    /// 1 to 365; left out, 30.
    pub days: i64,
    pub page: i64,
    /// 10, 25, 50 or 100; left out, 25.
    #[serde(rename = "pageSize")]
    pub page_size: i64,
}

pub async fn lines(records: &Records, org: &str, who: &Caller, q: &LogQuery) -> ApiResult<Value> {
    who.must_manage()?;
    let days = if q.days == 0 {
        30
    } else {
        q.days.clamp(1, 365)
    };
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - days * DAY);
    let mut filter = doc! { "orgId": org, "at": { "$gte": since } };
    let mut what = chosen(&q.what);
    what.retain(|w| WHAT.contains(w));
    if !what.is_empty() {
        filter.insert("what", doc! { "$in": what });
    }
    let words: String = q.q.trim().chars().take(100).collect();
    if !words.is_empty() {
        let like = doc! { "$regex": literal(&words), "$options": "i" };
        filter.insert("$or", vec![doc! { "person": &like }, doc! { "by": like }]);
    }
    let rows = coll(records, LOG);
    let total = rows.count_documents(filter.clone()).await?;
    let (skip, size) = paged(q.page, q.page_size);
    let mut found = rows
        .find(filter)
        .sort(doc! { "at": -1, "_id": -1 })
        .skip(skip)
        .limit(size)
        .await?;
    let mut items = Vec::new();
    while found.advance().await? {
        items.push(view(&found.deserialize_current()?));
    }
    Ok(json!({ "items": items, "total": total, "pageSize": size }))
}
