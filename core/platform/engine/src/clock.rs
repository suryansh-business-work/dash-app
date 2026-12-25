//! Times as the organization's people read them, many at once, for screens the server writes itself (the phone app's).
//! The zone is the one of Admin's settings; without one it is India's, like [`crate::ai::DEFAULT_OFFSET`].

use crate::calendar::day_label;
use crate::error::ApiResult;
use crate::i18n::FORMATS;
use crate::records::Records;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use std::collections::HashMap;

const USUAL: &str = "+05:30";

pub struct Clock<'a> {
    records: &'a Records,
    zone: String,
}

/// Instants (RFC 3339) and what the clock showed at them.
#[derive(Default)]
pub struct Times(HashMap<String, String>);

impl Times {
    /// `YYYY-MM-DD HH:MM`; empty for a time that is not known.
    pub fn local(&self, at: &str) -> &str {
        self.0.get(at).map_or("", String::as_str)
    }

    /// "Fri 25 Dec, 3:30 PM"; a plain day gives "Fri 25 Dec".
    pub fn label(&self, at: &str) -> String {
        if at.len() == 10 {
            day_label(at)
        } else {
            label(self.local(at))
        }
    }
}

/// "3:30 PM" of `15:30`.
pub fn hour(time: &str) -> String {
    let Some((h, m)) = time.split_once(':') else {
        return String::new();
    };
    let h: u32 = h.parse().unwrap_or(0);
    let half = if h < 12 { "AM" } else { "PM" };
    let twelve = if h.is_multiple_of(12) { 12 } else { h % 12 };
    format!("{twelve}:{m} {half}")
}

/// "Fri 25 Dec, 3:30 PM" of `2026-12-25 15:30`.
pub fn label(local: &str) -> String {
    match local.split_once(' ') {
        Some((day, time)) => format!("{}, {}", day_label(day), hour(time)),
        None => String::new(),
    }
}

impl<'a> Clock<'a> {
    pub async fn of(records: &'a Records, org: &str) -> ApiResult<Self> {
        let set = records
            .db
            .collection::<Document>(FORMATS)
            .find_one(doc! { "_id": org })
            .await?;
        let zone = set
            .as_ref()
            .and_then(|d| d.get_str("timeZone").ok())
            .map(str::trim)
            .filter(|z| !z.is_empty())
            .unwrap_or(USUAL);
        Ok(Self {
            records,
            zone: zone.to_owned(),
        })
    }

    /// What the clock shows at every one of `at`, in one query.
    pub async fn read<'t>(&self, at: impl IntoIterator<Item = &'t str>) -> ApiResult<Times> {
        let rows: Vec<Document> = at
            .into_iter()
            .filter(|t| t.len() > 10)
            .map(|t| doc! { "at": t })
            .collect();
        if rows.is_empty() {
            return Ok(Times::default());
        }
        let date = doc! { "$dateFromString": { "dateString": "$at", "onError": null } };
        let text = doc! { "$dateToString": { "date": date, "format": "%Y-%m-%d %H:%M", "timezone": &self.zone, "onNull": "" } };
        let found: Vec<Document> = self
            .records
            .db
            .aggregate([
                doc! { "$documents": rows },
                doc! { "$project": { "at": 1, "text": text } },
            ])
            .await?
            .try_collect()
            .await?;
        let of = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
        Ok(Times(
            found.iter().map(|d| (of(d, "at"), of(d, "text"))).collect(),
        ))
    }

    /// The clock now: `YYYY-MM-DD HH:MM`.
    pub async fn now(&self) -> ApiResult<String> {
        let now = crate::kit::stamp(crate::kit::now_ms());
        Ok(self.read([now.as_str()]).await?.local(&now).to_owned())
    }

    /// The instant (RFC 3339) of a day and a time on this clock; None when they are not real ones.
    pub async fn at(&self, day: &str, time: &str) -> ApiResult<Option<String>> {
        let text = format!("{}T{}:00", day.trim(), time.trim());
        if text.len() != 19 {
            return Ok(None);
        }
        let date = doc! { "$dateFromString": { "dateString": text, "timezone": &self.zone, "onError": null } };
        let mut found: Vec<Document> = self
            .records
            .db
            .aggregate([
                doc! { "$documents": [doc! { "x": 1 }] },
                doc! { "$project": { "at": date } },
            ])
            .await?
            .try_collect()
            .await?;
        Ok(found
            .pop()
            .and_then(|d| d.get_datetime("at").ok().copied())
            .map(|d| crate::kit::stamp(d.timestamp_millis())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_people_say_them() {
        for (time, said) in [
            ("00:05", "12:05 AM"),
            ("09:30", "9:30 AM"),
            ("12:00", "12:00 PM"),
            ("15:30", "3:30 PM"),
            ("", ""),
        ] {
            assert_eq!(hour(time), said);
        }
        assert_eq!(label("2026-12-25 15:30"), "Fri 25 Dec, 3:30 PM");
        assert_eq!(label(""), "");
        assert_eq!(Times::default().label("2026-12-25"), "Fri 25 Dec");
        assert_eq!(Times::default().label("2026-12-25T10:00:00Z"), "");
    }
}
