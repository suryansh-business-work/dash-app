//! Copies of the library's files in the organization's Google Drive. The library itself stays where it is, in this
//! portal's database on the platform's own server; with `driveCopies` on in the rules for the portals, every file the
//! team may see gets a copy in the Drive too, the ones that were here before as well. Private files never leave.
//!
//! This portal holds no key: it asks Integrations (`drive.store`), which reads the file at an address that works for
//! this one copy only ([`PASSES`]) and puts it in the Drive. A new version of a file is copied as a file of its own; what
//! is renamed or deleted here stays in the Drive as it was. A copy that fails is tried again, later each time.

use crate::content;
use crate::library::missing;
use crate::model::{DriveCopy, FileRow, LIBRARY, SYSTEM};
use crate::{rules, store};
use axum::response::Response;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::asks::{Asked, Line};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::{schedule, seal};
use serde_json::{Value, json};
use std::time::Duration;

pub const LINE: Line = Line {
    portal: LIBRARY,
    table: "uploads_connection_requests",
    fallback: "Integrations could not reach Google Drive.",
};
pub const EVERY: Duration = Duration::from_secs(120);
/// One copy may take a quarter of an hour; a run stops starting new ones well before its lease ends.
pub const LEASE: Duration = Duration::from_secs(40 * 60);
const START_WITHIN: Duration = Duration::from_secs(20 * 60);
const COPY: Duration = Duration::from_secs(15 * 60);
/// Files of one organization in one run, so that others get their turn.
const AT_ONCE: usize = 10;
/// What Integrations may read a file with, while it is copied.
const PASSES: &str = "drive_passes";

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    LINE.ensure_indexes(db).await?;
    let gone = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let ends = IndexModel::builder()
        .keys(doc! { "until": 1 })
        .options(gone)
        .build();
    store::coll(db, PASSES).create_index(ends).await?;
    Ok(())
}

fn after(d: Duration) -> DateTime {
    let ms = i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
    DateTime::from_millis(DateTime::now().timestamp_millis().saturating_add(ms))
}

/// How long to wait after so many failures in a row: 10 minutes, then twice as long each time, a day at most.
fn wait(tries: i64) -> Duration {
    let doublings = u32::try_from(tries.clamp(1, 9) - 1).unwrap_or(0);
    Duration::from_secs((600 * 2_u64.pow(doublings)).min(86_400))
}

/// The folder of the Drive a kind of file goes to, inside the connection's own folder.
fn folder(kind: &str) -> &'static str {
    match kind {
        "image" => "Images",
        "video" => "Videos",
        "audio" => "Audio",
        "archive" => "Archives",
        _ => "Documents",
    }
}

/// The library's files whose newest version is not in the Drive and may be tried now, oldest first.
async fn due(records: &Records, org: &str) -> ApiResult<Vec<FileRow>> {
    let which = doc! {
        "org": org, "portal": LIBRARY, "deletedAt": Bson::Null, "visibility": { "$ne": "private" },
        "blob": { "$type": "string" }, "$expr": { "$ne": ["$drive.version", "$version"] },
        "$or": [{ "drive.nextAt": Bson::Null }, { "drive.nextAt": { "$lte": DateTime::now() } }],
    };
    Ok(store::files(&records.db)
        .find(which)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .limit(i64::try_from(AT_ONCE).unwrap_or(i64::MAX))
        .await?
        .try_collect()
        .await?)
}

async fn send(records: &Records, f: &FileRow) -> ApiResult<String> {
    let pass = seal::token(32);
    let passes = store::coll(&records.db, PASSES);
    passes
        .insert_one(doc! { "_id": &pass, "org": &f.org, "file": &f.id, "version": f.version, "until": after(COPY) })
        .await?;
    let asked = Asked {
        kind: "drive.store",
        connection: "",
        args: json!({
            "url": format!("{}/api/drive-copies/{pass}", portal_url(LIBRARY)),
            "name": f.name, "folder": folder(&f.kind),
        }),
        by: SYSTEM,
    };
    let said = LINE.ask_within(records, &f.org, asked, COPY).await;
    passes.delete_one(doc! { "_id": &pass }).await?;
    Ok(said?["link"].as_str().unwrap_or_default().to_owned())
}

/// Copies one file and writes down how it went. True when the Drive has it.
async fn copy(records: &Records, f: &FileRow) -> ApiResult<bool> {
    let was = f.drive.clone().unwrap_or_default();
    let now = match send(records, f).await {
        Ok(link) => DriveCopy {
            version: f.version,
            link,
            at: Some(DateTime::now()),
            ..DriveCopy::default()
        },
        Err(e) => {
            tracing::warn!(org = %f.org, file = %f.id, error = %e.message, "a file was not copied to the Drive");
            let tries = was.tries + 1;
            DriveCopy {
                tries,
                error: e.message.chars().take(300).collect(),
                next_at: Some(after(wait(tries))),
                ..was
            }
        }
    };
    let done = now.error.is_empty();
    let set = mongodb::bson::to_bson(&now).map_err(|e| ApiError::internal(&e))?;
    store::files(&records.db)
        .update_one(doc! { "_id": &f.id }, doc! { "$set": { "drive": set } })
        .await?;
    Ok(done)
}

/// Copies what is due in one organization. After a failure the rest waits for the next run: when the Drive is not
/// connected, no other file would get through either.
pub async fn copy_org(records: &Records, org: &str, until: tokio::time::Instant) -> ApiResult<()> {
    let on = rules::load(records, org, "portals").await?.values["driveCopies"] == Value::Bool(true);
    if !on {
        return Ok(());
    }
    for f in due(records, org).await? {
        if tokio::time::Instant::now() >= until || !copy(records, &f).await? {
            break;
        }
    }
    Ok(())
}

pub async fn copy_all(records: Records) -> Result<(), String> {
    let until = tokio::time::Instant::now() + START_WITHIN;
    for org in schedule::orgs(&records).await? {
        if let Err(e) = copy_org(&records, &org, until).await {
            tracing::warn!(org, error = %e.message, "copying files to the Drive failed");
        }
    }
    Ok(())
}

/// The bytes behind a pass, while the copy it was made for is under way.
pub async fn read(records: &Records, pass: &str) -> ApiResult<Response> {
    let p: Document = store::coll(&records.db, PASSES)
        .find_one(doc! { "_id": pass, "until": { "$gt": DateTime::now() } })
        .await?
        .ok_or_else(missing)?;
    let text = |k: &str| p.get_str(k).unwrap_or_default().to_owned();
    let f = store::files(&records.db)
        .find_one(doc! {
            "_id": text("file"), "org": text("org"), "version": p.get_i64("version").unwrap_or_default(),
            "deletedAt": Bson::Null, "visibility": { "$ne": "private" },
        })
        .await?
        .ok_or_else(missing)?;
    let blob = f.blob.as_deref().ok_or_else(missing)?;
    content::copied(records, &f, blob).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_fails_waits_longer_each_time_and_a_day_at_most() {
        let minutes = |tries| wait(tries).as_secs() / 60;
        assert_eq!((minutes(0), minutes(1), minutes(2)), (10, 10, 20));
        assert_eq!((minutes(8), minutes(9), minutes(500)), (1280, 1440, 1440));
    }

    #[test]
    fn each_kind_has_its_folder() {
        for (kind, name) in [
            ("video", "Videos"),
            ("image", "Images"),
            ("other", "Documents"),
        ] {
            assert_eq!(folder(kind), name);
        }
    }
}
