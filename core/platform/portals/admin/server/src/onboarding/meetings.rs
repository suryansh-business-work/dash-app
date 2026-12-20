//! Today's meetings with the people who join. Bookings tells every booking as an event; what today's list needs of it
//! is kept here and goes by itself two days after the meeting. A booking from before this was heard shows up with its
//! next change.

use super::{coll, settings};
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::aggregate::valid_tz;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde_json::{Value, json};
use std::time::Duration;

pub const HEARD: &str = "bookings.bookings.";
const ROWS: &str = "_partner_meetings";
const DAY: i64 = 24 * 60 * 60 * 1000;
/// Meetings one answer lists; `total` counts them all.
const MOST: usize = 50;

pub async fn ensure(records: &Records) -> ApiResult<()> {
    let gone = IndexOptions::builder().expire_after(Duration::from_secs(2 * 24 * 60 * 60));
    let gone = IndexModel::builder()
        .keys(doc! { "startsAt": 1 })
        .options(gone.build())
        .build();
    let day = IndexModel::builder().keys(doc! { "orgId": 1, "startsAt": 1 });
    coll(records, ROWS)
        .create_indexes([gone, day.build()])
        .await?;
    Ok(())
}

pub async fn hear(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(id) = ev.data["id"].as_str() else {
        return Ok(());
    };
    let rows = coll(records, ROWS);
    let one = doc! { "_id": { "org": &ev.org_id, "id": id } };
    if ev.kind.ends_with(".deleted") {
        rows.delete_one(one).await?;
        return Ok(());
    }
    let said = |k: &str| ev.data["values"][k].as_str().unwrap_or_default();
    let Ok(starts) = DateTime::parse_rfc3339_str(said("startsAt")) else {
        return Ok(());
    };
    // News that comes late never replaces newer news.
    let kept = rows.find_one(one.clone()).await?.unwrap_or_default();
    if kept.get_str("heard").unwrap_or_default() > ev.occurred_at.as_str() {
        return Ok(());
    }
    let set = doc! { "$set": {
        "orgId": &ev.org_id, "startsAt": starts, "what": said("what"), "name": said("name"), "status": said("status"),
        "heard": &ev.occurred_at,
    } };
    rows.update_one(one, set).upsert(true).await?;
    Ok(())
}

/// `{ total, left, items: [{ at, what, name, status }] }`: the meetings of today in the time zone of who looks, without
/// cancelled ones. The settings say which bookings are such meetings.
pub async fn today(records: &Records, org: &str, tz: &str) -> ApiResult<Value> {
    let tz = if tz.is_empty() { "UTC" } else { tz };
    if !valid_tz(tz) {
        return Err(ApiError::bad_request("Unknown time zone."));
    }
    let now = DateTime::now();
    let at = |ms: i64| DateTime::from_millis(now.timestamp_millis() + ms);
    let day =
        |of: Bson| doc! { "$dateToString": { "date": of, "format": "%Y-%m-%d", "timezone": tz } };
    let wanted = doc! {
        "orgId": org, "status": { "$ne": "cancelled" }, "startsAt": { "$gte": at(-DAY), "$lte": at(DAY) },
        "$expr": { "$eq": [day("$startsAt".into()), day(Bson::DateTime(now))] },
    };
    let word = settings::of(records, org).await?.meetings.to_lowercase();
    let mut found = coll(records, ROWS)
        .find(wanted)
        .sort(doc! { "startsAt": 1 })
        .await?;
    let mut all: Vec<Document> = Vec::new();
    while found.advance().await? {
        let row = found.deserialize_current()?;
        let what = row.get_str("what").unwrap_or_default().to_lowercase();
        if what.contains(&word) {
            all.push(row);
        }
    }
    let starts = |d: &Document| d.get_datetime("startsAt").copied().unwrap_or(now);
    let left = all.iter().filter(|d| starts(d) >= now).count();
    let items: Vec<Value> = all
        .iter()
        .take(MOST)
        .map(|d| {
            let part = |k: &str| d.get_str(k).unwrap_or_default();
            json!({ "at": stamp(starts(d)), "what": part("what"), "name": part("name"), "status": part("status") })
        })
        .collect();
    Ok(json!({ "total": all.len(), "left": left, "items": items }))
}
