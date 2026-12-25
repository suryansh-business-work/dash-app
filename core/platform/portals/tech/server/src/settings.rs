//! The organization's tech settings, one section at a time: rate limiting as a whole, how long sign-in tokens last,
//! how an account deletion goes, how long sign-ins are kept, and the backup schedule. Each section has defaults, so an organization that
//! never opened the page still gets sensible answers; a save replaces one section and checks it the way the form does.

use crate::clock::{list, split_list};
use crate::ratelimit::Global;
use crate::schedule::{Schedule, parse_offset, parse_time_of_day};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value, json};

pub const SECTIONS: [&str; 11] = [
    "rate-limits",
    "authentication",
    "deletions",
    "sign-ins",
    "backups",
    "installers",
    "note-taker",
    "status-page",
    "releases",
    "builds",
    "it",
];
/// The sections about what dashapp runs for everyone: only its platform team sees and changes them.
pub const PLATFORM: [&str; 5] = [
    "rate-limits",
    "authentication",
    "backups",
    "installers",
    "note-taker",
];
/// The sections there is one of for the whole server, whichever organization's page they are changed on.
pub const SERVER: [&str; 4] = ["authentication", "backups", "installers", "note-taker"];
/// Where those are kept; no organization can have this name.
pub const SERVER_PLACE: &str = "_server";
/// What the history says of a saved section of the server: every field that changed, before and after.
pub fn changes(section: &str, before: &Value, after: &Value) -> String {
    let title = match section {
        "authentication" => "Sign-in",
        "backups" => "Backup schedule",
        "installers" => "App downloads",
        _ => "Note taker",
    };
    let shown = |v: &Value| match v {
        Value::String(s) if s.is_empty() => "empty".to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    // `maxMinutes` reads as "max minutes".
    let words = |key: &str| {
        key.chars().fold(String::new(), |mut out, c| {
            if c.is_ascii_uppercase() {
                out.push(' ');
            }
            out.push(c.to_ascii_lowercase());
            out
        })
    };
    let all = after.as_object().into_iter().flatten();
    let changed: Vec<String> = all
        .filter(|(k, v)| before[k.as_str()] != **v)
        .map(|(k, v)| {
            format!(
                "{} from {} to {}",
                words(k),
                shown(&before[k.as_str()]),
                shown(v)
            )
        })
        .collect();
    if changed.is_empty() {
        return format!("{title}: saved without a change");
    }
    format!("{title}: {}", changed.join(", "))
}

/// Versions whose installers may stay.
pub const INSTALLERS_MAX: i64 = 20;
/// How long a sign-in may last, in minutes: a shorter one would lock out whoever wants to change it, and browsers keep
/// nothing longer.
const SHORTEST_SIGN_IN: u64 = 15;
const LONGEST_SIGN_IN: u64 = 400 * 24 * 60;

pub const DEFAULT_MESSAGE: &str = "Too many requests. Please slow down and try again shortly.";
pub const RETENTION_MIN: i64 = 1;
pub const RETENTION_MAX: i64 = 365;
pub const RETENTION_DEFAULT: i64 = 30;
/// How long sign-ins and who looked at them are kept, and how long an approved exception counts.
pub const KEEP_SIGN_INS: i64 = 180;
pub const KEEP_LOOKS: i64 = 365;
pub const EXCEPTION_HOURS: i64 = 24;
pub const PLACES_MAX: usize = 20;
pub const KEEP_MIN: i64 = 1;
pub const KEEP_MAX: i64 = 90;

/// Every section with its defaults.
pub fn defaults() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(
        "rate-limits".into(),
        json!({
            "enabled": true,
            "monitorOnly": false,
            "exemptRoles": [],
            "allowIps": "",
            "blockIps": "",
            "defaultMessage": DEFAULT_MESSAGE,
            "headers": true,
            "logBlocks": true,
            "logDays": 30,
            "alertAfter": 10,
            "portals": false,
        }),
    );
    m.insert(
        "authentication".into(),
        json!({ "jwtExpiresIn": "30d", "jwtNoExpiry": false }),
    );
    m.insert(
        "deletions".into(),
        json!({ "retentionDays": RETENTION_DEFAULT, "places": [], "autoComplete": false, "pageTitle": "Delete your account", "pageIntro": "" }),
    );
    m.insert(
        "sign-ins".into(),
        json!({ "keepDays": KEEP_SIGN_INS, "logDays": KEEP_LOOKS, "exceptionHours": EXCEPTION_HOURS }),
    );
    m.insert(
        "backups".into(),
        json!({ "enabled": false, "frequency": "daily", "timeOfDay": "03:00", "weekday": 0, "keepLast": 7, "utcOffset": "+00:00" }),
    );
    m.insert("installers".into(), json!({ "auto": false, "keep": 5 }));
    m.insert("note-taker".into(), crate::notetaker::defaults());
    m.insert(
        "status-page".into(),
        json!({ "title": "Service status", "intro": "", "acceptReports": true, "acceptSubscribers": true }),
    );
    m.insert(
        "releases".into(),
        json!({ "recipients": [], "auto": false }),
    );
    m.insert("it".into(), json!({ "warnDays": 30, "tell": [] }));
    m.insert(
        "builds".into(),
        json!({ "enabled": false, "channelId": "", "channelName": "", "problemChannelId": "", "problemChannelName": "", "events": crate::builds::USUAL }),
    );
    m
}

/// The stored sections over the defaults: a section missing a key (an older save) keeps that key's default.
pub fn merged(stored: Option<&Map<String, Value>>) -> Map<String, Value> {
    let mut out = defaults();
    if let Some(stored) = stored {
        for (section, value) in out.iter_mut() {
            if let (Some(Value::Object(saved)), Value::Object(base)) = (stored.get(section), value)
            {
                for (k, v) in saved {
                    if base.contains_key(k) {
                        base.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }
    out
}

fn obj<'a>(input: &'a Value, errors: &mut FieldErrors) -> Option<&'a Map<String, Value>> {
    let o = input.as_object();
    if o.is_none() {
        errors.insert("section".into(), "Send the section's fields.".into());
    }
    o
}

fn boolean(o: &Map<String, Value>, key: &str, errors: &mut FieldErrors) -> bool {
    match o.get(key) {
        Some(Value::Bool(b)) => *b,
        None | Some(Value::Null) => false,
        _ => {
            errors.insert(key.into(), "Choose yes or no.".into());
            false
        }
    }
}

fn whole(
    o: &Map<String, Value>,
    key: &str,
    min: i64,
    max: i64,
    message: &str,
    errors: &mut FieldErrors,
) -> i64 {
    let n = o.get(key).and_then(|v| {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
    });
    match n {
        #[allow(clippy::cast_possible_truncation)]
        Some(n) if n.fract() == 0.0 && n >= min as f64 && n <= max as f64 => n as i64,
        _ => {
            errors.insert(key.into(), message.into());
            min
        }
    }
}

fn string(o: &Map<String, Value>, key: &str) -> String {
    o.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// The title and the words above a public page. A title that was not sent is `title.1`.
fn words(
    o: &Map<String, Value>,
    title: (&str, &str),
    intro: &str,
    errors: &mut FieldErrors,
) -> (String, String) {
    let heading = if o.contains_key(title.0) {
        string(o, title.0)
    } else {
        title.1.to_owned()
    };
    let text = string(o, intro);
    if heading.is_empty() || heading.chars().count() > 80 {
        errors.insert(title.0.into(), "Use from 1 to 80 characters.".into());
    }
    if text.chars().count() > 400 {
        errors.insert(intro.into(), "Use at most 400 characters.".into());
    }
    (heading, text)
}

/// The places customers are kept in: each once, short names, in the order typed.
fn places(o: &Map<String, Value>, errors: &mut FieldErrors) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in crate::clock::list(o, "places") {
        if !out.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
    }
    if out.len() > PLACES_MAX || out.iter().any(|p| p.chars().count() > 60) {
        errors.insert(
            "places".into(),
            format!("Use at most {PLACES_MAX} places, each of at most 60 characters."),
        );
    }
    out
}

/// An address or CIDR range, loosely: IPv4 dotted quads or IPv6 hex groups, with an optional `/bits`.
pub fn is_ip_or_range(s: &str) -> bool {
    let (ip, bits) = match s.split_once('/') {
        Some((ip, bits)) => (ip, Some(bits)),
        None => (s, None),
    };
    let v4 = ip.split('.').count() == 4 && ip.split('.').all(|p| p.parse::<u8>().is_ok());
    let v6 = ip.contains(':')
        && ip
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
    let max = if v4 { 32 } else { 128 };
    (v4 || v6) && bits.is_none_or(|b| b.parse::<u32>().is_ok_and(|n| n <= max))
}

fn ip_list(o: &Map<String, Value>, key: &str, errors: &mut FieldErrors) -> String {
    let items = split_list(&string(o, key));
    if let Some(bad) = items.iter().find(|i| !is_ip_or_range(i)) {
        errors.insert(
            key.into(),
            format!("\"{bad}\" is not an IP address or range."),
        );
    }
    items.join("\n")
}

/// The minutes of a duration such as `30m`, `12h` or `7d`.
pub fn minutes(s: &str) -> Option<u64> {
    let s = s.trim();
    let (number, unit) = s.split_at_checked(s.len().checked_sub(1)?)?;
    let each = match unit.to_ascii_lowercase().as_str() {
        "m" => 1,
        "h" => 60,
        "d" => 24 * 60,
        _ => return None,
    };
    let n: u32 = number.parse().ok().filter(|n| *n >= 1)?;
    Some(u64::from(n) * each)
}

/// The checked section, ready to store, or the messages by field.
pub fn check(section: &str, input: &Value) -> Result<Value, FieldErrors> {
    let mut e = FieldErrors::new();
    let Some(o) = obj(input, &mut e) else {
        return Err(e);
    };
    let out = match section {
        "rate-limits" => {
            let message = string(o, "defaultMessage");
            if message.is_empty() {
                e.insert(
                    "defaultMessage".into(),
                    "Write what a blocked caller is told.".into(),
                );
            } else if message.chars().count() > 300 {
                e.insert(
                    "defaultMessage".into(),
                    "Use at most 300 characters.".into(),
                );
            }
            let roles: Vec<String> = o
                .get("exemptRoles")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "enabled": boolean(o, "enabled", &mut e),
                "monitorOnly": boolean(o, "monitorOnly", &mut e),
                "exemptRoles": roles,
                "allowIps": ip_list(o, "allowIps", &mut e),
                "blockIps": ip_list(o, "blockIps", &mut e),
                "defaultMessage": message,
                "headers": boolean(o, "headers", &mut e),
                "logBlocks": boolean(o, "logBlocks", &mut e),
                "logDays": whole(o, "logDays", 1, 365, "Use a whole number of days from 1 to 365.", &mut e),
                "alertAfter": whole(o, "alertAfter", 1, 100_000, "Use a whole number from 1 to 100000.", &mut e),
                "portals": boolean(o, "portals", &mut e),
            })
        }
        "authentication" => {
            let never = boolean(o, "jwtNoExpiry", &mut e);
            let expires = string(o, "jwtExpiresIn").to_lowercase();
            let wrong = match minutes(&expires) {
                _ if never => None,
                None => Some("Use a duration such as 30m, 12h or 7d."),
                Some(m) if m < SHORTEST_SIGN_IN => Some("Use 15 minutes or more."),
                Some(m) if m > LONGEST_SIGN_IN => Some("Use 400 days or less."),
                Some(_) => None,
            };
            if let Some(why) = wrong {
                e.insert("jwtExpiresIn".into(), why.into());
            }
            json!({ "jwtNoExpiry": never, "jwtExpiresIn": if never { Value::Null } else { json!(expires) } })
        }
        "deletions" => {
            let places = places(o, &mut e);
            let (title, intro) =
                words(o, ("pageTitle", "Delete your account"), "pageIntro", &mut e);
            let auto = boolean(o, "autoComplete", &mut e);
            if auto && places.is_empty() {
                e.insert(
                    "places".into(),
                    "Name the places customers are kept in first, so nobody is forgotten in one."
                        .into(),
                );
            }
            json!({
                "retentionDays": whole(o, "retentionDays", RETENTION_MIN, RETENTION_MAX, "Use a whole number of days from 1 to 365.", &mut e),
                "places": places,
                "autoComplete": auto,
                "pageTitle": title,
                "pageIntro": intro,
            })
        }
        "sign-ins" => json!({
            "keepDays": whole(o, "keepDays", 7, 730, "Use a whole number of days from 7 to 730.", &mut e),
            "logDays": whole(o, "logDays", 30, 1825, "Use a whole number of days from 30 to 1825.", &mut e),
            "exceptionHours": whole(o, "exceptionHours", 1, 720, "Use a whole number of hours from 1 to 720.", &mut e),
        }),
        "backups" => {
            let frequency = string(o, "frequency");
            if !matches!(frequency.as_str(), "daily" | "weekly") {
                e.insert("frequency".into(), "Pick daily or weekly.".into());
            }
            let time = string(o, "timeOfDay");
            if parse_time_of_day(&time).is_none() {
                e.insert(
                    "timeOfDay".into(),
                    "Use a 24-hour time such as 03:00.".into(),
                );
            }
            let offset = string(o, "utcOffset");
            if parse_offset(&offset).is_none() {
                e.insert(
                    "utcOffset".into(),
                    "Use an offset such as +05:30 or -04:00.".into(),
                );
            }
            json!({
                "enabled": boolean(o, "enabled", &mut e),
                "frequency": frequency,
                "timeOfDay": time,
                "weekday": whole(o, "weekday", 0, 6, "Pick a day of the week.", &mut e),
                "keepLast": whole(o, "keepLast", KEEP_MIN, KEEP_MAX, "Keep from 1 to 90 scheduled backups.", &mut e),
                "utcOffset": offset,
            })
        }
        "installers" => json!({
            "auto": boolean(o, "auto", &mut e),
            "keep": whole(o, "keep", 1, INSTALLERS_MAX, "Keep the installers of 1 to 20 versions.", &mut e),
        }),
        "note-taker" => crate::notetaker::check(o, &mut e),
        "status-page" => {
            let (title, intro) = words(o, ("title", ""), "intro", &mut e);
            json!({ "title": title, "intro": intro, "acceptReports": boolean(o, "acceptReports", &mut e),
                "acceptSubscribers": boolean(o, "acceptSubscribers", &mut e) })
        }
        "releases" => {
            let auto = boolean(o, "auto", &mut e);
            let to = crate::clock::list(o, "recipients");
            let to = crate::changelog::addresses(&to).unwrap_or_else(|why| {
                e.insert("recipients".into(), why);
                Vec::new()
            });
            if auto && to.is_empty() {
                e.entry("recipients".into())
                    .or_insert_with(|| "Choose who gets the notes first.".into());
            }
            json!({ "recipients": to, "auto": auto })
        }
        "it" => {
            let days = "Use a whole number of days from 1 to 180.";
            let tell = crate::clock::list(o, "tell");
            let tell = crate::changelog::addresses(&tell).unwrap_or_else(|why| {
                e.insert("tell".into(), why);
                Vec::new()
            });
            json!({ "warnDays": whole(o, "warnDays", 1, 180, days, &mut e), "tell": tell })
        }
        "builds" => {
            let enabled = boolean(o, "enabled", &mut e);
            let (id, name) = (string(o, "channelId"), string(o, "channelName"));
            let (problem, problem_name) = (
                string(o, "problemChannelId"),
                string(o, "problemChannelName"),
            );
            for (key, id) in [("channelId", &id), ("problemChannelId", &problem)] {
                if !id.is_empty() && !crate::builds::channel_ok(id) {
                    e.insert(
                        key.into(),
                        "Pick a channel from the list of your Slack workspace.".into(),
                    );
                }
            }
            if enabled && id.is_empty() {
                e.insert(
                    "channelId".into(),
                    "Pick the channel the messages go to.".into(),
                );
            }
            let events = crate::builds::chosen(o);
            if enabled && events.is_empty() {
                e.insert("events".into(), "Choose at least one thing to tell.".into());
            }
            if let Some(bad) = list(o, "events")
                .iter()
                .find(|k| !crate::builds::event_ok(k))
            {
                e.insert(
                    "events".into(),
                    format!("\"{bad}\" is not something Tech tells."),
                );
            }
            json!({ "enabled": enabled, "channelId": id, "channelName": name.chars().take(80).collect::<String>(),
                "problemChannelId": problem, "problemChannelName": problem_name.chars().take(80).collect::<String>(), "events": events })
        }
        _ => {
            e.insert(
                "section".into(),
                "There is no such settings section.".into(),
            );
            Value::Null
        }
    };
    if e.is_empty() { Ok(out) } else { Err(e) }
}

fn section<'a>(all: &'a Map<String, Value>, name: &str) -> &'a Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    all.get(name)
        .and_then(Value::as_object)
        .unwrap_or_else(|| EMPTY.get_or_init(Map::new))
}

/// The rate-limit section as the decision reads it.
pub fn global(all: &Map<String, Value>) -> Global {
    let s = section(all, "rate-limits");
    Global {
        enabled: s.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        monitor_only: s
            .get("monitorOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        exempt_roles: s
            .get("exemptRoles")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        allow_ips: split_list(s.get("allowIps").and_then(Value::as_str).unwrap_or("")),
        block_ips: split_list(s.get("blockIps").and_then(Value::as_str).unwrap_or("")),
        default_message: s
            .get("defaultMessage")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_MESSAGE)
            .to_owned(),
    }
}

fn int(s: &Map<String, Value>, key: &str, or: i64) -> i64 {
    s.get(key).and_then(Value::as_i64).unwrap_or(or)
}

/// What the limiter answers and keeps besides its decision.
pub struct Limits {
    pub headers: bool,
    pub log: bool,
    pub log_days: i64,
    /// Refusals of one rule in an hour before the team hears of it.
    pub alert_after: u64,
    /// The rules count for DashApp's own portals too.
    pub portals: bool,
}

pub fn limits(all: &Map<String, Value>) -> Limits {
    let s = section(all, "rate-limits");
    Limits {
        headers: crate::clock::flag(s, "headers"),
        log: crate::clock::flag(s, "logBlocks"),
        log_days: int(s, "logDays", 30),
        alert_after: int(s, "alertAfter", 10).unsigned_abs(),
        portals: crate::clock::flag(s, "portals"),
    }
}

/// How account deletions go: the days a request waits, the places to clear, and whether a due request with every
/// place ticked closes by itself.
pub struct Deletions {
    pub retention_days: i64,
    pub places: Vec<String>,
    pub auto_complete: bool,
}

pub fn deletions(all: &Map<String, Value>) -> Deletions {
    let s = section(all, "deletions");
    Deletions {
        retention_days: int(s, "retentionDays", RETENTION_DEFAULT),
        places: crate::clock::list(s, "places"),
        auto_complete: crate::clock::flag(s, "autoComplete"),
    }
}

pub struct SignIns {
    pub keep_days: i64,
    pub log_days: i64,
    pub exception_hours: i64,
}

pub fn sign_ins(all: &Map<String, Value>) -> SignIns {
    let s = section(all, "sign-ins");
    SignIns {
        keep_days: int(s, "keepDays", KEEP_SIGN_INS),
        log_days: int(s, "logDays", KEEP_LOOKS),
        exception_hours: int(s, "exceptionHours", EXCEPTION_HOURS),
    }
}

/// How many versions of the apps keep their installers, when older ones are removed by themselves.
pub fn installers_kept(all: &Map<String, Value>) -> Option<u64> {
    let s = section(all, "installers");
    (s.get("auto") == Some(&json!(true)))
        .then(|| s.get("keep").and_then(Value::as_u64))
        .flatten()
}

/// The backup schedule, and how many scheduled backups to keep.
pub fn backup_schedule(all: &Map<String, Value>) -> (Schedule, usize) {
    let s = section(all, "backups");
    let schedule = Schedule {
        enabled: s.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        frequency: s
            .get("frequency")
            .and_then(Value::as_str)
            .unwrap_or("daily")
            .to_owned(),
        time_of_day: s
            .get("timeOfDay")
            .and_then(Value::as_str)
            .unwrap_or("03:00")
            .to_owned(),
        weekday: s
            .get("weekday")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        offset_minutes: s
            .get("utcOffset")
            .and_then(Value::as_str)
            .and_then(parse_offset)
            .unwrap_or(0),
    };
    let keep = s
        .get("keepLast")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(7);
    (schedule, keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_fill_what_a_save_left_out() {
        let mut stored = Map::new();
        stored.insert(
            "deletions".into(),
            json!({ "retentionDays": 14, "stray": 1 }),
        );
        let all = merged(Some(&stored));
        assert_eq!(deletions(&all).retention_days, 14);
        assert!(deletions(&all).places.is_empty() && !deletions(&all).auto_complete);
        assert_eq!(sign_ins(&all).keep_days, KEEP_SIGN_INS);
        assert!(all["deletions"].get("stray").is_none());
        assert_eq!(all["authentication"]["jwtExpiresIn"], "30d");
        assert!(global(&all).enabled);
        assert_eq!(global(&all).default_message, DEFAULT_MESSAGE);
    }

    #[test]
    fn retention_must_be_1_to_365_whole_days() {
        assert!(check("deletions", &json!({ "retentionDays": 30 })).is_ok());
        assert!(check("deletions", &json!({ "retentionDays": 365 })).is_ok());
        for bad in [json!(0), json!(366), json!(2.5), json!("x")] {
            let e = check("deletions", &json!({ "retentionDays": bad })).unwrap_err();
            assert_eq!(
                e["retentionDays"],
                "Use a whole number of days from 1 to 365."
            );
        }
    }

    #[test]
    fn places_are_named_once_and_needed_to_close_by_itself() {
        let all = json!({ "retentionDays": 30, "places": ["Shop", "shop", " Mails "], "autoComplete": true });
        assert_eq!(
            check("deletions", &all).unwrap()["places"],
            json!(["Shop", "Mails"])
        );
        let none = json!({ "retentionDays": 30, "autoComplete": true });
        assert!(
            check("deletions", &none)
                .unwrap_err()
                .contains_key("places")
        );
        let long = json!({ "retentionDays": 30, "places": ["x".repeat(61)] });
        assert!(
            check("deletions", &long)
                .unwrap_err()
                .contains_key("places")
        );
        let e = check(
            "sign-ins",
            &json!({ "keepDays": 1, "logDays": 1, "exceptionHours": 0 }),
        );
        assert_eq!(e.unwrap_err().len(), 3);
    }

    #[test]
    fn token_expiry() {
        assert!(
            ["7d", "12h", "30m", "1D"]
                .iter()
                .all(|s| minutes(s).is_some())
        );
        assert!(
            minutes("0d").is_none()
                && minutes("d").is_none()
                && minutes("7w").is_none()
                && minutes("").is_none()
                && minutes("-1d").is_none()
        );
        let saved = check(
            "authentication",
            &json!({ "jwtExpiresIn": "12H", "jwtNoExpiry": false }),
        )
        .unwrap();
        assert_eq!(saved["jwtExpiresIn"], "12h");
        let never = check(
            "authentication",
            &json!({ "jwtExpiresIn": "", "jwtNoExpiry": true }),
        )
        .unwrap();
        assert_eq!(never["jwtExpiresIn"], Value::Null);
        for bad in ["soon", "14m", "401d", "0h", "9999999d"] {
            assert!(check("authentication", &json!({ "jwtExpiresIn": bad })).is_err());
        }
        assert_eq!(minutes("12h"), Some(720));
    }

    #[test]
    fn rate_limit_lists_take_addresses_and_ranges_only() {
        let ok = check(
            "rate-limits",
            &json!({ "enabled": true, "allowIps": "10.0.0.1\n10.0.0.0/8, ::1", "blockIps": "", "defaultMessage": "Slow down", "headers": true, "logDays": 7, "alertAfter": 3 }),
        )
        .unwrap();
        assert_eq!(ok["allowIps"], "10.0.0.1\n10.0.0.0/8\n::1");
        let e = check(
            "rate-limits",
            &json!({ "allowIps": "example.com", "defaultMessage": "" }),
        )
        .unwrap_err();
        assert_eq!(
            e["allowIps"],
            "\"example.com\" is not an IP address or range."
        );
        assert_eq!(e["defaultMessage"], "Write what a blocked caller is told.");
        assert!(!is_ip_or_range("300.1.1.1") && !is_ip_or_range("10.0.0.0/33"));
    }

    #[test]
    fn the_history_names_what_changed() {
        let before = json!({ "auto": false, "keep": 5, "utcOffset": "" });
        let after = json!({ "auto": true, "keep": 5, "utcOffset": "+05:30" });
        assert_eq!(
            changes("installers", &before, &after),
            "App downloads: auto from false to true, utc offset from empty to +05:30"
        );
        assert_eq!(
            changes("backups", &after, &after),
            "Backup schedule: saved without a change"
        );
    }

    #[test]
    fn backup_schedule_checks_and_reads() {
        let saved = check(
            "backups",
            &json!({ "enabled": true, "frequency": "weekly", "timeOfDay": "04:30", "weekday": 2, "keepLast": 14, "utcOffset": "+05:30" }),
        )
        .unwrap();
        let mut all = defaults();
        all.insert("backups".into(), saved);
        let (s, keep) = backup_schedule(&all);
        assert_eq!(
            (s.frequency.as_str(), s.weekday, s.offset_minutes, keep),
            ("weekly", 2, 330, 14)
        );
        let e = check("backups", &json!({ "frequency": "hourly", "timeOfDay": "25:00", "weekday": 7, "keepLast": 0, "utcOffset": "IST" }))
            .unwrap_err();
        assert_eq!(e.len(), 5);
        assert!(check("nope", &json!({})).is_err());
    }
}
