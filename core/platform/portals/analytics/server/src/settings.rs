//! How an organization tracks: on or off, what part of its visitors, what is left out, which events count as goals,
//! the time zone its days are cut in and how long events are kept. One document per organization; without one,
//! everything is taken, kept, and read in the viewer's own time zone.

use crate::boards::{PURCHASE, SIGN_UP};
use crate::history::{self, Plan, What};
use crate::ingest::is_event_name;
use crate::known;
use crate::period::DAY_MS;
use crate::store::{self, EVENTS, SESSIONS};
use mongodb::Database;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SETTINGS: &str = "_tracking_settings";
const MAX_LIST: usize = 50;
const MAX_GOALS: usize = 10;
pub const MIN_KEEP_DAYS: i64 = 30;
pub const MAX_KEEP_DAYS: i64 = 1095;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// Off: events are answered but not stored, until it is switched on again.
    pub collecting: bool,
    /// The part of the visitors that is tracked, 1 to 100.
    pub sample_percent: i64,
    /// Event names that are never stored.
    pub excluded_events: Vec<String>,
    /// Pages that are never stored: a path and everything under it.
    pub excluded_paths: Vec<String>,
    /// The events that count as a goal in the visitor reports.
    pub goal_events: Vec<String>,
    /// Minutes east of UTC every report is cut at; None reads each report in its viewer's own time zone.
    pub utc_offset_minutes: Option<i64>,
    /// Days events are kept; None keeps them.
    pub retention_days: Option<i64>,
    /// Days visits are kept: None is as long as events, 0 for good.
    pub visit_retention_days: Option<i64>,
    /// Plain members may look at single people, visits and events; off, only with a grant (access.rs).
    pub members_see_people: bool,
    /// Who opens one person's page says why; the audit trail keeps it.
    pub reason_to_open_people: bool,
    /// The names, email addresses and phone numbers the apps send with a person's id are kept, to find people by
    /// (known.rs). Off, what was kept is deleted.
    pub keep_names: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            collecting: true,
            sample_percent: 100,
            excluded_events: Vec::new(),
            excluded_paths: Vec::new(),
            goal_events: vec![SIGN_UP.into(), PURCHASE.into()],
            utc_offset_minutes: None,
            retention_days: None,
            visit_retention_days: None,
            members_see_people: true,
            reason_to_open_people: false,
            keep_names: false,
        }
    }
}

impl Settings {
    /// Trims the lists and checks every value.
    pub fn checked(mut self) -> Result<Self, FieldErrors> {
        let mut e = FieldErrors::new();
        for list in [
            &mut self.excluded_events,
            &mut self.excluded_paths,
            &mut self.goal_events,
        ] {
            let mut out: Vec<String> = Vec::new();
            for v in list.iter().map(|v| v.trim().to_owned()) {
                if !v.is_empty() && !out.contains(&v) {
                    out.push(v);
                }
            }
            *list = out;
        }
        if !(1..=100).contains(&self.sample_percent) {
            e.insert("samplePercent".into(), "Use 1 to 100 percent.".into());
        }
        for (key, list, most) in [
            ("excludedEvents", &self.excluded_events, MAX_LIST),
            ("goalEvents", &self.goal_events, MAX_GOALS),
        ] {
            if let Some(bad) = list.iter().find(|n| !is_event_name(n)) {
                e.insert(
                    key.into(),
                    format!("\"{bad}\" is not an event name: use snake_case, like sign_up."),
                );
            } else if list.len() > most {
                e.insert(key.into(), format!("Name at most {most} events."));
            }
        }
        if let Some(bad) = self
            .excluded_paths
            .iter()
            .find(|p| !p.starts_with('/') || p.chars().count() > 200)
        {
            e.insert(
                "excludedPaths".into(),
                format!("\"{bad}\" is not a path: start it with /, like /admin."),
            );
        } else if self.excluded_paths.len() > MAX_LIST {
            e.insert(
                "excludedPaths".into(),
                format!("Name at most {MAX_LIST} paths."),
            );
        }
        if self
            .utc_offset_minutes
            .is_some_and(|o| !(-720..=840).contains(&o))
        {
            e.insert("utcOffsetMinutes".into(), "Choose a time zone.".into());
        }
        for (key, what, days) in [
            ("retentionDays", "events", self.retention_days),
            (
                "visitRetentionDays",
                "visits",
                self.visit_retention_days.filter(|d| *d != 0),
            ),
        ] {
            if days.is_some_and(|d| !(MIN_KEEP_DAYS..=MAX_KEEP_DAYS).contains(&d)) {
                e.insert(
                    key.into(),
                    format!("Keep {what} for {MIN_KEEP_DAYS} to {MAX_KEEP_DAYS} days."),
                );
            }
        }
        if e.is_empty() { Ok(self) } else { Err(e) }
    }

    /// How long visits are really kept; None for good.
    pub fn visit_days(&self) -> Option<i64> {
        self.visit_retention_days
            .map_or(self.retention_days, |d| Some(d).filter(|d| *d != 0))
    }

    /// Whether `next` keeps events or visits for less long, so that the older ones go.
    pub fn shorter_in(&self, next: &Self) -> bool {
        let less =
            |now: Option<i64>, next: Option<i64>| next.is_some_and(|d| d < now.unwrap_or(i64::MAX));
        less(self.retention_days, next.retention_days) || less(self.visit_days(), next.visit_days())
    }
}

/// Whether a visitor is in the sample: always the same answer for one device, so a tracked visit is complete.
pub fn in_sample(org: &str, device: &str, percent: i64) -> bool {
    let h = Sha256::digest(format!("{org}|{device}").as_bytes());
    i64::from(u16::from_be_bytes([h[0], h[1]])) * 100 < percent * 65_536
}

pub async fn load(db: &Database, org: &str) -> Result<Settings, mongodb::error::Error> {
    Ok(history::load(db, org).await?.settings)
}

/// The offset of reports made without a browser: the organization's, else the one its mails are sent at.
pub async fn offset_for(db: &Database, org: &str) -> Result<i64, mongodb::error::Error> {
    match load(db, org).await?.utc_offset_minutes {
        Some(o) => Ok(o),
        None => Ok(crate::mails::schedule_of(db, org).await?.offset),
    }
}

/// Saves the settings, beside the rules that are there.
pub async fn save(records: &Records, org: &str, by: &str, s: Settings) -> ApiResult<Settings> {
    let settings = s.checked().map_err(ApiError::invalid)?;
    let before = history::load(&records.db, org).await?;
    let next = Plan {
        settings,
        ..before.clone()
    };
    let what = What {
        by,
        action: "settings",
        reason: "",
    };
    Ok(history::commit(records, org, &before, next, &what)
        .await?
        .settings)
}

/// Deletes the events and sessions older than `org` keeps them; how many events and sessions went.
pub async fn sweep(
    db: &Database,
    org: &str,
    now: i64,
) -> Result<(u64, u64), mongodb::error::Error> {
    let settings = load(db, org).await?;
    known::sweep(db, org, &settings, now).await?;
    let mut gone = [0, 0];
    for (i, (name, field, days)) in [
        (EVENTS, "occurredAt", settings.retention_days),
        (SESSIONS, "startedAt", settings.visit_days()),
    ]
    .into_iter()
    .enumerate()
    {
        let Some(days) = days else { continue };
        let mut old = doc! { "orgId": org };
        old.insert(
            field,
            doc! { "$lt": DateTime::from_millis(now - days * DAY_MS) },
        );
        gone[i] = store::coll(db, name).delete_many(old).await?.deleted_count;
    }
    Ok((gone[0], gone[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_and_tidies_settings() {
        let s = Settings {
            excluded_events: vec![" scroll ".into(), "scroll".into(), "".into()],
            excluded_paths: vec!["/admin".into()],
            utc_offset_minutes: Some(330),
            retention_days: Some(365),
            ..Settings::default()
        }
        .checked()
        .unwrap();
        assert_eq!(s.excluded_events, ["scroll"]);
        let bad = Settings {
            sample_percent: 0,
            excluded_events: vec!["Bad Name".into()],
            excluded_paths: vec!["admin".into()],
            goal_events: (0..11).map(|i| format!("goal_{i}")).collect(),
            utc_offset_minutes: Some(2000),
            retention_days: Some(3),
            visit_retention_days: Some(2000),
            ..Settings::default()
        }
        .checked()
        .unwrap_err();
        assert_eq!(bad.len(), 7);
        assert_eq!(
            bad["visitRetentionDays"],
            "Keep visits for 30 to 1095 days."
        );
        assert_eq!(bad["goalEvents"], "Name at most 10 events.");
        let many = Settings {
            excluded_paths: (0..51).map(|i| format!("/{i}")).collect(),
            ..Settings::default()
        };
        assert_eq!(
            many.checked().unwrap_err()["excludedPaths"],
            "Name at most 50 paths."
        );
    }

    #[test]
    fn keeps_visits_as_long_as_events_or_on_their_own() {
        let of = |events, visits| Settings {
            retention_days: events,
            visit_retention_days: visits,
            ..Settings::default()
        };
        assert!(of(Some(90), Some(0)).checked().is_ok());
        assert_eq!(of(Some(90), None).visit_days(), Some(90));
        assert_eq!(of(Some(90), Some(0)).visit_days(), None);
        assert_eq!(of(None, Some(30)).visit_days(), Some(30));
        assert!(of(None, None).shorter_in(&of(Some(90), Some(0))));
        assert!(of(Some(90), Some(0)).shorter_in(&of(Some(90), None)));
        assert!(!of(Some(90), None).shorter_in(&of(Some(365), Some(90))));
        assert!(of(Some(90), None).shorter_in(&of(None, Some(60))));
    }

    #[test]
    fn samples_whole_visitors() {
        let taken = (0..10_000)
            .filter(|i| in_sample("acme", &format!("dev-{i}"), 25))
            .count();
        assert!((2_200..2_800).contains(&taken), "{taken}");
        assert!(in_sample("acme", "any", 100));
    }
}
