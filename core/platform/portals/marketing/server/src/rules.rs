//! Smaller rules: moving posts on the calendar, deciding approvals, which app pop-up shows, and mail preferences
//! (categories and the signed unsubscribe link).

use crate::util::{DAY_MS, HOUR_MS, MINUTE_MS};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// The grace a "now" time gets when a post is moved.
pub const PAST_GRACE_MS: i64 = 60_000;
const MAX_SHIFT_MINUTES: i64 = 365 * 24 * 60;

/// A post can be moved while it is a draft, waiting for approval or scheduled.
pub fn movable(status: &str) -> bool {
    matches!(status, "draft" | "pending-approval" | "scheduled")
}

pub enum Move {
    /// To this instant.
    To(i64),
    /// By `amount` of `unit` (days, hours or minutes).
    By(i64, String),
}

/// Where a post moves, or why it cannot. Moving a scheduled post needs a manager.
pub fn reschedule(
    status: &str,
    current: Option<i64>,
    how: &Move,
    now: i64,
    manager: bool,
) -> Result<i64, String> {
    if !movable(status) {
        return Err(
            "Only a draft, a scheduled post or one waiting for approval can be moved.".into(),
        );
    }
    if status == "scheduled" && !manager {
        return Err("Only a manager can move a post that is already cleared to go out.".into());
    }
    let at = match how {
        Move::To(at) => *at,
        Move::By(amount, unit) => {
            let minutes = match unit.as_str() {
                "days" => 1440,
                "hours" => 60,
                "minutes" => 1,
                _ => return Err("Pick days, hours or minutes.".into()),
            } * amount;
            if *amount == 0 || minutes.abs() > MAX_SHIFT_MINUTES {
                return Err("Enter a whole number other than 0, within one year.".into());
            }
            current.ok_or("This post has no time to move from: pick a new time instead.")?
                + minutes * MINUTE_MS
        }
    };
    if at < now - PAST_GRACE_MS {
        return Err("Pick a time in the future for this post.".into());
    }
    Ok(at)
}

/// Moving to another day keeps the time of day.
pub fn move_to_day(current: i64, from_day: i64, to_day: i64) -> i64 {
    current + (to_day - from_day) * DAY_MS
}

/// An approval decision: the new status, or why it cannot be made.
pub fn decide(status: &str, decision: &str, note: &str) -> Result<&'static str, &'static str> {
    if status != "pending" {
        return Err("This item is not waiting for a decision.");
    }
    let next = match decision {
        "approved" => "approved",
        "changes-requested" => "changes-requested",
        "rejected" => "rejected",
        _ => return Err("Approve it, ask for changes or reject it."),
    };
    if next != "approved" && note.trim().is_empty() {
        return Err("Say why — a note is required when an item is not approved.");
    }
    Ok(next)
}

/// What an approval does to the post it is about: approved posts go on the schedule (or the queue when they have
/// no time), others go back to draft.
pub fn post_after_decision(decision: &str, has_time: bool) -> &'static str {
    match (decision, has_time) {
        ("approved", true) => "scheduled",
        ("approved", false) => "queued",
        _ => "draft",
    }
}

/// A pop-up or in-app message as the app asks for it.
pub struct Popup<'a> {
    pub kind: &'a str,
    pub enabled: bool,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub platform: &'a str,
    /// "any", "phone", "tablet" or "computer".
    pub device: &'a str,
}

/// Shows while enabled, inside its window, on its platform and kind of device.
pub fn popup_shows(p: &Popup, client: &str, device: &str, now: i64) -> bool {
    matches!(p.kind, "popup" | "in-app")
        && p.enabled
        && p.start.is_some_and(|s| s <= now)
        && p.end.is_none_or(|e| now <= e)
        && (p.platform == "all" || p.platform == client)
        && (p.device == "any" || p.device == device)
}

/// The pop-up's own checks before saving.
pub fn check_popup(
    start: Option<i64>,
    end: Option<i64>,
    cta_label: Option<&str>,
    cta_url: Option<&str>,
) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    if start.is_none() {
        out.push(("startAt", "Pick when it starts showing"));
    }
    if let (Some(s), Some(e)) = (start, end)
        && e <= s
    {
        out.push(("endAt", "End date must be after the start date"));
    }
    match (
        cta_label.filter(|s| !s.trim().is_empty()),
        cta_url.filter(|s| !s.trim().is_empty()),
    ) {
        (Some(_), None) => out.push(("ctaUrl", "Give the button a link")),
        (None, Some(_)) => out.push(("ctaLabel", "Give the button a label")),
        _ => {}
    }
    out
}

/// Mail people can switch off, and mail that always goes.
pub const OPTIONAL: [&str; 4] = ["marketing", "service", "notification", "support"];
pub const REQUIRED: [&str; 4] = ["transactional", "authentication", "billing", "legal"];

/// Checks one preference change.
pub fn check_preference(category: &str, enabled: bool) -> Result<(), String> {
    if REQUIRED.contains(&category) {
        if enabled {
            return Ok(());
        }
        return Err(format!(
            "{category} email cannot be switched off — it carries codes, receipts or notices we have to send."
        ));
    }
    if OPTIONAL.contains(&category) {
        Ok(())
    } else {
        Err(format!("\"{category}\" is not a mail category"))
    }
}

/// Opted-out categories after a change.
pub fn apply_preference(opted_out: &[String], category: &str, enabled: bool) -> Vec<String> {
    let mut out: Vec<String> = opted_out
        .iter()
        .filter(|c| *c != category)
        .cloned()
        .collect();
    if !enabled {
        out.push(category.to_owned());
    }
    out.sort_by_key(|c| OPTIONAL.iter().position(|o| o == c).unwrap_or(usize::MAX));
    out
}

/// May mail of `category` go to someone who opted out of `opted_out`? Required mail always may.
pub fn allows(opted_out: &[String], category: &str) -> bool {
    REQUIRED.contains(&category) || !opted_out.iter().any(|c| c == category)
}

/// The unsubscribe link's signature: HMAC-SHA256 over "mail-preference:<email>" with the portal's own key, as hex.
pub fn sign(key: &[u8], org: &str, email: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    mac.update(format!("mail-preference:{org}:{}", email.trim().to_lowercase()).as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Constant-time check of a signature.
pub fn verify(key: &[u8], org: &str, email: &str, signature: &str) -> bool {
    let expected = sign(key, org, email);
    expected.len() == signature.len()
        && expected
            .bytes()
            .zip(signature.bytes())
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// How long ago an hour count is, for "decision time" figures.
#[allow(clippy::cast_precision_loss)]
pub fn hours_between(a: i64, b: i64) -> f64 {
    (b - a) as f64 / HOUR_MS as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn rescheduling() {
        assert_eq!(
            reschedule("draft", None, &Move::To(NOW + HOUR_MS), NOW, false),
            Ok(NOW + HOUR_MS)
        );
        assert_eq!(
            reschedule("draft", None, &Move::To(NOW - 30_000), NOW, false),
            Ok(NOW - 30_000)
        );
        assert_eq!(
            reschedule("draft", None, &Move::To(NOW - 120_000), NOW, false).unwrap_err(),
            "Pick a time in the future for this post."
        );
        assert!(
            reschedule("published", None, &Move::To(NOW), NOW, true)
                .unwrap_err()
                .starts_with("Only a draft")
        );
        assert!(
            reschedule("scheduled", Some(NOW), &Move::To(NOW + 1), NOW, false)
                .unwrap_err()
                .contains("manager")
        );
        assert_eq!(
            reschedule(
                "scheduled",
                Some(NOW),
                &Move::By(1, "days".into()),
                NOW,
                true
            ),
            Ok(NOW + DAY_MS)
        );
        assert_eq!(
            reschedule("draft", Some(NOW), &Move::By(0, "hours".into()), NOW, true).unwrap_err(),
            "Enter a whole number other than 0, within one year."
        );
        assert!(reschedule("draft", Some(NOW), &Move::By(366, "days".into()), NOW, true).is_err());
        assert!(
            reschedule(
                "draft",
                Some(NOW + 2 * DAY_MS),
                &Move::By(-1, "days".into()),
                NOW,
                true
            )
            .is_ok()
        );
        assert!(reschedule("draft", None, &Move::By(1, "days".into()), NOW, true).is_err());
        assert_eq!(move_to_day(NOW, 10, 12), NOW + 2 * DAY_MS);
    }

    #[test]
    fn decisions() {
        assert_eq!(decide("pending", "approved", ""), Ok("approved"));
        assert_eq!(
            decide("pending", "rejected", " "),
            Err("Say why — a note is required when an item is not approved.")
        );
        assert_eq!(
            decide("pending", "changes-requested", "Fix the date"),
            Ok("changes-requested")
        );
        assert_eq!(
            decide("approved", "rejected", "x"),
            Err("This item is not waiting for a decision.")
        );
        assert_eq!(post_after_decision("approved", true), "scheduled");
        assert_eq!(post_after_decision("approved", false), "queued");
        assert_eq!(post_after_decision("rejected", true), "draft");
    }

    #[test]
    fn popups() {
        let p = |platform, enabled, start, end| Popup {
            kind: "popup",
            enabled,
            start,
            end,
            platform,
            device: "any",
        };
        let popup_shows = |p: &Popup, client, now| popup_shows(p, client, "phone", now);
        for (device, shows) in [("phone", true), ("tablet", false)] {
            let aimed = Popup {
                device,
                ..p("all", true, Some(NOW - 1), None)
            };
            assert_eq!(popup_shows(&aimed, "web", NOW), shows);
        }
        assert!(popup_shows(
            &p("all", true, Some(NOW - 1), Some(NOW + 1)),
            "ios",
            NOW
        ));
        assert!(!popup_shows(
            &p("all", false, Some(NOW - 1), Some(NOW + 1)),
            "ios",
            NOW
        ));
        assert!(!popup_shows(
            &p("all", true, Some(NOW + 1), None),
            "ios",
            NOW
        ));
        assert!(!popup_shows(
            &p("all", true, Some(NOW - 2), Some(NOW - 1)),
            "ios",
            NOW
        ));
        assert!(popup_shows(
            &p("android", true, Some(NOW - 1), None),
            "android",
            NOW
        ));
        assert!(!popup_shows(
            &p("android", true, Some(NOW - 1), None),
            "ios",
            NOW
        ));
        assert!(!popup_shows(
            &p("ios", true, Some(NOW - 1), None),
            "web",
            NOW
        ));
        assert!(!popup_shows(
            &Popup {
                kind: "push",
                ..p("all", true, Some(NOW - 1), None)
            },
            "ios",
            NOW
        ));
        assert_eq!(
            check_popup(Some(NOW), Some(NOW), None, None),
            vec![("endAt", "End date must be after the start date")]
        );
        assert_eq!(
            check_popup(Some(NOW), None, Some("Shop"), None),
            vec![("ctaUrl", "Give the button a link")]
        );
        assert_eq!(
            check_popup(Some(NOW), None, None, Some("/offers")),
            vec![("ctaLabel", "Give the button a label")]
        );
        assert!(check_popup(Some(NOW), Some(NOW + 1), Some("Shop"), Some("/offers")).is_empty());
    }

    #[test]
    fn preferences() {
        assert!(check_preference("marketing", false).is_ok());
        assert!(
            check_preference("billing", false)
                .unwrap_err()
                .contains("cannot be switched off")
        );
        assert_eq!(
            check_preference("x", false).unwrap_err(),
            "\"x\" is not a mail category"
        );
        let out = apply_preference(&["support".into()], "marketing", false);
        assert_eq!(out, vec!["marketing", "support"]);
        assert_eq!(apply_preference(&out, "marketing", true), vec!["support"]);
        assert!(!allows(&out, "marketing") && allows(&out, "billing") && allows(&[], "marketing"));
        let key = b"secret";
        let sig = sign(key, "acme", "Asha@Acme.com");
        assert!(verify(key, "acme", "asha@acme.com", &sig));
        assert!(!verify(key, "other", "asha@acme.com", &sig));
        assert!(!verify(key, "acme", "asha@acme.com", "00"));
    }
}
