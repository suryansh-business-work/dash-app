//! Account deletion requests: a request waits the organization's retention days before the account is removed, so
//! the person can change their mind; staff see how many days each one has left.

use crate::clock::{days_between, text};
use portal_engine::calendar::add_days;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const NOTE_MAX: usize = 500;
pub const REASON_MAX: usize = 1000;

/// The day the account goes: the request day plus the retention days.
pub fn scheduled_for(requested: &str, retention_days: i64) -> String {
    add_days(requested, retention_days)
}

/// Whole days until the deletion runs: 0 once the day has come, None for a closed request or one with no date.
pub fn days_remaining(values: &Map<String, Value>, today: &str) -> Option<i64> {
    if text(values, "status").as_deref() != Some("pending") {
        return None;
    }
    let scheduled = text(values, "scheduledDeleteAt")?;
    days_between(today, &scheduled).map(|d| d.max(0))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RequestInput {
    pub email: String,
    pub name: Option<String>,
    pub reason: Option<String>,
    pub channel: Option<String>,
    pub requested_at: Option<String>,
    /// The phone a customer proved in an app; it stands in the place of an email. Never taken from a request's body.
    #[serde(skip)]
    pub phone: Option<String>,
}

pub const CHANNELS: [&str; 4] = ["app", "website", "email", "support"];

/// A new request's values, dated `today` unless it says when it was asked, scheduled by the retention days.
pub fn check_request(
    input: &RequestInput,
    today: &str,
    retention_days: i64,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let phone = input.phone.as_deref().map(str::trim).unwrap_or("");
    let email = match phone {
        "" => input.email.trim().to_lowercase(),
        phone => phone.to_owned(),
    };
    if phone.is_empty() && !portal_engine::values::is_email(&email) {
        e.insert(
            "email".into(),
            "Enter an email address like name@example.com.".into(),
        );
    }
    let reason = input.reason.as_deref().map(str::trim).unwrap_or("");
    if reason.chars().count() > REASON_MAX {
        e.insert(
            "reason".into(),
            format!("Use at most {REASON_MAX} characters."),
        );
    }
    let channel = input.channel.as_deref().unwrap_or("app");
    if !CHANNELS.contains(&channel) {
        e.insert("channel".into(), "Pick one of the options.".into());
    }
    let requested = input
        .requested_at
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .unwrap_or(today);
    if !portal_engine::values::is_date(requested) {
        e.insert("requestedAt".into(), "Use a date like 2026-12-31.".into());
    } else if requested > today {
        e.insert(
            "requestedAt".into(),
            "A request cannot be dated in the future.".into(),
        );
    }
    if !e.is_empty() {
        return Err(e);
    }
    let mut v = Map::new();
    v.insert("email".into(), json!(email));
    v.insert(
        "name".into(),
        json!(
            input
                .name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
        ),
    );
    v.insert(
        "reason".into(),
        if reason.is_empty() {
            Value::Null
        } else {
            json!(reason)
        },
    );
    v.insert("channel".into(), json!(channel));
    v.insert("status".into(), json!("pending"));
    v.insert("requestedAt".into(), json!(requested));
    v.insert(
        "scheduledDeleteAt".into(),
        json!(scheduled_for(requested, retention_days)),
    );
    Ok(v)
}

/// A note that closes a request: required to reject, optional to complete.
pub fn check_note(note: Option<&str>, required: bool) -> Result<Option<String>, FieldErrors> {
    let n = note.map(str::trim).unwrap_or("");
    let mut e = FieldErrors::new();
    if required && n.is_empty() {
        e.insert("note".into(), "Say why the request is rejected.".into());
    } else if n.chars().count() > NOTE_MAX {
        e.insert("note".into(), format!("Use at most {NOTE_MAX} characters."));
    }
    if e.is_empty() {
        Ok((!n.is_empty()).then(|| n.to_owned()))
    } else {
        Err(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(status: &str, scheduled: Option<&str>) -> Map<String, Value> {
        let mut v = Map::new();
        v.insert("status".into(), json!(status));
        v.insert("scheduledDeleteAt".into(), json!(scheduled));
        v
    }

    #[test]
    fn days_left_count_down_to_zero_and_stop_when_closed() {
        assert_eq!(
            days_remaining(&values("pending", Some("2026-12-31")), "2026-12-01"),
            Some(30)
        );
        assert_eq!(
            days_remaining(&values("pending", Some("2026-12-01")), "2026-12-01"),
            Some(0)
        );
        assert_eq!(
            days_remaining(&values("pending", Some("2026-11-20")), "2026-12-01"),
            Some(0)
        );
        assert_eq!(
            days_remaining(&values("completed", Some("2026-12-31")), "2026-12-01"),
            None
        );
        assert_eq!(days_remaining(&values("pending", None), "2026-12-01"), None);
    }

    #[test]
    fn a_request_is_scheduled_by_the_retention_days() {
        let input = RequestInput {
            email: " Person@Example.com ".into(),
            ..RequestInput::default()
        };
        let v = check_request(&input, "2026-12-12", 30).unwrap();
        assert_eq!(v["email"], "person@example.com");
        assert_eq!(v["requestedAt"], "2026-12-12");
        assert_eq!(v["scheduledDeleteAt"], "2027-01-11");
        assert_eq!(v["status"], "pending");
        let late = RequestInput {
            email: "a@b.co".into(),
            requested_at: Some("2026-12-13".into()),
            ..RequestInput::default()
        };
        assert_eq!(
            check_request(&late, "2026-12-12", 30).unwrap_err()["requestedAt"],
            "A request cannot be dated in the future."
        );
        let bad = RequestInput {
            email: "nope".into(),
            channel: Some("fax".into()),
            ..RequestInput::default()
        };
        assert_eq!(check_request(&bad, "2026-12-12", 30).unwrap_err().len(), 2);
    }

    #[test]
    fn notes() {
        assert_eq!(
            check_note(None, true).unwrap_err()["note"],
            "Say why the request is rejected."
        );
        assert_eq!(check_note(Some("  "), false).unwrap(), None);
        assert_eq!(
            check_note(Some(" done "), false).unwrap().as_deref(),
            Some("done")
        );
        assert!(check_note(Some(&"x".repeat(501)), false).is_err());
    }
}
