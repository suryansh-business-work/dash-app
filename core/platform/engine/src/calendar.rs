//! Calendar arithmetic on day keys (`YYYY-MM-DD`) and month keys (`YYYY-MM`), shared by every portal that counts
//! days (leave, payroll, calendars). Keys are plain calendar dates: no time zone, so every server counts the same.

use crate::values::{civil_from_days, days_from_civil, parse_date};

/// The longest range [`each_day`] walks: a leave year with room to spare.
pub const MAX_WALK_DAYS: usize = 400;

/// Days since 1970-01-01, or None for a key that is not a date.
pub fn day_number(key: &str) -> Option<i64> {
    parse_date(key).map(|(y, m, d)| days_from_civil(y, m, d))
}

/// The day key `days` after (or before, when negative) `key`; `key` itself when it is not a date.
pub fn add_days(key: &str, days: i64) -> String {
    day_number(key).map_or_else(|| key.to_owned(), |n| civil_from_days(n + days))
}

/// 0 = Sunday … 6 = Saturday, or None for a key that is not a date.
pub fn weekday(key: &str) -> Option<u32> {
    // 1970-01-01 was a Thursday (4).
    day_number(key).map(|n| u32::try_from((n + 4).rem_euclid(7)).unwrap_or(0))
}

/// A day as people say it: "Fri 25 Dec". Empty when it is no date.
pub fn day_label(key: &str) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = key.get(5..7).and_then(|m| m.parse::<usize>().ok());
    let day = key.get(8..10).and_then(|d| d.parse::<u32>().ok());
    match (
        weekday(key),
        month.and_then(|m| MONTHS.get(m.wrapping_sub(1))),
        day,
    ) {
        (Some(w), Some(month), Some(day)) => format!("{} {day} {month}", DAYS[w as usize]),
        _ => String::new(),
    }
}

/// Every day key from `from` to `to`, both included (at most [`MAX_WALK_DAYS`]). Empty when `to` is before `from`.
pub fn each_day(from: &str, to: &str) -> Vec<String> {
    let (Some(a), Some(b)) = (day_number(from), day_number(to)) else {
        return Vec::new();
    };
    (a..=b).take(MAX_WALK_DAYS).map(civil_from_days).collect()
}

/// Inclusive count of calendar days from `from` to `to` (0 when backwards or not dates).
pub fn calendar_days(from: &str, to: &str) -> i64 {
    match (day_number(from), day_number(to)) {
        (Some(a), Some(b)) if b >= a => b - a + 1,
        _ => 0,
    }
}

/// `(year, month)` of a `YYYY-MM` key.
pub fn parse_month(key: &str) -> Option<(i64, u32)> {
    let b = key.as_bytes();
    if b.len() != 7 || b[4] != b'-' {
        return None;
    }
    let y: i64 = key[0..4].parse().ok()?;
    let m: u32 = key[5..7].parse().ok()?;
    ((1..=12).contains(&m) && (1900..=2100).contains(&y)).then_some((y, m))
}

pub fn month_key(year: i64, month: u32) -> String {
    format!("{year:04}-{month:02}")
}

pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 30,
    }
}

/// Days in a `YYYY-MM` month (30 for a key that is not a month).
pub fn month_length(month: &str) -> u32 {
    parse_month(month).map_or(30, |(y, m)| days_in_month(y, m))
}

pub fn first_day_of(month: &str) -> String {
    format!("{month}-01")
}

pub fn last_day_of(month: &str) -> String {
    format!("{month}-{:02}", month_length(month))
}

/// The month `by` months after (or before) `month`; `month` itself when it is not a month key.
pub fn shift_month(month: &str, by: i64) -> String {
    let Some((y, m)) = parse_month(month) else {
        return month.to_owned();
    };
    let index = y * 12 + i64::from(m) - 1 + by;
    month_key(
        index.div_euclid(12),
        u32::try_from(index.rem_euclid(12)).unwrap_or(0) + 1,
    )
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "2026-12" as "December 2026"; anything else as it is.
pub fn month_name(month: &str) -> String {
    parse_month(month).map_or_else(
        || month.to_owned(),
        |(y, m)| format!("{} {y}", MONTHS[m as usize - 1]),
    )
}

/// "2026-12-04" as "4 December 2026"; anything else as it is.
pub fn day_name(day: &str) -> String {
    match (parse_date(day), day.get(..7)) {
        (Some((_, _, d)), Some(month)) => format!("{d} {}", month_name(month)),
        _ => day.to_owned(),
    }
}

/// Whole years from one day key to another, the way a birthday counts them.
pub fn years_between(from: &str, to: &str) -> i64 {
    match (parse_date(from), parse_date(to)) {
        (Some((fy, fm, fd)), Some((ty, tm, td))) => {
            let mut years = ty - fy;
            if (tm, td) < (fm, fd) {
                years -= 1;
            }
            years
        }
        _ => 0,
    }
}

/// Day counts (leave) are kept in halves and quarters: two decimals keep a monthly share of 1.25 exact.
pub fn round_days(days: f64) -> f64 {
    (days * 100.0).round() / 100.0
}

/// Weekday names as settings store them (`sun` … `sat`) to [`weekday`] numbers; unknown names are skipped.
pub fn weekday_numbers(names: &[String]) -> Vec<u32> {
    const NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    names
        .iter()
        .filter_map(|n| NAMES.iter().position(|d| d == n))
        .filter_map(|i| u32::try_from(i).ok())
        .collect()
}

/// Is `key` a working day: not one of the weekly days off ([`weekday`] numbers) and not a holiday?
pub fn is_working_day(key: &str, weekly_offs: &[u32], holidays: &[String]) -> bool {
    weekday(key).is_some_and(|d| !weekly_offs.contains(&d)) && !holidays.iter().any(|h| h == key)
}

/// The working days from `from` to `to` and how much of each a request takes: 1 for a whole day, 0.5 for a half
/// day. Weekly days off and holidays inside the range cost nothing.
pub fn working_days(
    from: &str,
    to: &str,
    half_day: bool,
    weekly_offs: &[u32],
    holidays: &[String],
) -> Vec<(String, f64)> {
    each_day(from, to)
        .into_iter()
        .filter(|k| is_working_day(k, weekly_offs, holidays))
        .map(|k| (k, if half_day { 0.5 } else { 1.0 }))
        .collect()
}

/// The total of [`working_days`].
pub fn total_days(days: &[(String, f64)]) -> f64 {
    round_days(days.iter().map(|(_, d)| d).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_has_a_short_name() {
        assert_eq!(day_label("2026-12-25"), "Fri 25 Dec");
        assert_eq!(day_label("2027-01-03"), "Sun 3 Jan");
        assert_eq!(day_label("soon"), "");
    }

    #[test]
    fn counts_working_days_without_offs_and_holidays() {
        // 2026-11-27 is a Friday; Saturday and Sunday are off; 2026-11-30 is a holiday.
        let offs = weekday_numbers(&["sat".into(), "sun".into(), "nope".into()]);
        assert_eq!(offs, [6, 0]);
        let holidays = vec!["2026-11-30".to_owned()];
        let days = working_days("2026-11-27", "2026-12-01", false, &offs, &holidays);
        assert_eq!(
            days,
            [
                ("2026-11-27".to_owned(), 1.0),
                ("2026-12-01".to_owned(), 1.0)
            ]
        );
        assert!((total_days(&days) - 2.0).abs() < f64::EPSILON);
        let half = working_days("2026-11-27", "2026-11-27", true, &offs, &holidays);
        assert!((total_days(&half) - 0.5).abs() < f64::EPSILON);
        assert!(working_days("2026-11-28", "2026-11-29", false, &offs, &holidays).is_empty());
        assert!((round_days(1.0 / 3.0) - 0.33).abs() < f64::EPSILON);
    }

    #[test]
    fn moves_across_month_year_and_leap_day_boundaries() {
        assert_eq!(add_days("2026-02-28", 1), "2026-03-01");
        assert_eq!(add_days("2028-02-28", 1), "2028-02-29");
        assert_eq!(add_days("2026-01-01", -1), "2025-12-31");
        assert_eq!(add_days("not-a-date", 3), "not-a-date");
    }

    #[test]
    fn names_the_weekday() {
        assert_eq!(weekday("2026-11-28"), Some(6));
        assert_eq!(weekday("2026-11-30"), Some(1));
        assert_eq!(weekday("2026-12-25"), Some(5));
        assert_eq!(weekday("2026-02-30"), None);
    }

    #[test]
    fn writes_months_and_days_in_words() {
        assert_eq!(month_name("2026-12"), "December 2026");
        assert_eq!(day_name("2026-01-04"), "4 January 2026");
        assert_eq!(
            (month_name("soon"), day_name("")),
            ("soon".into(), String::new())
        );
    }

    #[test]
    fn walks_every_day_inclusive() {
        assert_eq!(
            each_day("2026-01-30", "2026-02-02"),
            ["2026-01-30", "2026-01-31", "2026-02-01", "2026-02-02"]
        );
        assert!(each_day("2026-02-02", "2026-01-30").is_empty());
        assert_eq!(calendar_days("2026-01-01", "2026-01-31"), 31);
        assert_eq!(each_day("2026-01-01", "2028-01-01").len(), MAX_WALK_DAYS);
    }

    #[test]
    fn knows_month_ends_and_shifts_months() {
        assert_eq!(last_day_of("2026-02"), "2026-02-28");
        assert_eq!(last_day_of("2028-02"), "2028-02-29");
        assert_eq!(last_day_of("2026-12"), "2026-12-31");
        assert_eq!(shift_month("2026-12", 1), "2027-01");
        assert_eq!(shift_month("2026-01", -1), "2025-12");
        assert_eq!(shift_month("2026-01", -13), "2024-12");
        assert_eq!(parse_month("2026-13"), None);
        assert_eq!(years_between("2000-06-15", "2026-06-14"), 25);
        assert_eq!(years_between("2000-06-15", "2026-06-15"), 26);
    }
}
