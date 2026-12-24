//! When people answer live chat: a week of opening hours in a time zone. Outside them a visitor reads the offline
//! message and AI answers instead of people. Without hours, chat is always open.

use crate::rules::{Settings, now_ms};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};

const OFFLINE: &str =
    "We are away right now. Leave your question here and we will answer when we are back.";
const DAY_MINUTES: i64 = 24 * 60;

/// One weekday. Hours that end at or before their start go on past midnight; the same start and end is all day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub open: bool,
    /// `HH:MM`
    pub from: String,
    pub to: String,
}

impl Default for Day {
    fn default() -> Self {
        Self {
            open: true,
            from: "09:00".into(),
            to: "18:00".into(),
        }
    }
}

/// What the Settings page keeps about it (the `chatHours` field of the `settings` record).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hours {
    pub on: bool,
    /// A time zone by its name, `Asia/Kolkata`.
    pub zone: String,
    /// Monday first.
    pub days: Vec<Day>,
    /// What a visitor reads outside the hours.
    pub offline: String,
}

impl Default for Hours {
    fn default() -> Self {
        let day = |n| Day {
            open: n < 5,
            ..Day::default()
        };
        Self {
            on: false,
            zone: "Asia/Kolkata".into(),
            days: (0..7).map(day).collect(),
            offline: OFFLINE.into(),
        }
    }
}

/// What the Settings page sends of it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HoursInput {
    pub chat_hours_on: Option<bool>,
    pub chat_zone: Option<String>,
    pub chat_days: Option<Vec<Day>>,
    pub chat_offline: Option<String>,
}

/// The minutes of `HH:MM` since midnight.
fn minutes(time: &str) -> Option<i64> {
    let (h, m) = time.split_once(':')?;
    let two = |s: &str, most: i64| {
        let n = s.parse::<i64>().ok()?;
        (s.len() == 2 && (0..most).contains(&n)).then_some(n)
    };
    Some(two(h, 24)? * 60 + two(m, 60)?)
}

impl Hours {
    pub fn read(kept: Option<&str>) -> Self {
        kept.and_then(|s| serde_json::from_str::<Self>(s).ok())
            .filter(|h| h.days.len() == 7)
            .unwrap_or_default()
    }

    /// Whether a week with these hours is open on `weekday` (0 is Monday) at `minute` of the day.
    fn is_open(&self, weekday: usize, minute: i64) -> bool {
        let covers = |day: usize, minute: i64| {
            let d = &self.days[day];
            let (Some(from), Some(to)) = (minutes(&d.from), minutes(&d.to)) else {
                return false;
            };
            let end = if to <= from { to + DAY_MINUTES } else { to };
            d.open && (from..end).contains(&minute)
        };
        covers(weekday, minute) || covers((weekday + 6) % 7, minute + DAY_MINUTES)
    }
}

/// `h` with what the page changed. The time zone is checked by [`check_zone`].
pub fn apply(h: &mut Hours, input: &HoursInput, errors: &mut FieldErrors) {
    if let Some(on) = input.chat_hours_on {
        h.on = on;
    }
    if let Some(zone) = input.chat_zone.as_deref().map(str::trim) {
        zone.clone_into(&mut h.zone);
    }
    if let Some(days) = &input.chat_days {
        let timed = |d: &Day| minutes(&d.from).is_some() && minutes(&d.to).is_some();
        if days.len() == 7 && days.iter().all(timed) {
            h.days.clone_from(days);
        } else {
            errors.insert(
                "chatDays".into(),
                "Give every day a start and an end".into(),
            );
        }
    }
    if let Some(words) = input.chat_offline.as_deref().map(str::trim) {
        if words.chars().count() > 500 {
            errors.insert("chatOffline".into(), "Use at most 500 characters".into());
        } else {
            h.offline = if words.is_empty() { OFFLINE } else { words }.to_owned();
        }
    }
}

/// The weekday (0 is Monday) and minute of the day at `ms` in `zone`; MongoDB knows the time zones.
async fn there(records: &Records, zone: &str, ms: i64) -> ApiResult<(usize, i64)> {
    let text = doc! { "$dateToString": { "date": DateTime::from_millis(ms), "format": "%u %H:%M", "timezone": zone } };
    let mut found = records
        .db
        .aggregate([
            doc! { "$documents": [doc! { "x": 1 }] },
            doc! { "$project": { "text": text } },
        ])
        .await?;
    let mut said = String::new();
    if found.advance().await? {
        found
            .deserialize_current()?
            .get_str("text")
            .unwrap_or_default()
            .clone_into(&mut said);
    }
    let (day, time) = said.split_once(' ').unwrap_or(("1", "00:00"));
    let day = day.parse::<usize>().unwrap_or(1).clamp(1, 7) - 1;
    Ok((day, minutes(time).unwrap_or_default()))
}

/// Refuses a time zone nobody knows.
pub async fn check_zone(records: &Records, zone: &str) -> ApiResult<()> {
    let known = !zone.is_empty() && there(records, zone, now_ms()).await.is_ok();
    if known {
        return Ok(());
    }
    let mut e = FieldErrors::new();
    e.insert("chatZone".into(), "Choose a time zone from the list".into());
    Err(ApiError::invalid(e))
}

/// What a visitor reads while nobody is there; none while live chat is open.
pub async fn away(records: &Records, s: &Settings) -> ApiResult<Option<String>> {
    let h = &s.chat_hours;
    if !h.on {
        return Ok(None);
    }
    let (day, minute) = there(records, &h.zone, now_ms()).await?;
    Ok((!h.is_open(day, minute)).then(|| h.offline.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn week(day: usize, from: &str, to: &str) -> Hours {
        let mut h = Hours::default();
        for d in &mut h.days {
            d.open = false;
        }
        h.days[day] = Day {
            open: true,
            from: from.into(),
            to: to.into(),
        };
        h
    }

    #[test]
    fn hours_may_go_past_midnight() {
        let day = week(0, "09:00", "18:00");
        assert!(day.is_open(0, 540) && day.is_open(0, 1079));
        assert!(!day.is_open(0, 539) && !day.is_open(0, 1080) && !day.is_open(1, 600));
        // Sunday night goes on into Monday.
        let night = week(6, "22:00", "02:00");
        assert!(night.is_open(6, 1320) && night.is_open(0, 119));
        assert!(!night.is_open(6, 60) && !night.is_open(0, 120) && !night.is_open(0, 1330));
        let all = week(2, "00:00", "00:00");
        assert!(all.is_open(2, 0) && all.is_open(2, 1439) && !all.is_open(3, 0));
        assert_eq!(minutes("9:00"), None);
        assert_eq!(minutes("24:00"), None);
        assert!(!week(0, "odd", "18:00").is_open(0, 600));
    }

    #[test]
    fn a_broken_week_is_the_usual_one() {
        assert_eq!(Hours::read(Some("{\"days\":[]}")), Hours::default());
        assert_eq!(Hours::read(None), Hours::default());
    }
}
