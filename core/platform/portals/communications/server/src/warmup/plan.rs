//! The arithmetic of a warm-up, free of the database so each rule is tested alone: how many mails a mailbox sends
//! today, whether now is inside the sending window, whether the next mail is due, and what the health and status are.

pub const DAY_MS: i64 = 86_400_000;
/// The health window: the share of inbox over the last 7 days.
pub const HEALTH_DAYS: i64 = 7;
/// A mail not found in the receiving mailbox after this long counts as lost.
pub const NOT_FOUND_AFTER_MS: i64 = DAY_MS;
/// Ready for real mail: this many days of warm-up and a health above [`READY_HEALTH`].
pub const READY_AFTER_DAYS: i64 = 14;
pub const READY_HEALTH: i64 = 90;
/// Below this a mailbox with enough mail to judge needs recovery.
pub const RECOVERY_HEALTH: i64 = 70;
/// The fewest mails found before a health score means anything.
pub const MIN_SAMPLE: i64 = 5;
/// The most mailboxes in one pool.
pub const MAX_MAILBOXES: usize = 100;

/// Hard limits every saved plan is checked against.
pub const PER_DAY_MAX: i64 = 100;
pub const RAMP_MAX: i64 = 10;
pub const RATE_MAX: i64 = 100;
pub const FAILURE_RATE_MAX: i64 = 50;

/// What a mailbox is doing, as the status field says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Warming,
    Ready,
    NeedsRecovery,
    Paused,
    Error,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Warming => "warming",
            Status::Ready => "ready",
            Status::NeedsRecovery => "needs-recovery",
            Status::Paused => "paused",
            Status::Error => "error",
        }
    }

    pub fn parse(s: &str) -> Status {
        match s {
            "warming" => Status::Warming,
            "ready" => Status::Ready,
            "needs-recovery" => Status::NeedsRecovery,
            "error" => Status::Error,
            _ => Status::Paused,
        }
    }
}

/// The settings of the plan that the arithmetic needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    pub start_per_day: i64,
    pub ramp_per_day: i64,
    pub max_per_day: i64,
    pub weekdays_only: bool,
    pub window_start: String,
    pub window_end: String,
}

/// The wall clock in the plan's time zone: the weekday (0 is Sunday) and the minutes since midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub weekday: u32,
    pub minutes: i64,
}

/// Day 1 is the day warm-up was first switched on.
pub fn day_number(started_ms: Option<i64>, now_ms: i64) -> i64 {
    started_ms.map_or(1, |s| ((now_ms - s) / DAY_MS + 1).max(1))
}

/// Today's number of new warm-up mails: the start plus the ramp for every day since, never above the cap. A mailbox in
/// recovery sends half (at least one), the way providers slow down a mailbox whose mail lands in spam.
pub fn daily_quota(day: i64, rules: &Rules, cap: Option<i64>, recovering: bool) -> i64 {
    let most = cap.unwrap_or(rules.max_per_day);
    if most <= 0 {
        return 0;
    }
    let planned = most.min(rules.start_per_day + rules.ramp_per_day * (day - 1));
    if recovering {
        (planned / 2).max(1)
    } else {
        planned
    }
}

/// Minutes since midnight of `09:00`; None when it is not a time of day.
pub fn minutes_of(clock: &str) -> Option<i64> {
    let (h, m) = clock.split_once(':')?;
    let digits = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) {
        return None;
    }
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// How far through today's sending window now is, 0 to 1; None outside it, or on a weekend when weekdays only.
pub fn window_progress(clock: Clock, rules: &Rules) -> Option<f64> {
    if rules.weekdays_only && matches!(clock.weekday, 0 | 6) {
        return None;
    }
    let (start, end) = (
        minutes_of(&rules.window_start)?,
        minutes_of(&rules.window_end)?,
    );
    if clock.minutes < start || clock.minutes >= end {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    Some((clock.minutes - start + 1) as f64 / (end - start) as f64)
}

/// Whether the next mail is due: today's quota is spread evenly over the window, so a mailbox never sends its whole
/// day in one burst.
pub fn is_due(quota: i64, sent_today: i64, progress: Option<f64>) -> bool {
    let Some(progress) = progress else {
        return false;
    };
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let should = (quota as f64 * progress).ceil() as i64;
    sent_today < quota && sent_today < should
}

/// The inbox share of the mail found, as a whole percentage; None before there is enough to say.
pub fn health_score(inbox: i64, total: i64) -> Option<i64> {
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    (total >= MIN_SAMPLE).then(|| (inbox as f64 / total as f64 * 100.0).round() as i64)
}

/// Ready after 14 days above 90 percent; needs recovery below 70 once there is a sample.
pub fn status_for(health: Option<i64>, day: i64) -> Status {
    match health {
        None => Status::Warming,
        Some(h) if h < RECOVERY_HEALTH => Status::NeedsRecovery,
        Some(h) if day >= READY_AFTER_DAYS && h > READY_HEALTH => Status::Ready,
        Some(_) => Status::Warming,
    }
}

/// Failed sends as a whole percentage of attempts.
pub fn failure_rate(failed: i64, attempts: i64) -> i64 {
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    if attempts > 0 {
        (failed as f64 / attempts as f64 * 100.0).round() as i64
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules {
            start_per_day: 2,
            ramp_per_day: 1,
            max_per_day: 40,
            weekdays_only: false,
            window_start: "09:00".into(),
            window_end: "19:00".into(),
        }
    }

    #[test]
    fn day_one_is_the_day_it_was_switched_on() {
        assert_eq!(day_number(None, 5 * DAY_MS), 1);
        assert_eq!(day_number(Some(DAY_MS), DAY_MS), 1);
        assert_eq!(day_number(Some(DAY_MS), DAY_MS + DAY_MS - 1), 1);
        assert_eq!(day_number(Some(DAY_MS), 3 * DAY_MS), 3);
        assert_eq!(day_number(Some(9 * DAY_MS), DAY_MS), 1, "never below one");
    }

    #[test]
    fn the_quota_ramps_up_to_the_cap_and_halves_in_recovery() {
        let r = rules();
        assert_eq!(daily_quota(1, &r, None, false), 2);
        assert_eq!(daily_quota(10, &r, None, false), 11);
        assert_eq!(daily_quota(100, &r, None, false), 40);
        assert_eq!(daily_quota(100, &r, Some(7), false), 7);
        assert_eq!(daily_quota(10, &r, None, true), 5);
        assert_eq!(daily_quota(1, &r, Some(1), true), 1, "at least one");
        assert_eq!(
            daily_quota(1, &r, Some(0), true),
            0,
            "a mailbox set to send none sends none"
        );
        assert_eq!(daily_quota(5, &r, Some(0), false), 0);
    }

    #[test]
    fn times_of_day_are_two_digits_each() {
        assert_eq!(minutes_of("09:30"), Some(570));
        assert_eq!(minutes_of("23:59"), Some(1439));
        for bad in ["9:30", "24:00", "12:60", "12-30", "ab:cd", "", "12:3x"] {
            assert_eq!(minutes_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_window_has_a_start_an_end_and_weekends() {
        let r = rules();
        let at = |weekday, minutes| Clock { weekday, minutes };
        assert_eq!(window_progress(at(2, 539), &r), None, "before");
        assert_eq!(
            window_progress(at(2, 1140), &r),
            None,
            "at the end it is over"
        );
        assert!((window_progress(at(2, 540), &r).unwrap() - 1.0 / 600.0).abs() < 1e-9);
        assert!((window_progress(at(2, 1139), &r).unwrap() - 1.0).abs() < 1e-9);
        let weekdays = Rules {
            weekdays_only: true,
            ..rules()
        };
        assert_eq!(window_progress(at(0, 600), &weekdays), None);
        assert_eq!(window_progress(at(6, 600), &weekdays), None);
        assert!(window_progress(at(1, 600), &weekdays).is_some());
        assert!(window_progress(at(6, 600), &r).is_some());
        let broken = Rules {
            window_start: "x".into(),
            ..rules()
        };
        assert_eq!(window_progress(at(2, 600), &broken), None);
        let broken = Rules {
            window_end: "x".into(),
            ..rules()
        };
        assert_eq!(window_progress(at(2, 600), &broken), None);
    }

    #[test]
    fn the_day_is_spread_over_the_window() {
        // 4 mails in a window: the first is due at once, the second after a quarter of it.
        assert!(!is_due(4, 0, None));
        assert!(is_due(4, 0, Some(0.01)));
        assert!(!is_due(4, 1, Some(0.2)));
        assert!(is_due(4, 1, Some(0.3)));
        assert!(!is_due(4, 4, Some(1.0)), "the quota is done");
        assert!(!is_due(0, 0, Some(1.0)), "a quota of nothing sends nothing");
    }

    #[test]
    fn health_needs_a_sample_and_status_follows_it() {
        assert_eq!(health_score(4, 4), None);
        assert_eq!(health_score(5, 5), Some(100));
        assert_eq!(health_score(2, 3 + 2), Some(40));
        assert_eq!(health_score(2, 3), None);
        assert_eq!(health_score(1, 6), Some(17));
        assert_eq!(health_score(9, 12), Some(75));
        assert_eq!(status_for(None, 30), Status::Warming);
        assert_eq!(status_for(Some(69), 30), Status::NeedsRecovery);
        assert_eq!(status_for(Some(70), 30), Status::Warming);
        assert_eq!(status_for(Some(91), 13), Status::Warming, "not 14 days yet");
        assert_eq!(status_for(Some(91), 14), Status::Ready);
        assert_eq!(
            status_for(Some(90), 14),
            Status::Warming,
            "above 90, not 90"
        );
    }

    #[test]
    fn failures_are_a_share_of_the_attempts() {
        assert_eq!(failure_rate(0, 0), 0);
        assert_eq!(failure_rate(1, 3), 33);
        assert_eq!(failure_rate(2, 3), 67);
        assert_eq!(failure_rate(5, 5), 100);
    }

    #[test]
    fn statuses_are_named_by_their_words() {
        for s in [
            Status::Warming,
            Status::Ready,
            Status::NeedsRecovery,
            Status::Paused,
            Status::Error,
        ] {
            assert_eq!(Status::parse(s.as_str()), s);
        }
        assert_eq!(Status::parse("something else"), Status::Paused);
    }
}
