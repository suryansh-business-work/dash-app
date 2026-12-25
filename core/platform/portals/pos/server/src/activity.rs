//! Who did what across the counter: shifts, bills, discounts, voids, refunds, orders moved or cancelled, PINs, devices
//! and settings. The portal writes a line itself for each; nobody edits them. Owners and admins read the log.

use crate::desk::{Desk, now_ms};
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::{Value, json};

const COLL: &str = "_pos_activity";
const PAGE: i64 = 50;

pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "at": -1 })
        .build();
    let log = records.db.collection::<Document>(COLL);
    log.create_index(index).await.map(drop)
}

/// Writes a line. What was done stands even when its line cannot be written.
pub async fn note(d: &Desk<'_>, about: &str, text: &str, record: &str) {
    let line = doc! { "orgId": d.org, "at": now_ms(), "who": d.email(), "about": about, "text": text, "record": record };
    let log = d.r.db.collection::<Document>(COLL);
    if let Err(e) = log.insert_one(line).await {
        tracing::warn!(org = %d.org, error = %e, "a line of the activity log could not be written");
    }
}

/// The newest lines before `before` (milliseconds; 0 for now), of one subject or person, and where the next page starts.
pub async fn list(d: &Desk<'_>, about: &str, who: &str, before: i64) -> ApiResult<Value> {
    d.boss_only("read the activity log")?;
    let mut want = doc! { "orgId": d.org };
    if !about.is_empty() {
        want.insert("about", about);
    }
    if !who.trim().is_empty() {
        want.insert("who", who.trim());
    }
    if before > 0 {
        want.insert("at", doc! { "$lt": before });
    }
    let log = d.r.db.collection::<Document>(COLL);
    let mut found = log.find(want).sort(doc! { "at": -1 }).limit(PAGE).await?;
    let mut lines = Vec::new();
    let mut last = 0;
    while found.advance().await? {
        let x = found.deserialize_current()?;
        let of = |k: &str| x.get_str(k).unwrap_or_default().to_owned();
        last = x.get_i64("at").unwrap_or(0);
        let at = DateTime::from_millis(last).try_to_rfc3339_string();
        lines.push(json!({
            "at": at.unwrap_or_default(), "who": of("who"), "about": of("about"), "text": of("text"), "record": of("record"),
        }));
    }
    let more = i64::try_from(lines.len()).unwrap_or(0) == PAGE;
    Ok(json!({ "lines": lines, "next": if more { last } else { 0 } }))
}
