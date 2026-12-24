//! How far each person got in each learning: the second they stopped at, and whether they finished. One row for a
//! person and a learning, kept apart from the learning itself (`_learning_progress`). Staff are known by their email,
//! help page visitors by the hash of the key their browser keeps. A video counts as finished from nine tenths on, and
//! stays finished until the person says otherwise or starts it again.

use crate::rules::now_ms;
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::HashMap;

const PROGRESS: &str = "_learning_progress";
/// A video with no known length stops counting seconds here.
const LONGEST: f64 = 86_400.0;

/// What is kept for one person and one learning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub position_sec: i64,
    pub done: bool,
    /// When it last moved, in milliseconds.
    pub at: i64,
}

impl Progress {
    /// Where watching starts again: the beginning of a finished video.
    pub fn resume(&self) -> i64 {
        if self.done { 0 } else { self.position_sec }
    }

    /// 0 to 100; a finished video is 100, one that is not never reaches it.
    pub fn percent(&self, length: i64) -> i64 {
        if self.done {
            100
        } else if length > 0 {
            (self.position_sec * 100 / length).clamp(0, 99)
        } else {
            0
        }
    }

    /// Whether it was started and not finished.
    pub fn started(&self) -> bool {
        !self.done && self.position_sec > 0
    }

    pub fn json(&self, length: i64) -> Value {
        json!({
            "positionSec": self.position_sec, "resumeSec": self.resume(), "percent": self.percent(length),
            "done": self.done, "updatedAt": crate::rules::iso(self.at),
        })
    }
}

/// The person is at `position` seconds of a video `length` seconds long (0 when not known); `done` is what they said.
#[allow(clippy::cast_possible_truncation)]
pub fn advance(
    before: Option<&Progress>,
    position: f64,
    done: Option<bool>,
    length: i64,
    now: i64,
) -> Progress {
    #[allow(clippy::cast_precision_loss)]
    let top = if length > 0 { length as f64 } else { LONGEST };
    let at = position.round().clamp(0.0, top) as i64;
    let finished = length > 0 && at * 10 >= length * 9;
    Progress {
        position_sec: at,
        done: done.unwrap_or_else(|| before.is_some_and(|b| b.done) || finished),
        at: now,
    }
}

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(PROGRESS)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "who": 1 })
        .build();
    let made = rows(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

fn id_of(org: &str, who: &str, learning: &str) -> String {
    format!("{org}|{who}|{learning}")
}

fn read(d: &Document) -> Option<(String, Progress)> {
    Some((
        d.get_str("learning").ok()?.to_owned(),
        Progress {
            position_sec: d.get_i64("positionSec").unwrap_or(0),
            done: d.get_bool("done").unwrap_or(false),
            at: d.get_i64("at").unwrap_or(0),
        },
    ))
}

/// Everything one person has watched, by learning.
pub async fn of_person(
    records: &Records,
    org: &str,
    who: &str,
) -> ApiResult<HashMap<String, Progress>> {
    let mut cursor = rows(records)
        .find(doc! { "orgId": org, "who": who })
        .await?;
    let mut out = HashMap::new();
    while cursor.advance().await? {
        out.extend(read(&cursor.deserialize_current()?));
    }
    Ok(out)
}

/// What everyone of the organization has watched: by person, then by learning.
pub async fn of_everyone(
    records: &Records,
    org: &str,
) -> ApiResult<HashMap<String, HashMap<String, Progress>>> {
    let mut cursor = rows(records).find(doc! { "orgId": org }).await?;
    let mut out: HashMap<String, HashMap<String, Progress>> = HashMap::new();
    while cursor.advance().await? {
        let row = cursor.deserialize_current()?;
        let who = row.get_str("who").unwrap_or_default().to_owned();
        out.entry(who).or_default().extend(read(&row));
    }
    Ok(out)
}

pub async fn get(
    records: &Records,
    org: &str,
    who: &str,
    learning: &str,
) -> ApiResult<Option<Progress>> {
    let found = rows(records)
        .find_one(doc! { "_id": id_of(org, who, learning) })
        .await?;
    Ok(found.as_ref().and_then(read).map(|(_, p)| p))
}

pub async fn put(
    records: &Records,
    org: &str,
    who: &str,
    learning: &str,
    p: &Progress,
) -> ApiResult<()> {
    let row = doc! {
        "_id": id_of(org, who, learning), "orgId": org, "who": who, "learning": learning,
        "positionSec": p.position_sec, "done": p.done, "at": p.at,
    };
    rows(records)
        .replace_one(doc! { "_id": id_of(org, who, learning) }, row)
        .upsert(true)
        .await?;
    Ok(())
}

/// Starts a learning again: what was watched is forgotten.
pub async fn reset(records: &Records, org: &str, who: &str, learning: &str) -> ApiResult<()> {
    rows(records)
        .delete_one(doc! { "_id": id_of(org, who, learning) })
        .await?;
    Ok(())
}

/// A learning that is deleted takes what was watched of it along.
pub async fn forget(records: &Records, org: &str, learning: &str) -> ApiResult<()> {
    rows(records)
        .delete_many(doc! { "orgId": org, "learning": learning })
        .await?;
    Ok(())
}

/// The progress a save at this moment makes; `before` is what was kept.
pub fn moved(
    before: Option<&Progress>,
    position: f64,
    done: Option<bool>,
    length: i64,
) -> Progress {
    advance(before, position, done, length, now_ms())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_is_kept_inside_the_video() {
        assert_eq!(advance(None, 12.4, None, 100, 5).position_sec, 12);
        assert_eq!(advance(None, 500.0, Some(false), 100, 5).position_sec, 100);
        assert_eq!(advance(None, -3.0, None, 100, 5).position_sec, 0);
        assert_eq!(advance(None, 1e9, None, 0, 5).position_sec, 86_400);
    }

    #[test]
    fn nine_tenths_finish_a_video_and_it_stays_finished() {
        let early = advance(None, 50.0, None, 100, 1);
        assert!(!early.done);
        let late = advance(Some(&early), 90.0, None, 100, 2);
        assert!(late.done);
        let back = advance(Some(&late), 10.0, None, 100, 3);
        assert!(back.done, "going back does not undo it");
        assert!(
            !advance(Some(&late), 10.0, Some(false), 100, 4).done,
            "unless the person says so"
        );
        assert!(advance(None, 1.0, Some(true), 100, 5).done);
        assert!(
            !advance(None, 99.0, None, 0, 5).done,
            "no length, no finishing by position"
        );
    }

    #[test]
    fn percent_and_resume_follow_the_state() {
        let p = Progress {
            position_sec: 30,
            done: false,
            at: 1,
        };
        assert_eq!((p.percent(120), p.resume(), p.started()), (25, 30, true));
        assert_eq!(p.percent(0), 0);
        let nearly = Progress {
            position_sec: 120,
            done: false,
            at: 1,
        };
        assert_eq!(nearly.percent(120), 99);
        let done = Progress {
            position_sec: 118,
            done: true,
            at: 1,
        };
        assert_eq!(
            (done.percent(120), done.resume(), done.started()),
            (100, 0, false)
        );
        assert_eq!(done.json(120)["done"], true);
        let nothing = Progress {
            position_sec: 0,
            done: false,
            at: 1,
        };
        assert!(!nothing.started());
    }
}
