//! What ends by itself: details older than the organization keeps, uploads nobody finished, and sessions of a computer
//! that was not heard of for a day.

use crate::people;
use crate::settings;
use crate::store::{
    BREAKS, DAY, DAYS, DEVICES, INTERVALS, LOCATIONS, LOOKS, MARKS, SESSIONS, coll, delete_shots,
    int, key, now, text,
};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::schedule;
use portal_engine::values::civil_from_days;

async fn old_shots(records: &Records, org: &str, days: i64) -> ApiResult<u64> {
    let mut gone = doc! { "org": org, "done": false, "createdAt": { "$lt": now() - DAY } };
    let unfinished = delete_shots(&records.db, gone.clone()).await?;
    if days == 0 {
        return Ok(unfinished);
    }
    gone = doc! { "org": org, "takenAt": { "$lt": now() - days * DAY } };
    Ok(unfinished + delete_shots(&records.db, gone).await?)
}

/// Deletes the intervals, sessions, places, marks, breaks and looks of old days. Their sums per day and project stay: hours are
/// needed for pay and bills, the details are not.
async fn old_activity(records: &Records, org: &str, days: i64) -> ApiResult<()> {
    let db = &records.db;
    if days == 0 {
        return Ok(());
    }
    let at = now() - days * DAY;
    let before = civil_from_days(at.div_euclid(DAY));
    let old = doc! { "org": org, "day": { "$lt": &before } };
    let sums = doc! { "$set": { "detailsGone": true }, "$unset": { "apps": "", "keys": "", "clicks": "", "firstAt": "", "lastAt": "" } };
    let mut with_details = old.clone();
    with_details.insert("detailsGone", doc! { "$ne": true });
    coll(db, DAYS).update_many(with_details, sums).await?;
    for name in [INTERVALS, SESSIONS, LOCATIONS, MARKS, BREAKS] {
        coll(db, name).delete_many(old.clone()).await?;
    }
    coll(db, LOOKS)
        .delete_many(doc! { "org": org, "at": { "$lt": at } })
        .await?;
    Ok(())
}

/// Ends the sessions of computers that were not heard of for a day, where their last interval ended.
async fn lost_sessions(records: &Records, org: &str) -> ApiResult<()> {
    let db = &records.db;
    let silent = doc! { "org": org, "lastSeenAt": { "$lt": now() - DAY } };
    let silent: Vec<Document> = coll(db, DEVICES)
        .find(silent)
        .projection(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let silent: Vec<String> = silent.iter().map(|d| text(d, "_id")).collect();
    let open = doc! { "org": org, "endedAt": Bson::Null, "device": { "$in": silent } };
    let open: Vec<Document> = coll(db, SESSIONS).find(open).await?.try_collect().await?;
    for s in &open {
        let of = doc! { "org": org, "email": text(s, "email"), "session": text(s, "id") };
        let last = coll(db, INTERVALS)
            .find_one(of)
            .sort(doc! { "endedAt": -1 })
            .await?;
        let at = last.map_or_else(|| int(s, "startedAt"), |i| int(&i, "endedAt"));
        let this = doc! { "_id": key(org, &text(s, "email"), &text(s, "id")) };
        people::end_sessions(records, this, "lost", at).await?;
    }
    Ok(())
}

pub async fn org(records: &Records, org: &str) -> ApiResult<()> {
    let (s, _) = settings::read(records, org).await?;
    let gone = old_shots(records, org, s.keep.screenshot_days).await?;
    if gone > 0 {
        tracing::info!(org, gone, "old screenshots deleted");
    }
    old_activity(records, org, s.keep.activity_days).await?;
    lost_sessions(records, org).await
}

pub async fn all(records: &Records) -> Result<(), String> {
    for name in schedule::orgs(records).await? {
        if let Err(e) = org(records, &name).await {
            tracing::warn!(org = name, error = %e.message, "old recordings not deleted");
        }
    }
    Ok(())
}
