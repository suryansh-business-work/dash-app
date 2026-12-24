//! Where a meeting's parts are kept: the notes, the transcript lines, the recorded parts and the activity trail, each
//! in a collection of its own with the organization and the meeting on every document. Only the Note Taker's routes
//! and tools read them. The meeting record itself changes through [`change`], which retries when somebody else wrote
//! first.

use super::notes::Notes;
use super::transcript::{Line, MAX_LINES, escape_regex};
use crate::desk::clash;
use crate::util::iso;
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, Regex, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MEETINGS: &str = "meetings";
const NOTES: &str = "_notetaker_notes";
const LINES: &str = "_notetaker_lines";
const PARTS: &str = "_notetaker_parts";
const ACTIVITY: &str = "_notetaker_activity";
const SHARES: &str = "_notetaker_shares";
/// Who the system's own steps are written as.
pub const ACTOR: &str = "notetaker@dashapp.cloud";
/// The most activity entries of one meeting that are read.
const ACTIVITY_MAX: i64 = 500;

fn coll(records: &Records, name: &str) -> mongodb::Collection<Document> {
    records.db.collection(name)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let keys = |d: Document| IndexModel::builder().keys(d).build();
    records
        .coll(MEETINGS)
        .create_indexes([
            keys(doc! { "orgId": 1, "values.status": 1, "values.scheduledAt": 1 }),
            keys(doc! { "orgId": 1, "values.owner": 1, "values.status": 1 }),
        ])
        .await?;
    coll(records, LINES)
        .create_index(keys(doc! { "orgId": 1, "meeting": 1, "seg": 1, "n": 1 }))
        .await?;
    coll(records, PARTS)
        .create_index(keys(doc! { "orgId": 1, "meeting": 1, "index": 1 }))
        .await?;
    coll(records, ACTIVITY)
        .create_index(keys(doc! { "orgId": 1, "meeting": 1, "at": -1 }))
        .await?;
    coll(records, SHARES)
        .create_index(keys(doc! { "orgId": 1, "emails": 1 }))
        .await?;
    Ok(())
}

/* ------------------------------ the record ------------------------------ */

/// A live meeting of the organization, or why not.
pub async fn meeting(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MEETINGS, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("That meeting no longer exists."))
}

/// Changes a meeting: `f` sees the meeting as it is now and answers what to change (nothing: leave it). When somebody
/// else saved first the meeting is read again and `f` decides again, so a step never works from an old state.
pub async fn change<F>(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
    mut f: F,
) -> ApiResult<RecordView>
where
    F: FnMut(&RecordView) -> ApiResult<Map<String, Value>>,
{
    for _ in 0..6 {
        let current = meeting(records, org, id).await?;
        let changes = f(&current)?;
        if changes.is_empty() {
            return Ok(current);
        }
        let mut values = current.values.clone();
        values.extend(changes);
        match records
            .update(
                org,
                MEETINGS,
                id,
                &values,
                current.version,
                &Actor::person(by),
            )
            .await?
        {
            Outcome::Done(v) => return Ok(v),
            Outcome::Conflict(_) => {}
            Outcome::NotFound => return Err(ApiError::not_found("That meeting no longer exists.")),
        }
    }
    Err(clash(
        "This meeting was changed a moment ago. Reload it and try again.",
    ))
}

/* ------------------------------- activity -------------------------------- */

/// Writes a step of the meeting's trail; best effort, a lost entry never stops the work.
pub async fn log(records: &Records, org: &str, meeting: &str, by: &str, action: &str, note: &str) {
    let note: String = note.chars().take(500).collect();
    let _ = coll(records, ACTIVITY)
        .insert_one(doc! { "orgId": org, "meeting": meeting, "at": DateTime::now(), "action": action, "by": by, "note": note })
        .await;
}

/// The trail, newest first.
pub async fn activity(records: &Records, org: &str, meeting: &str) -> ApiResult<Vec<Value>> {
    let mut rows = coll(records, ACTIVITY)
        .find(doc! { "orgId": org, "meeting": meeting })
        .sort(doc! { "at": -1 })
        .limit(ACTIVITY_MAX)
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let at = d.get_datetime("at").map_or(0, |t| t.timestamp_millis());
        out.push(json!({ "at": iso(at), "action": d.get_str("action").unwrap_or_default(),
            "by": d.get_str("by").unwrap_or_default(), "note": d.get_str("note").unwrap_or_default() }));
    }
    Ok(out)
}

/* --------------------------------- notes --------------------------------- */

pub async fn read_notes(records: &Records, org: &str, meeting: &str) -> ApiResult<Option<Notes>> {
    let found = coll(records, NOTES)
        .find_one(doc! { "_id": meeting, "orgId": org })
        .await?;
    Ok(found
        .and_then(|d| d.get_document("notes").ok().cloned())
        .and_then(|n| mongodb::bson::from_document(n).ok()))
}

pub async fn save_notes(
    records: &Records,
    org: &str,
    meeting: &str,
    notes: &Notes,
    by: &str,
) -> ApiResult<()> {
    let body = mongodb::bson::to_document(notes).map_err(|e| ApiError::internal(&e))?;
    coll(records, NOTES)
        .replace_one(
            doc! { "_id": meeting },
            doc! { "_id": meeting, "orgId": org, "notes": body, "by": by, "at": DateTime::now() },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/* --------------------------------- sharing -------------------------------- */

/// The people a meeting is shared with.
pub async fn read_shares(records: &Records, org: &str, meeting: &str) -> ApiResult<Vec<String>> {
    let found = coll(records, SHARES)
        .find_one(doc! { "_id": meeting, "orgId": org })
        .await?;
    Ok(found
        .and_then(|d| d.get_array("emails").ok().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|b| b.as_str().map(str::to_owned))
        .collect())
}

/// Replaces the people a meeting is shared with; nobody removes the entry.
pub async fn save_shares(
    records: &Records,
    org: &str,
    meeting: &str,
    emails: &[String],
    by: &str,
) -> ApiResult<()> {
    let all = coll(records, SHARES);
    if emails.is_empty() {
        all.delete_one(doc! { "_id": meeting, "orgId": org })
            .await?;
        return Ok(());
    }
    all.replace_one(
        doc! { "_id": meeting },
        doc! { "_id": meeting, "orgId": org, "emails": emails, "by": by, "at": DateTime::now() },
    )
    .upsert(true)
    .await?;
    Ok(())
}

/// The meetings somebody shared with this person.
pub async fn shared_with(records: &Records, org: &str, email: &str) -> ApiResult<Vec<String>> {
    let mut rows = coll(records, SHARES)
        .find(doc! { "orgId": org, "emails": email.to_lowercase() })
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        if let Ok(id) = rows.deserialize_current()?.get_str("_id") {
            out.push(id.to_owned());
        }
    }
    Ok(out)
}

/* -------------------------------- transcript ------------------------------ */

fn line_doc(org: &str, meeting: &str, l: &Line) -> ApiResult<Document> {
    let mut d = mongodb::bson::to_document(l).map_err(|e| ApiError::internal(&e))?;
    d.insert("orgId", org);
    d.insert("meeting", meeting);
    Ok(d)
}

fn line_of(d: &Document) -> Option<Line> {
    mongodb::bson::from_document(d.clone()).ok()
}

/// Gives every line of `from` the name `to`; answers how many lines.
pub async fn rename_speaker(
    records: &Records,
    org: &str,
    meeting: &str,
    from: &str,
    to: &str,
) -> ApiResult<u64> {
    let done = coll(records, LINES)
        .update_many(
            doc! { "orgId": org, "meeting": meeting, "speaker": from },
            doc! { "$set": { "speaker": to } },
        )
        .await?;
    Ok(done.matched_count)
}

/// Replaces every line of the meeting.
pub async fn replace_lines(
    records: &Records,
    org: &str,
    meeting: &str,
    lines: &[Line],
) -> ApiResult<()> {
    let all = coll(records, LINES);
    all.delete_many(doc! { "orgId": org, "meeting": meeting })
        .await?;
    let docs: Vec<Document> = lines
        .iter()
        .map(|l| line_doc(org, meeting, l))
        .collect::<ApiResult<_>>()?;
    if !docs.is_empty() {
        all.insert_many(docs).await?;
    }
    Ok(())
}

/// One recorded part of a meeting, as the worker reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub index: i64,
    pub start_ms: i64,
    pub seconds: f64,
    /// `done` (its lines are here) or `failed`.
    pub status: String,
    /// The worker still holds its audio.
    pub audio_kept: bool,
    pub done_at: i64,
    pub error: String,
}

/// Keeps a part and its lines (instead of those it sent before); answers how many lines the meeting has now.
pub async fn put_part(
    records: &Records,
    org: &str,
    meeting: &str,
    part: &Part,
    lines: &[Line],
) -> ApiResult<u64> {
    let all = coll(records, LINES);
    all.delete_many(doc! { "orgId": org, "meeting": meeting, "seg": part.index })
        .await?;
    let docs: Vec<Document> = lines
        .iter()
        .map(|l| line_doc(org, meeting, l))
        .collect::<ApiResult<_>>()?;
    if !docs.is_empty() {
        all.insert_many(docs).await?;
    }
    let mut body = mongodb::bson::to_document(part).map_err(|e| ApiError::internal(&e))?;
    body.insert("orgId", org);
    body.insert("meeting", meeting);
    coll(records, PARTS)
        .replace_one(doc! { "_id": format!("{meeting}:{}", part.index) }, body)
        .upsert(true)
        .await?;
    Ok(count_lines(records, org, meeting).await?)
}

pub async fn parts(records: &Records, org: &str, meeting: &str) -> ApiResult<Vec<Part>> {
    let mut rows = coll(records, PARTS)
        .find(doc! { "orgId": org, "meeting": meeting })
        .sort(doc! { "index": 1 })
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        if let Ok(p) = mongodb::bson::from_document::<Part>(rows.deserialize_current()?) {
            out.push(p);
        }
    }
    Ok(out)
}

/// Parts that still have audio at the worker, over every meeting of the organization.
pub async fn parts_with_audio(records: &Records, org: &str) -> ApiResult<Vec<(String, Part)>> {
    let mut rows = coll(records, PARTS)
        .find(doc! { "orgId": org, "audioKept": true })
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let meeting = d.get_str("meeting").unwrap_or_default().to_owned();
        if let Ok(p) = mongodb::bson::from_document::<Part>(d) {
            out.push((meeting, p));
        }
    }
    Ok(out)
}

pub async fn audio_gone(records: &Records, org: &str, meeting: &str, index: i64) -> ApiResult<()> {
    coll(records, PARTS)
        .update_one(
            doc! { "_id": format!("{meeting}:{index}"), "orgId": org },
            doc! { "$set": { "audioKept": false } },
        )
        .await?;
    Ok(())
}

pub async fn count_lines(
    records: &Records,
    org: &str,
    meeting: &str,
) -> mongodb::error::Result<u64> {
    coll(records, LINES)
        .count_documents(doc! { "orgId": org, "meeting": meeting })
        .await
}

fn sorted() -> Document {
    doc! { "seg": 1, "n": 1 }
}

/// A page of lines, those that contain `search` (any case, in the words or in the speaker's name) when there is one.
pub async fn page_lines(
    records: &Records,
    org: &str,
    meeting: &str,
    search: &str,
    page: u64,
    size: i64,
) -> ApiResult<(Vec<Line>, u64)> {
    let mut filter = doc! { "orgId": org, "meeting": meeting };
    let search = search.trim();
    if !search.is_empty() {
        let like = Regex {
            pattern: escape_regex(&search.chars().take(100).collect::<String>()),
            options: "i".into(),
        };
        filter.insert(
            "$or",
            vec![doc! { "text": like.clone() }, doc! { "speaker": like }],
        );
    }
    let all = coll(records, LINES);
    let total = all.count_documents(filter.clone()).await?;
    let mut rows = all
        .find(filter)
        .sort(sorted())
        .skip(page * u64::try_from(size).unwrap_or(0))
        .limit(size)
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        out.extend(line_of(&rows.deserialize_current()?));
    }
    Ok((out, total))
}

/// Every line, in order (at most [`MAX_LINES`]).
pub async fn all_lines(records: &Records, org: &str, meeting: &str) -> ApiResult<Vec<Line>> {
    let mut rows = coll(records, LINES)
        .find(doc! { "orgId": org, "meeting": meeting })
        .sort(sorted())
        .limit(i64::try_from(MAX_LINES).unwrap_or(i64::MAX))
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        out.extend(line_of(&rows.deserialize_current()?));
    }
    Ok(out)
}

/// Removes the transcript lines and the parts' records (the notes stay).
pub async fn purge_transcript(records: &Records, org: &str, meeting: &str) -> ApiResult<()> {
    let by = doc! { "orgId": org, "meeting": meeting };
    coll(records, LINES).delete_many(by.clone()).await?;
    coll(records, PARTS).delete_many(by).await?;
    Ok(())
}

/// Removes everything kept apart for the meeting.
pub async fn purge_all(records: &Records, org: &str, meeting: &str) -> ApiResult<()> {
    purge_transcript(records, org, meeting).await?;
    super::deliveries::forget(records, org, meeting).await?;
    coll(records, NOTES)
        .delete_one(doc! { "_id": meeting, "orgId": org })
        .await?;
    coll(records, ACTIVITY)
        .delete_many(doc! { "orgId": org, "meeting": meeting })
        .await?;
    coll(records, SHARES)
        .delete_one(doc! { "_id": meeting, "orgId": org })
        .await?;
    Ok(())
}

/// Meetings whose lines were last written before `before_ms` and that still have some.
pub async fn meetings_with_lines(records: &Records, org: &str) -> ApiResult<Vec<String>> {
    let found = coll(records, LINES)
        .distinct("meeting", doc! { "orgId": org })
        .await?;
    Ok(found
        .into_iter()
        .filter_map(|b| {
            if let Bson::String(s) = b {
                Some(s)
            } else {
                None
            }
        })
        .collect())
}
