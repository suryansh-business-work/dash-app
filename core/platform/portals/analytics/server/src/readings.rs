//! What the platform itself is like, as other portals tell it, for the platform team's dashboards (technical.rs):
//!
//! - readings Tech takes (`tech.readings.snapshot`): the machine, the database, how fast each portal answers, and how
//!   many configuration keys are missing;
//! - every call of a tool (`<portal>.mcp-calls.created`): how long it took and whether it worked, never who called;
//! - the followers of an organization's social accounts, once a day, as Marketing tells them (for `dept_social.rs`);
//! - every error of a portal's server (`<portal>.server-errors.created`), also the ones of background jobs.
//!
//! A reading is kept by its time, so one heard twice is the same reading.

use crate::period::{DAY_MS, parse_instant};
use crate::store::{self, ms, s};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

type DbResult<T> = Result<T, mongodb::error::Error>;

const READINGS: &str = "_readings";
const CALLS: &str = "_tool_calls";
const FAULTS: &str = "_server_faults";
const EVENT: &str = "tech.readings.snapshot";
/// Whose the platform's own readings are.
pub const PLATFORM: &str = "platform";
const KINDS: [&str; 4] = ["server", "database", "portals", "env-keys"];
/// Readings are kept a year and some days, so that a month can be compared with the same one a year earlier.
const KEEP_DAYS: i64 = 400;
/// There are many more calls and errors than readings.
const KEEP_MANY_DAYS: i64 = 100;
/// The followers of an organization's social accounts, one reading per account and day.
pub const FOLLOWERS: &str = "followers";
const ACCOUNT: [&str; 2] = ["marketing.channels.created", "marketing.channels.updated"];
const MOST_ROWS: usize = 1_000;
const MOST_PARTS: usize = 200;
const MOST_NUMBERS: usize = 20;

pub async fn ensure_indexes(db: &Database) -> DbResult<()> {
    let by = [
        (READINGS, doc! { "orgId": 1, "what": 1, "at": 1 }),
        (CALLS, doc! { "at": 1 }),
        (FAULTS, doc! { "at": 1 }),
    ];
    for (name, keys) in by {
        let gone = store::gone_after("endsAt", Duration::ZERO);
        store::coll(db, name)
            .create_indexes([store::index(keys, false), gone])
            .await?;
    }
    Ok(())
}

fn ends(at: i64, days: i64) -> DateTime {
    DateTime::from_millis(at + days * DAY_MS)
}

fn cut(v: &Value, most: usize) -> String {
    let text = v.as_str().unwrap_or_default().trim();
    text.chars().take(most).collect()
}

/// The numbers of a reading by name; anything else is left out.
fn numbers(v: &Value) -> Document {
    let named = |k: &str| k.len() <= 32 && k.chars().all(|c| c.is_ascii_alphanumeric());
    let all = v.as_object().into_iter().flatten();
    all.filter(|(k, _)| named(k))
        .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?.into())))
        .take(MOST_NUMBERS)
        .collect()
}

async fn put(db: &Database, name: &str, id: String, row: Document) -> DbResult<()> {
    store::coll(db, name)
        .replace_one(doc! { "_id": id }, row)
        .upsert(true)
        .await
        .map(|_| ())
}

pub async fn hear(db: &Database, ev: &Envelope) -> DbResult<()> {
    if ev.kind == EVENT && ev.source == "tech" && !ev.org_id.is_empty() {
        return hear_readings(db, ev).await;
    }
    let heard = parse_instant(&ev.occurred_at).unwrap_or_else(store::now);
    if ACCOUNT.contains(&ev.kind.as_str()) && ev.source == "marketing" && !ev.org_id.is_empty() {
        return hear_followers(db, ev, heard).await;
    }
    let (at, until) = (DateTime::from_millis(heard), ends(heard, KEEP_MANY_DAYS));
    let values = &ev.data["values"];
    if ev.kind == format!("{}.mcp-calls.created", ev.source) {
        let Some(took) = values["ms"].as_f64() else {
            return Ok(());
        };
        let row = doc! {
            "at": at, "endsAt": until, "portal": &ev.source, "name": cut(&values["tool"], 64),
            "ms": took, "ok": values["ok"] == true,
        };
        return put(db, CALLS, ev.id.clone(), row).await;
    }
    if ev.kind == format!("{}.server-errors.created", ev.source) {
        let errors = values["errors"].as_array().into_iter().flatten();
        for (i, e) in errors.take(10).enumerate() {
            let row = doc! {
                "at": at, "endsAt": until, "portal": &ev.source, "name": cut(&e["name"], 64),
                "place": cut(&e["component"], 120),
            };
            put(db, FAULTS, format!("{}|{i}", ev.id), row).await?;
        }
    }
    Ok(())
}

/// The last telling of a day is the one that is kept.
async fn hear_followers(db: &Database, ev: &Envelope, heard: i64) -> DbResult<()> {
    let (Some(id), Some(n)) = (
        ev.data["id"].as_str(),
        ev.data["values"][FOLLOWERS].as_f64(),
    ) else {
        return Ok(());
    };
    let day = crate::period::day_key(heard, 0);
    let key = format!("{}|{FOLLOWERS}|{id}|{day}", ev.org_id);
    let rows = store::coll(db, READINGS);
    let later = doc! { "_id": &key, "at": { "$gt": DateTime::from_millis(heard) } };
    if rows.find_one(later).await?.is_some() {
        return Ok(());
    }
    let one = doc! {
        "orgId": &ev.org_id, "what": FOLLOWERS, "at": DateTime::from_millis(heard), "endsAt": ends(heard, KEEP_DAYS),
        "v": {}, "parts": [{ "name": id, "v": { FOLLOWERS: n } }],
    };
    put(db, READINGS, key, one).await
}

async fn hear_readings(db: &Database, ev: &Envelope) -> DbResult<()> {
    let what = ev.data["what"].as_str().unwrap_or_default();
    if !KINDS.contains(&what) {
        return Ok(());
    }
    let rows = ev.data["rows"].as_array().into_iter().flatten();
    for row in rows.take(MOST_ROWS) {
        let Some(at) = row["at"].as_str().and_then(parse_instant) else {
            continue;
        };
        let parts = row["parts"].as_array().into_iter().flatten();
        let parts: Vec<Document> = parts
            .take(MOST_PARTS)
            .map(|p| doc! { "name": cut(&p["name"], 120), "v": numbers(&p["v"]) })
            .collect();
        let one = doc! {
            "orgId": &ev.org_id, "what": what, "at": DateTime::from_millis(at), "endsAt": ends(at, KEEP_DAYS),
            "v": numbers(&row["v"]), "parts": parts,
        };
        put(db, READINGS, format!("{}|{what}|{at}", ev.org_id), one).await?;
    }
    Ok(())
}

pub type Numbers = HashMap<String, f64>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub at: i64,
    pub v: Numbers,
    pub parts: Vec<(String, Numbers)>,
}

fn numbers_of(d: &Document) -> Numbers {
    let v = d.get_document("v").into_iter().flatten();
    v.filter_map(|(k, n)| Some((k.clone(), n.as_f64()?)))
        .collect()
}

async fn rows(
    db: &Database,
    name: &str,
    (from, to): (i64, i64),
    mut filter: Document,
) -> DbResult<Vec<Document>> {
    let span = doc! { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) };
    filter.insert("at", span);
    store::coll(db, name)
        .find(filter)
        .sort(doc! { "at": 1 })
        .limit(store::MAX_ROWS)
        .await?
        .try_collect()
        .await
}

/// The readings of one kind in `[from, to)`, the oldest first.
pub async fn between(
    db: &Database,
    org: &str,
    what: &str,
    times: (i64, i64),
) -> DbResult<Vec<Reading>> {
    let all = rows(db, READINGS, times, doc! { "orgId": org, "what": what }).await?;
    let one = |d: &Document| {
        let parts = d.get_array("parts").into_iter().flatten();
        Reading {
            at: ms(d, "at"),
            v: numbers_of(d),
            parts: parts
                .filter_map(|p| p.as_document())
                .map(|p| (s(p, "name"), numbers_of(p)))
                .collect(),
        }
    };
    Ok(all.iter().map(one).collect())
}

/// A tool call, or an error of a server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Happened {
    pub at: i64,
    pub portal: String,
    /// The tool, or the kind of error.
    pub name: String,
    /// The route or the job an error was in.
    pub place: String,
    pub ms: f64,
    pub ok: bool,
}

async fn happened(db: &Database, name: &str, times: (i64, i64)) -> DbResult<Vec<Happened>> {
    let all = rows(db, name, times, Document::new()).await?;
    let one = |d: &Document| Happened {
        at: ms(d, "at"),
        portal: s(d, "portal"),
        name: s(d, "name"),
        place: s(d, "place"),
        ms: d.get_f64("ms").unwrap_or_default(),
        ok: d.get_bool("ok").unwrap_or_default(),
    };
    Ok(all.iter().map(one).collect())
}

pub async fn calls(db: &Database, times: (i64, i64)) -> DbResult<Vec<Happened>> {
    happened(db, CALLS, times).await
}

pub async fn faults(db: &Database, times: (i64, i64)) -> DbResult<Vec<Happened>> {
    happened(db, FAULTS, times).await
}

/// The first reading there is of a kind.
pub async fn since(db: &Database, org: &str, what: &str) -> DbResult<Option<i64>> {
    let first = store::coll(db, READINGS)
        .find_one(doc! { "orgId": org, "what": what })
        .sort(doc! { "at": 1 })
        .await?;
    Ok(first.map(|d| ms(&d, "at")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_numbers_by_plain_names() {
        let v = json!({ "cpu": 12.5, "up": null, "$bad": 1, "name": "x", "n": 3 });
        assert_eq!(numbers(&v), doc! { "cpu": 12.5, "n": 3.0 });
        assert!(numbers(&json!([1])).is_empty());
        assert_eq!(cut(&json!("  abcdef "), 3), "abc");
    }
}
