//! Instants as epoch milliseconds and RFC 3339 text, and the small readers every rule here shares. No time-zone
//! database: schedules use a fixed UTC offset that the organization sets.

use mongodb::bson::DateTime;
use portal_engine::calendar::day_number;
use portal_engine::values::{civil_from_days, field_flag};
use serde_json::{Map, Value};

pub const MINUTE_MS: i64 = 60_000;
pub const HOUR_MS: i64 = 3_600_000;
pub const DAY_MS: i64 = 86_400_000;

pub fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

/// An RFC 3339 instant as epoch milliseconds.
pub fn parse(s: &str) -> Option<i64> {
    DateTime::parse_rfc3339_str(s.trim())
        .ok()
        .map(|d| d.timestamp_millis())
}

/// Epoch milliseconds as RFC 3339 (UTC).
pub fn format(ms: i64) -> String {
    DateTime::from_millis(ms)
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

/// The UTC day key (`YYYY-MM-DD`) of an instant.
pub fn day_of(ms: i64) -> String {
    civil_from_days(ms.div_euclid(DAY_MS))
}

pub fn today() -> String {
    day_of(now_ms())
}

/// Midnight UTC of a day key, as epoch milliseconds.
pub fn day_start(key: &str) -> Option<i64> {
    day_number(key).map(|n| n * DAY_MS)
}

/// Whole days from `from` to `to` (day keys); negative when `to` is earlier.
pub fn days_between(from: &str, to: &str) -> Option<i64> {
    Some(day_number(to)? - day_number(from)?)
}

pub use portal_engine::values::{field_number as number, field_text as text};

/// Whether a value is the boolean true; anything else, or nothing, is false.
pub fn flag(values: &Map<String, Value>, key: &str) -> bool {
    field_flag(values, key) == Some(true)
}

/// A list kept as text, one item per line or comma (what people paste), trimmed, blanks dropped.
pub fn split_list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A list field: a JSON list of strings, or text split by [`split_list`].
pub fn list(values: &Map<String, Value>, key: &str) -> Vec<String> {
    match values.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(Value::String(s)) => split_list(s),
        _ => Vec::new(),
    }
}

pub fn same_email(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instants_round_trip_and_days_count() {
        let at = parse("2026-09-01T10:00:00Z").unwrap();
        assert_eq!(day_of(at), "2026-09-01");
        assert_eq!(parse(&format(at)), Some(at));
        assert_eq!(day_start("2026-09-01"), Some(at - 10 * HOUR_MS));
        assert_eq!(days_between("2026-09-01", "2026-10-01"), Some(30));
        assert_eq!(days_between("2026-09-01", "2026-08-31"), Some(-1));
        assert_eq!(parse("not a date"), None);
    }

    #[test]
    fn lists_split_on_commas_and_lines() {
        assert_eq!(split_list(" a, b\n\nc ,"), vec!["a", "b", "c"]);
        let mut v = Map::new();
        v.insert("x".into(), serde_json::json!(["p", " ", "q"]));
        v.insert("y".into(), serde_json::json!("1.1.1.1, 10.0.0.*"));
        assert_eq!(list(&v, "x"), vec!["p", "q"]);
        assert_eq!(list(&v, "y"), vec!["1.1.1.1", "10.0.0.*"]);
        assert!(list(&v, "z").is_empty());
        assert!(same_email("A@x.com ", "a@X.com"));
    }
}
