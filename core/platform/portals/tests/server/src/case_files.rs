//! Deleting a test case takes its files with it. The files of a case are pictures and documents that only it uses, so
//! when it is deleted they are removed from the store at once and the Uploads portal is told, with the reason. A file
//! that another record of this portal still holds (a second case, a bug) stays. The reason is kept with the names of
//! the files in `case_deletions`.
//!
//! The same happens when a case is deleted any other way (the generic API, an AI client, a bulk delete): the portal
//! hears `tests.cases.deleted` and releases the files then, with a plain reason.

use crate::util::{Who, field, live, text};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::def::FieldType;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::files;
use portal_engine::records::{Outcome, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

pub const DELETIONS: &str = "case_deletions";
/// What an event of a deleted case says when nobody gave a reason.
const PLAIN: &str = "The test case was deleted.";

fn deletions(records: &Records) -> Collection<Document> {
    records.db.collection(DELETIONS)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    /// Why, in a few words (3 to 500 characters).
    pub reason: String,
    /// The version the person saw; without it the case as it is now.
    #[serde(default)]
    pub version: Option<i64>,
}

fn reason_of(raw: &str) -> ApiResult<String> {
    let reason = raw.trim();
    match reason.chars().count() {
        0..=2 => Err(field("reason", "Say why in a few words.")),
        3..=500 => Ok(reason.to_owned()),
        _ => Err(field("reason", "Use at most 500 characters.")),
    }
}

/// The id and name of every file in the `file` fields of these values.
pub fn files_in(
    records: &Records,
    values: &serde_json::Map<String, Value>,
) -> Vec<(String, String)> {
    let Some(module) = records.def.module("cases") else {
        return Vec::new();
    };
    let mut found: Vec<(String, String)> = Vec::new();
    for f in module.fields.iter().filter(|f| f.kind == FieldType::File) {
        for file in values
            .get(&f.key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(id) = file["id"].as_str()
                && !found.iter().any(|(known, _)| known == id)
            {
                found.push((
                    id.to_owned(),
                    file["name"].as_str().unwrap_or("file").to_owned(),
                ));
            }
        }
    }
    found
}

/// The files of `ids` that some other record of this portal still holds.
async fn held_elsewhere(
    records: &Records,
    org: &str,
    case: &str,
    ids: &[String],
) -> ApiResult<HashSet<String>> {
    let mut held = HashSet::new();
    for module in &records.def.modules {
        for f in module.fields.iter().filter(|f| f.kind == FieldType::File) {
            let path = format!("values.{}.id", f.key);
            let mut find =
                doc! { "orgId": org, "deletedAt": Bson::Null, path.as_str(): { "$in": ids } };
            if module.id == "cases" {
                find.insert("_id", doc! { "$ne": case });
            }
            let found = records
                .coll(&module.id)
                .distinct(path.as_str(), find)
                .await?;
            held.extend(found.iter().filter_map(|b| b.as_str().map(str::to_owned)));
        }
    }
    Ok(held)
}

/// Tells the Uploads portal that a file is gone, and why.
async fn tell(
    records: &Records,
    org: &str,
    id: &str,
    name: &str,
    by: &str,
    reason: &str,
) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let ev = Envelope::new(
        "tests.files.deleted",
        "tests",
        org,
        by,
        0,
        json!({ "id": id, "title": name, "changed": [], "source": null, "values": { "name": name, "reason": reason } }),
    );
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    Ok(())
}

/// Removes the files of a deleted case that nothing else holds. Answers `(removed, kept)` as names. A file that is
/// already gone is passed over, so this may run twice for one case.
pub async fn release(
    records: &Records,
    org: &str,
    case: &str,
    files_of: &[(String, String)],
    by: &str,
    reason: &str,
) -> ApiResult<(Vec<String>, Vec<String>)> {
    let ids: Vec<String> = files_of.iter().map(|(id, _)| id.clone()).collect();
    let stored = files::lookup(&records.db, org, &ids).await?;
    let held = held_elsewhere(records, org, case, &ids).await?;
    let bucket = files::bucket(&records.db);
    let (mut removed, mut kept) = (Vec::new(), Vec::new());
    for (id, name) in files_of {
        if !stored.contains_key(id) {
            continue;
        }
        if held.contains(id) {
            kept.push(name.clone());
            continue;
        }
        match bucket.delete(Bson::String(id.clone())).await {
            Ok(()) => {
                tell(records, org, id, name, by, reason).await?;
                removed.push(name.clone());
            }
            // Somebody else removed it a moment ago.
            Err(e) if matches!(*e.kind, mongodb::error::ErrorKind::GridFs(_)) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok((removed, kept))
}

/// Deletes a case with the reason, and takes its files with it.
pub async fn delete(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    input: &Delete,
) -> ApiResult<Value> {
    let reason = reason_of(&input.reason)?;
    let case = live(records, org, "cases", id).await?;
    let files_of = files_in(records, &case.values);
    match records
        .set_deleted(org, "cases", id, true, input.version, &who.actor())
        .await?
    {
        Outcome::Done(_) => {}
        Outcome::Conflict(now) => return Err(ApiError::conflict(now.json())),
        Outcome::NotFound => {
            return Err(ApiError::not_found("This test case was deleted meanwhile."));
        }
    }
    let (removed, kept) = release(records, org, id, &files_of, &who.email, &reason).await?;
    let row = doc! { "_id": uuid::Uuid::new_v4().simple().to_string(), "orgId": org, "caseId": id,
    "title": text(&case.values, "title"), "reason": &reason, "by": &who.email, "at": DateTime::now(),
    "removed": &removed, "kept": &kept };
    deletions(records).insert_one(row).await?;
    Ok(json!({ "deleted": true, "reason": reason, "filesRemoved": removed, "filesKept": kept }))
}

/// The files of a case deleted by any other door.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.kind != "tests.cases.deleted" {
        return Ok(());
    }
    let (Some(case), Some(values)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    let files_of = files_in(records, values);
    release(records, &ev.org_id, case, &files_of, &ev.actor, PLAIN).await?;
    Ok(())
}

/// Why cases were deleted, newest first; at most `limit`.
pub async fn list(records: &Records, org: &str, limit: i64) -> ApiResult<Value> {
    let rows: Vec<Document> = deletions(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "at": -1 })
        .limit(limit.clamp(1, 100))
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|d| {
            let names = |k: &str| -> Vec<&str> {
                d.get_array(k).ok().into_iter().flatten().filter_map(Bson::as_str).collect()
            };
            json!({ "case": d.get_str("caseId").unwrap_or_default(), "title": d.get_str("title").unwrap_or_default(),
                "reason": d.get_str("reason").unwrap_or_default(), "by": d.get_str("by").unwrap_or_default(),
                "at": d.get_datetime("at").ok().map(|t| crate::util::iso(*t)),
                "filesRemoved": names("removed"), "filesKept": names("kept") })
        })
        .collect();
    Ok(json!({ "items": items }))
}
