//! Who the tracked people are: the name, email and phone number an organization's own app sends with the id it signs
//! somebody in with. Kept only while the organization says so in its tracking settings (off from the start), shown only
//! to who may look at single people, and deleted with the rest of somebody's data. Events never carry any of it.

use crate::ingest::Identity;
use crate::period::DAY_MS;
use crate::settings::{self, Settings};
use crate::store;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, Regex, doc};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub const KNOWN: &str = "_known_people";
/// The most people one search finds; a longer needle finds fewer.
const MAX_FOUND: i64 = 5_000;

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, KNOWN)
        .create_index(store::index(doc! { "orgId": 1, "person": 1 }, true))
        .await
        .map(|_| ())
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// Keeps what the app said about `person`; a part it left out stays as it was.
pub async fn keep(
    db: &Database,
    org: &str,
    person: &str,
    who: &Identity,
) -> Result<(), mongodb::error::Error> {
    let mut set = doc! { "seenAt": DateTime::now() };
    for (key, v) in [
        ("name", &who.name),
        ("email", &who.email),
        ("phone", &who.phone),
    ] {
        if !v.is_empty() {
            set.insert(key, v);
        }
    }
    if !who.phone.is_empty() {
        set.insert("digits", digits(&who.phone));
    }
    store::coll(db, KNOWN)
        .update_one(
            doc! { "orgId": org, "person": person },
            doc! { "$set": set, "$setOnInsert": { "_id": store::uuid_like() } },
        )
        .upsert(true)
        .await
        .map(|_| ())
}

/// Text to look for as it was typed, in any case.
fn holds(text: &str) -> Bson {
    let pattern = text
        .chars()
        .take(100)
        .flat_map(|c| {
            let plain = c.is_alphanumeric() || c == ' ';
            (!plain).then_some('\\').into_iter().chain([c])
        })
        .collect();
    Bson::RegularExpression(Regex {
        pattern,
        options: "i".into(),
    })
}

/// The ids of everybody whose name, email or phone number has `needle` in it.
pub async fn find(
    db: &Database,
    org: &str,
    needle: &str,
) -> Result<HashSet<String>, mongodb::error::Error> {
    if needle.is_empty() || !settings::load(db, org).await?.keep_names {
        return Ok(HashSet::new());
    }
    let mut ways = vec![
        doc! { "name": holds(needle) },
        doc! { "email": holds(needle) },
    ];
    // A phone number however it was typed: +49 (30) 123 456.
    let number = digits(needle);
    if number.len() >= 3 && !needle.chars().any(char::is_alphabetic) {
        ways.push(doc! { "digits": holds(&number) });
    }
    let rows: Vec<Document> = store::coll(db, KNOWN)
        .find(doc! { "orgId": org, "$or": ways })
        .projection(doc! { "person": 1 })
        .limit(MAX_FOUND)
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(|d| store::s(d, "person")).collect())
}

/// What is known of these people, by their id.
pub async fn of(
    db: &Database,
    org: &str,
    people: &[String],
) -> Result<HashMap<String, Value>, mongodb::error::Error> {
    if people.is_empty() || !settings::load(db, org).await?.keep_names {
        return Ok(HashMap::new());
    }
    let rows: Vec<Document> = store::coll(db, KNOWN)
        .find(doc! { "orgId": org, "person": { "$in": people } })
        .await?
        .try_collect()
        .await?;
    let told = |d: &Document| json!({ "name": store::s(d, "name"), "email": store::s(d, "email"), "phone": store::s(d, "phone") });
    Ok(rows
        .iter()
        .map(|d| (store::s(d, "person"), told(d)))
        .collect())
}

pub async fn count(db: &Database, org: &str, person: &str) -> Result<u64, mongodb::error::Error> {
    store::coll(db, KNOWN)
        .count_documents(doc! { "orgId": org, "person": person })
        .await
}

pub async fn forget(db: &Database, org: &str, person: &str) -> Result<u64, mongodb::error::Error> {
    let gone = store::coll(db, KNOWN)
        .delete_one(doc! { "orgId": org, "person": person })
        .await?;
    Ok(gone.deleted_count)
}

/// Deletes everybody once the organization no longer keeps names, else who was not seen for as long as events are kept.
pub async fn sweep(
    db: &Database,
    org: &str,
    s: &Settings,
    now: i64,
) -> Result<(), mongodb::error::Error> {
    let mut f = doc! { "orgId": org };
    if s.keep_names {
        let Some(days) = s.retention_days else {
            return Ok(());
        };
        let cutoff = DateTime::from_millis(now - days * DAY_MS);
        f.insert("seenAt", doc! { "$lt": cutoff });
    }
    store::coll(db, KNOWN).delete_many(f).await.map(|_| ())
}
