//! What an organization records and for how long. Every value has a default, so an organization can start at once, and
//! the defaults record little: no webcam, no location, no window titles, one screenshot every ten minutes. Nothing here
//! knows a particular company: its words, hours, login page and currency are all its own.

use crate::store::{SETTINGS, coll, int, now, text};
use crate::{breaks, policies, projects};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::values::{FieldErrors, is_email};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const WEEK: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-left", "bottom-right"];

macro_rules! settings {
    ($(#[$doc:meta])* $name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty = $value:expr,)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default, deny_unknown_fields)]
        pub struct $name { $($(#[$field_doc])* pub $field: $kind,)* }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $value,)* }
            }
        }
    };
}

fn work_week() -> Vec<String> {
    WEEK[1..6].iter().map(|d| (*d).to_owned()).collect()
}

settings!(Screenshots {
    per_interval: i64 = 1,
    random: bool = true,
    blur: bool = false,
    max_width: i64 = 1280,
    quality: i64 = 80,
    sound: bool = true,
    /// The app shows people their own pictures. Their page in the portal always does.
    in_app: bool = true,
});
settings!(Webcam {
    enabled: bool = false,
    corner: String = "bottom-right".into(),
});
settings!(Idle {
    after_seconds: i64 = 300,
    pause_minutes: i64 = 15,
});
settings!(
    /// When the app starts and stops by itself, in the person's time zone.
    AutoStart {
        enabled: bool = false,
        days: Vec<String> = work_week(),
        start: String = "09:00".into(),
        stop: String = "18:00".into(),
    }
);
settings!(Location {
    enabled: bool = false,
    every_minutes: i64 = 15,
    min_meters: i64 = 200,
});
settings!(OffComputer {
    enabled: bool = true,
    max_days_back: i64 = 30,
});
settings!(DeleteScreenshots {
    allowed: bool = true,
    within_minutes: i64 = 60,
});
settings!(
    /// Days until things are deleted; 0 keeps them.
    Keep {
        screenshot_days: i64 = 90,
        activity_days: i64 = 365,
    }
);
settings!(
    /// Expected hours of somebody without hours of their own.
    Work {
        days: Vec<String> = work_week(),
        target_minutes: i64 = 480,
        /// Off: the app does not start on a day off, a holiday or a whole day of leave.
        record_days_off: bool = true,
    }
);
settings!(
    /// Hours of the whole team by email; to the owners and admins while `to` is empty.
    Digest {
        daily: bool = false,
        weekly: bool = false,
        hour: i64 = 9,
        to: Vec<String> = Vec::new(),
    }
);
settings!(
    /// Their own hours by email, to everybody who tracks time.
    OwnReport {
        daily: bool = false,
        weekly: bool = false,
        monthly: bool = false,
        hour: i64 = 20,
    }
);
settings!(
    /// What billing is written in; empty for the organization's own currency.
    Billing {
        currency: String = String::new(),
    }
);
settings!(Settings {
    interval_minutes: i64 = 10,
    sync_minutes: i64 = 5,
    screenshots: Screenshots = Screenshots::default(),
    window_titles: bool = false,
    webcam: Webcam = Webcam::default(),
    idle: Idle = Idle::default(),
    schedule: AutoStart = AutoStart::default(),
    location: Location = Location::default(),
    off_computer: OffComputer = OffComputer::default(),
    delete_screenshots: DeleteScreenshots = DeleteScreenshots::default(),
    keep: Keep = Keep::default(),
    work: Work = Work::default(),
    attendance: bool = true,
    /// The app records once the person marked their attendance of the day.
    ask_attendance: bool = false,
    digest: Digest = Digest::default(),
    own_report: OwnReport = OwnReport::default(),
    billing: Billing = Billing::default(),
    /// The link of the organization's own login page (`app.dashapp.cloud/login/<link>`): the app opens that page.
    login_link: String = String::new(),
    consent_text: String = String::new(),
    /// People type their full name when they accept the consent text.
    consent_name: bool = false,
    /// A published policy of Legal that people accept with it; empty for none.
    consent_policy: String = String::new(),
    /// Keeps how long people were at lunch, on a break, in a meeting or away.
    breaks: bool = false,
    /// The project of time nobody chose one for; empty for none.
    default_project: String = String::new(),
});

/// Minutes since midnight of `09:30`.
pub fn clock(s: &str) -> Option<i64> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !s.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return None;
    }
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Could this be the link of a login page?
pub fn is_link(s: &str) -> bool {
    (3..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Are these days of the week, each once?
pub fn week_days(days: &[String]) -> bool {
    days.iter()
        .enumerate()
        .all(|(i, d)| WEEK.contains(&d.as_str()) && !days[..i].contains(d))
}

impl Settings {
    /// Do people mark their attendance themselves?
    pub fn asks_attendance(&self) -> bool {
        self.attendance && self.ask_attendance
    }

    /// Do people type their name with their yes? A policy is always signed with it.
    pub fn asks_name(&self) -> bool {
        self.consent_name || !self.consent_policy.is_empty()
    }

    /// Is nothing recorded on this day (as `hours::today` describes it), because it is free?
    pub fn keeps_free(&self, today: &Value) -> bool {
        !self.work.record_days_off && !today["dayOff"].is_null() && today["targetMs"] == 0
    }

    /// What is wrong, by field (`screenshots.quality`).
    pub fn problems(&self) -> FieldErrors {
        let mut out = FieldErrors::new();
        let s = &self.screenshots;
        for (field, value, low, high, unit) in [
            ("intervalMinutes", self.interval_minutes, 1, 60, " minutes"),
            ("syncMinutes", self.sync_minutes, 1, 60, " minutes"),
            ("screenshots.perInterval", s.per_interval, 0, 10, ""),
            ("screenshots.maxWidth", s.max_width, 640, 3840, " pixels"),
            ("screenshots.quality", s.quality, 1, 100, ""),
            (
                "idle.afterSeconds",
                self.idle.after_seconds,
                60,
                3600,
                " seconds",
            ),
            (
                "idle.pauseMinutes",
                self.idle.pause_minutes,
                0,
                240,
                " minutes",
            ),
            (
                "location.everyMinutes",
                self.location.every_minutes,
                5,
                240,
                " minutes",
            ),
            (
                "location.minMeters",
                self.location.min_meters,
                50,
                10_000,
                " metres",
            ),
            (
                "offComputer.maxDaysBack",
                self.off_computer.max_days_back,
                1,
                90,
                " days",
            ),
            (
                "deleteScreenshots.withinMinutes",
                self.delete_screenshots.within_minutes,
                1,
                10_080,
                " minutes",
            ),
            (
                "keep.screenshotDays",
                self.keep.screenshot_days,
                0,
                3650,
                " days",
            ),
            (
                "keep.activityDays",
                self.keep.activity_days,
                0,
                3650,
                " days",
            ),
            (
                "work.targetMinutes",
                self.work.target_minutes,
                0,
                1440,
                " minutes",
            ),
            ("digest.hour", self.digest.hour, 0, 23, ""),
            ("ownReport.hour", self.own_report.hour, 0, 23, ""),
        ] {
            if !(low..=high).contains(&value) {
                out.insert(field.into(), format!("Use {low} to {high}{unit}."));
            }
        }
        let mut wrong = |bad: bool, field: &str, why: &str| {
            if bad {
                out.insert(field.into(), why.into());
            }
        };
        wrong(
            !CORNERS.contains(&self.webcam.corner.as_str()),
            "webcam.corner",
            "Choose a corner.",
        );
        wrong(
            !week_days(&self.schedule.days),
            "schedule.days",
            "Choose days of the week.",
        );
        wrong(
            self.schedule.enabled && self.schedule.days.is_empty(),
            "schedule.days",
            "Choose at least one day.",
        );
        wrong(
            clock(&self.schedule.start).is_none(),
            "schedule.start",
            "Use a time like 09:00.",
        );
        wrong(
            clock(&self.schedule.stop).is_none(),
            "schedule.stop",
            "Use a time like 18:00.",
        );
        wrong(
            self.schedule.start == self.schedule.stop,
            "schedule.stop",
            "Choose another time than the start.",
        );
        // The app may send up to 31 days late: a day has to keep its details at least as long.
        wrong(
            (1..35).contains(&self.keep.activity_days),
            "keep.activityDays",
            "Use 35 days or more, or 0 to keep it.",
        );
        wrong(
            !week_days(&self.work.days),
            "work.days",
            "Choose days of the week.",
        );
        let to = &self.digest.to;
        wrong(
            to.len() > 20 || to.iter().any(|e| !is_email(e)),
            "digest.to",
            "Use at most 20 email addresses.",
        );
        let currency = &self.billing.currency;
        let code = currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase());
        wrong(
            !currency.is_empty() && !code,
            "billing.currency",
            "Use three letters like EUR, or leave it empty.",
        );
        wrong(
            !self.login_link.is_empty() && !is_link(&self.login_link),
            "loginLink",
            "Use 3 to 40 small letters, digits and dashes.",
        );
        wrong(
            self.consent_text.len() > 20_000
                || policies::words(&self.consent_text).chars().count() > 5000,
            "consentText",
            "Use at most 5000 characters, with little formatting.",
        );
        out
    }

    /// The part the desktop app needs, as DEVICE_API.md writes it.
    pub fn for_device(&self, version: i64, reasons: &[(String, String)]) -> Value {
        json!({
            "version": version,
            "intervalMinutes": self.interval_minutes, "syncMinutes": self.sync_minutes,
            "screenshots": self.screenshots, "windowTitles": self.window_titles, "webcam": self.webcam,
            "idle": self.idle, "schedule": self.schedule, "location": self.location,
            "offComputer": {
                "enabled": self.off_computer.enabled, "maxDaysBack": self.off_computer.max_days_back, "reasons": choices(reasons),
            },
            "deleteScreenshots": self.delete_screenshots, "askAttendance": self.asks_attendance(), "consentName": self.asks_name(),
        })
    }
}

/// A list of choices as JSON.
pub fn choices(list: &[(String, String)]) -> Vec<Value> {
    list.iter()
        .map(|(value, label)| json!({ "value": value, "label": label }))
        .collect()
}

/// The organization's settings and their version (0 while nobody saved any).
pub async fn read(records: &Records, org: &str) -> ApiResult<(Settings, i64)> {
    let Some(d) = coll(&records.db, SETTINGS)
        .find_one(doc! { "_id": org })
        .await?
    else {
        return Ok((Settings::default(), 0));
    };
    let values: Settings =
        serde_json::from_str(&text(&d, "values")).map_err(|e| ApiError::internal(&e))?;
    Ok((values, int(&d, "version")))
}

/// Saves settings read as `version`; 409 with the ones in force when somebody saved in between.
pub async fn save(
    records: &Records,
    org: &str,
    mut s: Settings,
    version: i64,
    by: &str,
) -> ApiResult<(Settings, i64)> {
    s.consent_text = s.consent_text.trim().to_owned();
    s.billing.currency = s.billing.currency.trim().to_uppercase();
    // People paste the whole address of the page.
    let link = s
        .login_link
        .trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    s.login_link = link.split('?').next().unwrap_or_default().to_owned();
    s.digest.to = s
        .digest
        .to
        .iter()
        .map(|e| e.trim().to_lowercase())
        .collect();
    let mut problems = s.problems();
    let policy = &s.consent_policy;
    if !policy.is_empty() && policies::one(records, org, policy).await?.is_none() {
        let why = "This policy is not published in Legal any more. Choose another one.";
        problems.insert("consentPolicy".into(), why.into());
    }
    let project = &s.default_project;
    if !project.is_empty() && !projects::is_open(records, org, project).await? {
        let why = "This project is not open any more. Choose another one.";
        problems.insert("defaultProject".into(), why.into());
    }
    if !problems.is_empty() {
        return Err(ApiError::invalid(problems));
    }
    let (current, stored) = read(records, org).await?;
    if stored != version {
        return Err(ApiError::conflict(
            json!({ "settings": current, "version": stored }),
        ));
    }
    let values = serde_json::to_string(&s).map_err(|e| ApiError::internal(&e))?;
    let d: Document = doc! { "_id": org, "org": org, "values": values, "version": version + 1, "by": by, "at": now() };
    coll(&records.db, SETTINGS)
        .replace_one(doc! { "_id": org }, d)
        .upsert(true)
        .await?;
    if !s.breaks {
        breaks::end(records, doc! { "org": org }).await?;
    }
    Ok((s, version + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_record_little() {
        let s = Settings::default();
        assert!(s.problems().is_empty());
        assert!(
            !s.webcam.enabled && !s.location.enabled && !s.schedule.enabled && !s.window_titles
        );
        assert_eq!(s.work.days, ["mon", "tue", "wed", "thu", "fri"]);
    }

    #[test]
    fn says_what_is_wrong_by_field() {
        let mut s = Settings {
            interval_minutes: 0,
            ..Settings::default()
        };
        s.screenshots.quality = 0;
        s.webcam.corner = "middle".into();
        s.schedule.enabled = true;
        s.schedule.days.clear();
        s.schedule.stop = "25:00".into();
        s.work.days = vec!["mon".into(), "mon".into()];
        s.digest.to = vec!["nobody".into()];
        s.billing.currency = "euro".into();
        s.login_link = "a b".into();
        s.consent_text = "x".repeat(5001);
        let keys: Vec<String> = s.problems().into_keys().collect();
        assert_eq!(
            keys,
            [
                "billing.currency",
                "consentText",
                "digest.to",
                "intervalMinutes",
                "loginLink",
                "schedule.days",
                "schedule.stop",
                "screenshots.quality",
                "webcam.corner",
                "work.days"
            ]
        );
        s.schedule.stop = s.schedule.start.clone();
        assert!(s.problems()["schedule.stop"].contains("another time"));
    }

    #[test]
    fn reads_times_of_day() {
        assert_eq!(clock("09:30"), Some(570));
        for bad in ["9:30", "24:00", "09:60", "0930", "ab:cd", "+1:00"] {
            assert_eq!(clock(bad), None, "{bad}");
        }
    }

    #[test]
    fn unknown_settings_are_refused_and_missing_ones_are_the_defaults() {
        assert!(serde_json::from_str::<Settings>(r#"{ "keylogger": true }"#).is_err());
        let s: Settings = serde_json::from_str(r#"{ "screenshots": { "blur": true } }"#).unwrap();
        assert!(s.screenshots.blur && s.screenshots.per_interval == 1);
    }
}
