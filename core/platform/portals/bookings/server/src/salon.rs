//! The Salon portal keeps its own diary. What it books with a person who takes online bookings here (the same email)
//! keeps that time taken, until the visit is over or cancelled. Visits that began as a booking here have it already.

use crate::cx::{Read, values};
use crate::slots::BUSY;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;

pub const VISITS: [&str; 2] = ["salon.visits.created", "salon.visits.updated"];

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = values(ev.data["values"].clone());
    let by = format!("salon/{}", ev.data["id"].as_str().unwrap_or_default());
    let busy = records.db.collection::<Document>(BUSY);
    busy.delete_many(doc! { "orgId": &ev.org_id, "by": &by })
        .await?;
    let person = v.s("person").to_lowercase();
    let at = |key: &str| DateTime::parse_rfc3339_str(v.s(key)).ok();
    let (Some(from), Some(until)) = (at("startsAt"), at("busyUntil")) else {
        return Ok(());
    };
    if v.s("status") != "open" || v.on("online") || person.is_empty() {
        return Ok(());
    }
    let same = doc! { "orgId": &ev.org_id, "values.email": person, "deletedAt": null };
    let things: Vec<Document> = records
        .db
        .collection::<Document>("resources")
        .find(same)
        .await?
        .try_collect()
        .await?;
    for thing in things.iter().filter_map(|t| t.get_str("_id").ok()) {
        let row = doc! {
            "_id": crate::cx::new_id(), "orgId": &ev.org_id, "thing": thing, "from": from, "until": until,
            "key": &by, "seats": 1_i64, "by": &by,
        };
        busy.insert_one(row).await?;
    }
    Ok(())
}
