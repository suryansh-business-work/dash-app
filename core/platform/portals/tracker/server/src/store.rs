//! The portal's own collections (everything that is no module of `portal.json`) and small helpers around them. Every
//! document names its organization (`org`) and every query filters by it.

use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::error::Error;
use mongodb::options::{GridFsBucketOptions, IndexOptions};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use serde_json::Value;
use std::time::Duration;

/// Who may track time: one document per person, `org|email`.
pub const ACCESS: &str = "_access";
pub const DEVICES: &str = "_devices";
/// Computers that wait for their person's yes, at most ten minutes.
pub const PAIRS: &str = "_pairs";
pub const SETTINGS: &str = "_settings";
/// Every consent text that was in force, with the moment it began.
pub const TEXTS: &str = "_consent_texts";
pub const CONSENTS: &str = "_consents";
pub const SESSIONS: &str = "_sessions";
pub const INTERVALS: &str = "_intervals";
/// What the intervals of one person add up to on one day.
pub const DAYS: &str = "_days";
pub const SHOTS: &str = "_shots";
pub const SHOT_PARTS: &str = "_shot_parts";
/// The small pictures the app makes of its screenshots.
pub const SHOT_THUMBS: &str = "_shot_thumbs";
/// The images, in a bucket of their own: the engine's files are announced to other portals, these never are.
pub const SHOT_IMAGES: &str = "_shot_images";
/// Who looked at somebody else's screenshots or places, and when.
pub const LOOKS: &str = "_looks";
pub const MESSAGES: &str = "_messages";
pub const THREADS: &str = "_threads";
pub const BROADCASTS: &str = "_broadcasts";
pub const LOCATIONS: &str = "_locations";
/// What people marked as their attendance, with their note.
pub const MARKS: &str = "_marks";
/// How long people were on a break, in a meeting or away, where the organization keeps it.
pub const BREAKS: &str = "_breaks";
/// Copies of the published policies of Legal.
pub const POLICIES: &str = "_policies";
/// What HR said about each person's working hours and days.
pub const ARRANGEMENTS: &str = "_arrangements";
/// Where HR says each person works, for the holidays of a place.
pub const WORKPLACES: &str = "_workplaces";
/// The letters before the number of a task's key and the last number given, per project.
pub const TASK_KEYS: &str = "_task_keys";
pub const RATES: &str = "_rates";
/// Versions of the desktop app, kept by the platform team for every organization.
pub const RELEASES: &str = "_releases";
/// Reports by email that went out already.
pub const SENT: &str = "_sent";

/// The collections with data of one organization, cleared when it is gone.
const OF_ORGS: [&str; 26] = [
    ACCESS,
    DEVICES,
    PAIRS,
    SETTINGS,
    TEXTS,
    CONSENTS,
    SESSIONS,
    INTERVALS,
    DAYS,
    SHOTS,
    SHOT_PARTS,
    LOOKS,
    MESSAGES,
    THREADS,
    BROADCASTS,
    LOCATIONS,
    RATES,
    SENT,
    MARKS,
    BREAKS,
    POLICIES,
    ARRANGEMENTS,
    WORKPLACES,
    TASK_KEYS,
    SHOT_THUMBS,
    "_locks",
];

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;

pub fn now() -> i64 {
    DateTime::now().timestamp_millis()
}

pub fn coll(db: &Database, name: &str) -> Collection<Document> {
    db.collection(name)
}

pub fn images(db: &Database) -> mongodb::gridfs::GridFsBucket {
    let options = GridFsBucketOptions::builder()
        .bucket_name(SHOT_IMAGES.to_owned())
        .build();
    db.gridfs_bucket(options)
}

/// The key of something that belongs to one person of one organization.
pub fn key(org: &str, email: &str, id: &str) -> String {
    if id.is_empty() {
        format!("{org}|{email}")
    } else {
        format!("{org}|{email}|{id}")
    }
}

pub fn text(d: &Document, k: &str) -> String {
    d.get_str(k).unwrap_or_default().to_owned()
}

/// A whole number, however it was stored.
pub fn int(d: &Document, k: &str) -> i64 {
    opt_int(d, k).unwrap_or(0)
}

pub fn opt_int(d: &Document, k: &str) -> Option<i64> {
    d.get_i64(k)
        .ok()
        .or_else(|| d.get_i32(k).ok().map(i64::from))
        .or_else(|| {
            #[allow(clippy::cast_possible_truncation)]
            d.get_f64(k).ok().map(|f| f as i64)
        })
}

pub fn float(d: &Document, k: &str) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    d.get_f64(k)
        .ok()
        .or_else(|| opt_int(d, k).map(|n| n as f64))
}

pub fn flag(d: &Document, k: &str) -> bool {
    d.get_bool(k).unwrap_or(false)
}

pub fn texts(d: &Document, k: &str) -> Vec<String> {
    let list = d.get_array(k).map(|a| {
        a.iter()
            .filter_map(|b| b.as_str().map(str::to_owned))
            .collect()
    });
    list.unwrap_or_default()
}

pub async fn all(
    db: &Database,
    name: &str,
    filter: Document,
    sort: Document,
    limit: i64,
) -> Result<Vec<Document>, Error> {
    coll(db, name)
        .find(filter)
        .sort(sort)
        .limit(limit)
        .await?
        .try_collect()
        .await
}

pub fn bson<T: serde::Serialize>(v: &T) -> ApiResult<mongodb::bson::Bson> {
    mongodb::bson::to_bson(v).map_err(|e| ApiError::internal(&e))
}

/// A stored document as JSON, without the keys that name it.
pub fn json(d: Document) -> Value {
    mongodb::bson::Bson::Document(d).into_relaxed_extjson()
}

/// Was it refused because the key is there already?
pub fn taken(e: &Error) -> bool {
    use mongodb::error::{ErrorKind, WriteFailure};
    matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
}

/// Inserts a document once: false when its `_id` (or another unique key) is there already.
pub async fn insert_once(db: &Database, name: &str, d: Document) -> Result<bool, Error> {
    match coll(db, name).insert_one(d).await {
        Ok(_) => Ok(true),
        Err(e) if taken(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

fn index(keys: Document) -> IndexModel {
    IndexModel::builder().keys(keys).build()
}

fn unique(keys: Document, only: Document) -> IndexModel {
    let options = IndexOptions::builder()
        .unique(true)
        .partial_filter_expression(only)
        .build();
    IndexModel::builder().keys(keys).options(options).build()
}

fn expiring() -> IndexModel {
    let options = IndexOptions::builder().expire_after(Duration::ZERO).build();
    IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(options)
        .build()
}

pub async fn ensure_indexes(db: &Database) -> Result<(), Error> {
    let person_day = || doc! { "org": 1, "email": 1, "day": 1 };
    let plan: Vec<(&str, Vec<IndexModel>)> = vec![
        (ACCESS, vec![index(doc! { "org": 1, "manager": 1 })]),
        (
            DEVICES,
            vec![
                index(doc! { "org": 1, "email": 1 }),
                unique(
                    doc! { "tokenHash": 1 },
                    doc! { "tokenHash": { "$exists": true } },
                ),
            ],
        ),
        (
            PAIRS,
            vec![
                expiring(),
                unique(doc! { "code": 1 }, doc! { "code": { "$exists": true } }),
            ],
        ),
        (
            TASK_KEYS,
            vec![unique(
                doc! { "org": 1, "prefix": 1 },
                doc! { "prefix": { "$exists": true } },
            )],
        ),
        (WORKPLACES, vec![index(doc! { "org": 1 })]),
        (TEXTS, vec![index(doc! { "org": 1, "from": 1 })]),
        (
            CONSENTS,
            vec![index(doc! { "org": 1, "email": 1, "acceptedAt": 1 })],
        ),
        (
            SESSIONS,
            vec![
                index(person_day()),
                index(doc! { "endedAt": 1, "seenAt": 1 }),
            ],
        ),
        (
            INTERVALS,
            vec![
                index(person_day()),
                index(doc! { "org": 1, "email": 1, "startedAt": 1 }),
                index(doc! { "org": 1, "startedAt": 1 }),
            ],
        ),
        (
            DAYS,
            vec![
                index(doc! { "org": 1, "day": 1 }),
                index(doc! { "stale": 1 }),
            ],
        ),
        (
            SHOTS,
            vec![index(person_day()), index(doc! { "org": 1, "takenAt": 1 })],
        ),
        (
            SHOT_PARTS,
            vec![expiring(), index(doc! { "shot": 1, "n": 1 })],
        ),
        (LOOKS, vec![index(doc! { "org": 1, "email": 1, "at": -1 })]),
        (
            MESSAGES,
            vec![index(doc! { "org": 1, "email": 1, "at": -1 })],
        ),
        (BROADCASTS, vec![index(doc! { "org": 1, "at": -1 })]),
        (
            LOCATIONS,
            vec![index(person_day()), index(doc! { "org": 1, "at": 1 })],
        ),
        (BREAKS, vec![index(person_day())]),
        (POLICIES, vec![index(doc! { "org": 1, "title": 1 })]),
        (SENT, vec![expiring()]),
    ];
    for (name, indexes) in plan {
        coll(db, name).create_indexes(indexes).await?;
    }
    Ok(())
}

/// Deletes the images of the screenshots that match, then the screenshots.
pub async fn delete_shots(db: &Database, filter: Document) -> Result<u64, Error> {
    let rows: Vec<Document> = coll(db, SHOTS)
        .find(filter)
        .projection(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let bucket = images(db);
    for row in &rows {
        let id = text(row, "_id");
        match bucket.delete(mongodb::bson::Bson::String(id.clone())).await {
            Ok(()) => {}
            Err(e) if matches!(*e.kind, mongodb::error::ErrorKind::GridFs(_)) => {} // never finished, or gone already
            Err(e) => return Err(e),
        }
        coll(db, SHOT_PARTS)
            .delete_many(doc! { "shot": &id })
            .await?;
        coll(db, SHOT_THUMBS)
            .delete_one(doc! { "_id": &id })
            .await?;
        coll(db, SHOTS).delete_one(doc! { "_id": &id }).await?;
    }
    Ok(rows.len() as u64)
}

/// Everything this portal knows about an organization that is gone.
pub async fn forget_org(db: &Database, org: &str) -> Result<(), Error> {
    delete_shots(db, doc! { "org": org }).await?;
    for name in OF_ORGS {
        coll(db, name).delete_many(doc! { "org": org }).await?;
    }
    Ok(())
}
