//! What the Employee portal checks before it writes, with no database in it: a leave request's dates and the days
//! it costs, contact details, a target report, an expense claim and a bank-account change. Messages are the ones the pages show.

use portal_engine::calendar::{
    add_days, calendar_days, days_in_month, each_day, parse_month, round_days, shift_month,
    weekday_numbers, working_days,
};
pub use portal_engine::calendar::{day_name, month_name};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::values::{FieldErrors, is_date, is_email};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::{SystemTime, UNIX_EPOCH};

/// The longest single request, in calendar days.
pub const SPAN_MAX: i64 = 92;
/// How far ahead a request may start, in days.
pub const AHEAD_MAX: i64 = 366;
pub const REASON_MAX: usize = 500;
pub const ADDRESS_MAX: usize = 500;
pub const CONTACT_MAX: usize = 120;
pub const NAME_MAX: usize = 120;
pub const BANK_NAME_MAX: usize = 80;
pub const NOTE_MAX: usize = 1000;
pub const COMMENT_MAX: usize = 2000;
pub const RELATION_MAX: usize = 40;
pub const ACHIEVEMENTS_MAX: usize = 30;
pub const ACHIEVEMENT_TITLE_MAX: usize = 120;
/// A whole target report, as one text for HR.
pub const REPORT_MAX: usize = 8000;
pub const MERCHANT_MAX: usize = 200;
pub const BILL_NUMBER_MAX: usize = 120;

const SECONDS_A_DAY: u64 = 86_400;

fn since_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Today in UTC as a day key, for tests; people work by the organization's own day (`store::today`).
#[cfg(test)]
pub fn today() -> String {
    let days = i64::try_from(since_epoch() / SECONDS_A_DAY).unwrap_or(0);
    add_days("1970-01-01", days)
}

/// Now as RFC 3339 (UTC, whole seconds).
pub fn now_rfc3339() -> String {
    let secs = since_epoch();
    let days = i64::try_from(secs / SECONDS_A_DAY).unwrap_or(0);
    let rest = secs % SECONDS_A_DAY;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        add_days("1970-01-01", days),
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Now as RFC 3339 with milliseconds: a second change in the same second is another moment.
pub fn moment() -> String {
    mongodb::bson::DateTime::now()
        .try_to_rfc3339_string()
        .unwrap_or_else(|_| now_rfc3339())
}

/// A link to a page on the web that a person typed.
pub fn is_web_link(s: &str) -> bool {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/') && !r.contains(char::is_whitespace))
}

/// What is wrong with a form, field by field.
#[derive(Debug, Default)]
pub struct Problems(FieldErrors);

impl Problems {
    /// Keeps the first problem of a field.
    pub fn fail(&mut self, key: &str, message: impl Into<String>) {
        self.0
            .entry(key.to_owned())
            .or_insert_with(|| message.into());
    }

    /// An optional text of at most `max` characters, trimmed.
    pub fn longest(&mut self, key: &str, given: Option<&String>, max: usize) -> Option<String> {
        let out = blank(given);
        if out.as_ref().is_some_and(|t| t.chars().count() > max) {
            self.fail(key, format!("At most {max} characters"));
        }
        out
    }

    /// A day that has to be given; "" when it is wrong.
    pub fn day(&mut self, key: &str, given: Option<&String>) -> String {
        let out = blank(given).filter(|d| is_date(d));
        if out.is_none() {
            self.fail(key, "Choose a day");
        }
        out.unwrap_or_default()
    }

    /// An email address that has to be given; "" when it is wrong.
    pub fn email(&mut self, key: &str, given: Option<&String>) -> String {
        let out = blank(given).filter(|e| is_email(e));
        if out.is_none() {
            self.fail(key, "Choose a person");
        }
        out.unwrap_or_default()
    }

    pub fn done(self) -> ApiResult<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ApiError::invalid(self.0))
        }
    }
}

/// Text of a value, trimmed; None when absent or blank.
pub fn text(values: &Map<String, Value>, key: &str) -> Option<String> {
    values
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn same_email(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The work week and leave rules HR sets (the `work-rules` record), with defaults until HR has saved any.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkRules {
    /// 0 = Sunday … 6 = Saturday.
    pub weekly_offs: Vec<u32>,
    pub leave_year_start_month: u32,
    pub backdate_days: i64,
    /// The day of the month salaries are paid, when HR has told us.
    pub pay_day: Option<u32>,
    pub pays_next_month: bool,
    /// Days before and after a target's due day with a reminder; None: no reminders.
    pub reminders: Option<(i64, i64)>,
    /// Categories of Legal's policies that everyone accepts.
    pub staff_policies: Vec<String>,
}

impl Default for WorkRules {
    fn default() -> Self {
        Self {
            weekly_offs: vec![0, 6],
            leave_year_start_month: 1,
            backdate_days: 30,
            pay_day: None,
            pays_next_month: false,
            reminders: Some((3, 3)),
            staff_policies: Vec::new(),
        }
    }
}

impl WorkRules {
    pub fn from_values(values: Option<&Map<String, Value>>) -> Self {
        let Some(v) = values else {
            return Self::default();
        };
        let list = |key: &str| -> Vec<String> {
            let all = v.get(key).and_then(Value::as_array).into_iter().flatten();
            all.filter_map(Value::as_str).map(str::to_owned).collect()
        };
        let start = text(v, "leaveYearStartMonth")
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|m| (1..=12).contains(m))
            .unwrap_or(1);
        let backdate = v
            .get("backdateDays")
            .and_then(Value::as_i64)
            .map_or(30, |d| d.clamp(0, 90));
        let days = |key: &str| whole(v, key).map_or(3, |d| d.clamp(0, 28));
        let off = v.get("targetReminders").and_then(Value::as_bool) == Some(false);
        Self {
            weekly_offs: weekday_numbers(&list("weeklyOffDays")),
            leave_year_start_month: start,
            backdate_days: backdate,
            pay_day: whole(v, "payDay").and_then(|d| u32::try_from(d.clamp(1, 31)).ok()),
            pays_next_month: text(v, "payTiming").as_deref() == Some("next-month"),
            reminders: (!off).then(|| (days("targetRemindBefore"), days("targetRemindAfter"))),
            staff_policies: list("staffPolicies"),
        }
    }

    /// The salaries whose pay day falls in `month`: the month worked and the date.
    pub fn pay_dates_in(&self, month: &str) -> Option<(String, String)> {
        let day = self.pay_day?;
        let (y, m) = parse_month(month)?;
        let worked = shift_month(month, if self.pays_next_month { -1 } else { 0 });
        Some((
            worked,
            format!("{month}-{:02}", day.min(days_in_month(y, m))),
        ))
    }
}

/// A whole number of a stored value (a number may come back as a float).
#[allow(clippy::cast_possible_truncation)]
fn whole(v: &Map<String, Value>, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_f64).map(|n| n as i64)
}

/// When a target is due: the day HR chose, else the last day of its month.
pub fn due_day(target: &Map<String, Value>) -> Option<String> {
    text(target, "dueDate").or_else(|| Some(month_range(&text(target, "month")?)?.1))
}

/// Is it time to remind someone of something due on `due`?
pub fn remind_on(today: &str, due: &str, (before, after): (i64, i64)) -> bool {
    today >= add_days(due, -before).as_str() && today <= add_days(due, after).as_str()
}

/// A leave request as the apply form (and the preview) sends it.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LeaveInput {
    pub summary: Option<String>,
    pub leave_type: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub half_day: Option<String>,
    pub handover: Option<String>,
}

/// A request whose fields are in order: the dates and the half day.
#[derive(Debug, Clone, PartialEq)]
pub struct LeaveDates {
    pub leave_type: String,
    pub start: String,
    pub end: String,
    pub half_day: Option<String>,
}

pub fn blank(s: Option<&String>) -> Option<String> {
    s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The form's own rules (no records needed): a type, two dates in order, a half day only on one date, at most
/// [`SPAN_MAX`] days. With `need_summary`, the reason too (applying; the preview leaves it out).
pub fn check_leave(input: &LeaveInput, need_summary: bool) -> Result<LeaveDates, FieldErrors> {
    let mut e = FieldErrors::new();
    let leave_type = blank(input.leave_type.as_ref());
    if leave_type.is_none() {
        e.insert("leaveType".into(), "Choose a leave type".into());
    }
    let start = blank(input.start_date.as_ref()).filter(|d| is_date(d));
    let end = blank(input.end_date.as_ref()).filter(|d| is_date(d));
    if start.is_none() {
        e.insert("startDate".into(), "Use a YYYY-MM-DD date".into());
    }
    if end.is_none() {
        e.insert("endDate".into(), "Use a YYYY-MM-DD date".into());
    }
    let half_day = blank(input.half_day.as_ref());
    if let Some(h) = &half_day
        && h != "first-half"
        && h != "second-half"
    {
        e.insert(
            "halfDay".into(),
            "Choose the first or the second half".into(),
        );
    }
    if need_summary {
        match blank(input.summary.as_ref()) {
            None => {
                e.insert("summary".into(), "Say why you need the leave".into());
            }
            Some(s) if s.chars().count() > REASON_MAX => {
                e.insert("summary".into(), format!("At most {REASON_MAX} characters"));
            }
            Some(_) => {}
        }
        if input
            .handover
            .as_ref()
            .is_some_and(|h| h.chars().count() > NOTE_MAX)
        {
            e.insert("handover".into(), format!("At most {NOTE_MAX} characters"));
        }
    }
    if let (Some(s), Some(t)) = (&start, &end) {
        if t < s {
            e.insert(
                "endDate".into(),
                "The last day cannot be before the first day".into(),
            );
        } else if calendar_days(s, t) > SPAN_MAX {
            e.insert(
                "endDate".into(),
                format!("One request can cover at most {SPAN_MAX} days"),
            );
        }
        if half_day.is_some() && s != t {
            e.insert(
                "halfDay".into(),
                "A half day must start and end on the same date".into(),
            );
        }
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(LeaveDates {
        leave_type: leave_type.unwrap_or_default(),
        start: start.unwrap_or_default(),
        end: end.unwrap_or_default(),
        half_day,
    })
}

/// Can leave start and end on these dates: not further back than HR allows, at most a year ahead, not before the
/// joining date, not past the last working day?
pub fn check_window(
    d: &LeaveDates,
    today: &str,
    backdate_days: i64,
    joined: Option<&str>,
    last_day: Option<&str>,
) -> Result<(), String> {
    if d.start.as_str() < add_days(today, -backdate_days).as_str() {
        return Err(format!(
            "Leave can be asked for at most {backdate_days} days back"
        ));
    }
    if d.start.as_str() > add_days(today, AHEAD_MAX).as_str() {
        return Err("Leave can be asked for at most a year ahead".into());
    }
    if joined.is_some_and(|j| d.start.as_str() < j) {
        return Err("Leave cannot start before the joining date".into());
    }
    if last_day.is_some_and(|l| d.end.as_str() > l) {
        return Err("Leave cannot run past the last working day".into());
    }
    Ok(())
}

/// The working days the request costs (weekly days off and holidays cost nothing).
pub fn request_days(d: &LeaveDates, rules: &WorkRules, holidays: &[String]) -> Vec<(String, f64)> {
    working_days(
        &d.start,
        &d.end,
        d.half_day.is_some(),
        &rules.weekly_offs,
        holidays,
    )
}

/// One of the person's live requests: its dates and its half day.
#[derive(Debug, Clone)]
pub struct Booked {
    pub start: String,
    pub end: String,
    pub half_day: Option<String>,
}

/// The first date of `days` an existing live request already holds. Two half days on one date share it only when
/// they are different halves.
pub fn taken_date(
    days: &[(String, f64)],
    half_day: Option<&str>,
    booked: &[Booked],
) -> Option<String> {
    days.iter()
        .map(|(d, _)| d)
        .find(|d| {
            booked.iter().any(|b| {
                b.start.as_str() <= d.as_str()
                    && d.as_str() <= b.end.as_str()
                    && !matches!((half_day, b.half_day.as_deref()), (Some(a), Some(x)) if a != x)
            })
        })
        .cloned()
}

/// The leave balance HR worked out for this type (`profiles.leaveBalances`), when it covers every date: a
/// message when the request needs more than is available. Unpaid types (available null) never run out.
pub fn balance_problem(
    balances: Option<&Value>,
    code: &str,
    days: &[(String, f64)],
) -> Option<String> {
    let b = balances?;
    let (from, to) = (b.get("from")?.as_str()?, b.get("to")?.as_str()?);
    if days
        .iter()
        .any(|(d, _)| d.as_str() < from || d.as_str() > to)
    {
        return None;
    }
    let row = b
        .get("balances")?
        .as_array()?
        .iter()
        .find(|r| r.get("code").and_then(Value::as_str) == Some(code))?;
    let available = row.get("available")?.as_f64()?;
    let need = round_days(days.iter().map(|(_, d)| d).sum());
    if available - need < -1e-9 {
        let name = row.get("name").and_then(Value::as_str).unwrap_or(code);
        return Some(format!(
            "Not enough {name} left: {} day(s) available, this needs {need}",
            available.max(0.0)
        ));
    }
    None
}

/// What is left of the type before and after the request, when HR's balances cover its dates. None for a type that
/// never runs out.
pub fn left_after(
    balances: Option<&Value>,
    code: &str,
    days: &[(String, f64)],
) -> Option<(f64, f64)> {
    let b = balances?;
    let (from, to) = (b.get("from")?.as_str()?, b.get("to")?.as_str()?);
    if days
        .iter()
        .any(|(d, _)| d.as_str() < from || d.as_str() > to)
    {
        return None;
    }
    let available = b
        .get("balances")?
        .as_array()?
        .iter()
        .find(|r| r.get("code").and_then(Value::as_str) == Some(code))?
        .get("available")?
        .as_f64()?;
    let need: f64 = days.iter().map(|(_, d)| d).sum();
    Some((available, round_days(available - need)))
}

/// The holidays HR keeps that fall from `from` to `to` (removed ones left out).
pub fn holidays_between(
    holidays: &[Map<String, Value>],
    from: &str,
    to: &str,
) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = holidays
        .iter()
        .filter(|h| h.get("cancelled").and_then(Value::as_bool) != Some(true))
        .filter_map(|h| {
            let date = text(h, "date")?;
            (from <= date.as_str() && date.as_str() <= to).then(|| {
                (
                    date,
                    text(h, "name").unwrap_or_default(),
                    h.get("optional").and_then(Value::as_bool) == Some(true),
                )
            })
        })
        .collect();
    out.sort();
    out
}

/// Every day of a request that falls in the month `YYYY-MM`.
pub fn month_range(month: &str) -> Option<(String, String)> {
    parse_month(month)?;
    let first = format!("{month}-01");
    let last = each_day(&first, &add_days(&first, 31))
        .into_iter()
        .take_while(|d| d.starts_with(month))
        .last()?;
    Some((first, last))
}

/// The order of two stored values: numbers by size, text by its characters, absent values first.
pub fn compare(a: Option<&Value>, b: Option<&Value>) -> std::cmp::Ordering {
    match (a.and_then(Value::as_f64), b.and_then(Value::as_f64)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => {
            let t = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_owned);
            t(a).cmp(&t(b))
        }
    }
}

/// The contact details an employee may change themselves.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContactInput {
    pub phone: Option<String>,
    pub personal_email: Option<String>,
    pub address: Option<String>,
    pub permanent_address: Option<String>,
    pub emergency_name: Option<String>,
    pub emergency_relation: Option<String>,
    pub emergency_phone: Option<String>,
    /// The record's version when the form was opened: a change made since then answers 409.
    pub version: Option<i64>,
}

/// The emergency contact in one line, as HR keeps it: "Ravi Rao (brother), +91 98765 43210".
pub fn emergency_line(values: &Map<String, Value>) -> Option<String> {
    let part = |k: &str| text(values, k);
    Some(format!(
        "{} ({}), {}",
        part("emergencyName")?,
        part("emergencyRelation")?,
        part("emergencyPhone")?
    ))
}

/// The contact values to save (blank ones become null), or what is wrong.
pub fn check_contact(input: &ContactInput) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let mut out = Map::new();
    let mut put = |key: &str, v: Option<&String>, max: usize, e: &mut FieldErrors| {
        let v = blank(v);
        if let Some(s) = &v
            && s.chars().count() > max
        {
            e.insert(key.into(), format!("At most {max} characters"));
        }
        out.insert(key.into(), v.map_or(Value::Null, Value::String));
    };
    put("phone", input.phone.as_ref(), 40, &mut e);
    put("personalEmail", input.personal_email.as_ref(), 254, &mut e);
    put("address", input.address.as_ref(), ADDRESS_MAX, &mut e);
    put(
        "permanentAddress",
        input.permanent_address.as_ref(),
        ADDRESS_MAX,
        &mut e,
    );
    let emergency = [
        (
            "emergencyName",
            input.emergency_name.as_ref(),
            CONTACT_MAX,
            "Enter their name",
        ),
        (
            "emergencyRelation",
            input.emergency_relation.as_ref(),
            RELATION_MAX,
            "Say who they are to you",
        ),
        (
            "emergencyPhone",
            input.emergency_phone.as_ref(),
            20,
            "Enter their phone number",
        ),
    ];
    let any = emergency.iter().any(|(_, v, _, _)| blank(*v).is_some());
    for (key, v, max, missing) in emergency {
        put(key, v, max, &mut e);
        if any && blank(v).is_none() {
            e.insert(key.into(), missing.into());
        }
    }
    if let Some(Value::String(m)) = out.get("personalEmail")
        && !is_email(m)
    {
        e.insert(
            "personalEmail".into(),
            "Enter a valid personal email".into(),
        );
    }
    if e.is_empty() { Ok(out) } else { Err(e) }
}

/// One thing achieved, in a target report.
#[derive(Debug, Default, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Achievement {
    pub title: String,
    pub details: String,
}

/// What was reached of one goal of a target, by the goal's name.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalResult {
    pub goal: String,
    pub achieved: Option<f64>,
}

/// A goal of a target: "Calls: 200 calls" is Calls and "200 calls". HR's portal checks how they are written.
fn goals_of(text: &str) -> Vec<(&str, &str)> {
    let lines = text.lines().filter_map(|l| l.rsplit_once(':'));
    lines
        .map(|(name, much)| (name.trim(), much.trim()))
        .collect()
}

/// The report on the goals, one a line ("Calls: 180 of 200 calls"); a goal nobody said a number for is left out.
pub fn goal_results(goals: &str, said: &[GoalResult]) -> Result<Value, FieldErrors> {
    let goals = goals_of(goals);
    let mut e = FieldErrors::new();
    let mut out = vec![String::new(); goals.len()];
    for (i, r) in said.iter().enumerate() {
        let of = goals.iter().position(|(name, _)| *name == r.goal.trim());
        match (of, r.achieved) {
            (None, _) => {
                e.insert(
                    format!("goalResults.{i}.goal"),
                    "There is no such goal".into(),
                );
            }
            (_, Some(n)) if !n.is_finite() || n < 0.0 => {
                e.insert(
                    format!("goalResults.{i}.achieved"),
                    "Enter 0 or more".into(),
                );
            }
            (Some(at), Some(n)) => out[at] = format!("{}: {n} of {}", goals[at].0, goals[at].1),
            (Some(_), None) => {}
        }
    }
    out.retain(|l| !l.is_empty());
    match (e.is_empty(), out.is_empty()) {
        (false, _) => Err(e),
        (true, true) => Ok(Value::Null),
        (true, false) => Ok(Value::String(out.join("\n"))),
    }
}

/// A target report.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TargetInput {
    pub achieved_value: Option<f64>,
    pub self_percent: Option<f64>,
    pub self_comment: Option<String>,
    pub achievements: Vec<Achievement>,
    pub goal_results: Vec<GoalResult>,
    /// The target's version when the form was opened: a change made since then answers 409.
    pub version: Option<i64>,
}

/// The achievements worth keeping (rows left empty are dropped), trimmed.
fn achievements_of(input: &TargetInput, e: &mut FieldErrors) -> Vec<Achievement> {
    let mut out = Vec::new();
    for (i, a) in input.achievements.iter().enumerate() {
        let (title, details) = (a.title.trim(), a.details.trim());
        if title.is_empty() && details.is_empty() {
            continue;
        }
        if title.is_empty() {
            e.insert(format!("achievements.{i}.title"), "Name it".into());
        } else if title.chars().count() > ACHIEVEMENT_TITLE_MAX {
            e.insert(
                format!("achievements.{i}.title"),
                format!("At most {ACHIEVEMENT_TITLE_MAX} characters"),
            );
        }
        if details.chars().count() > COMMENT_MAX {
            e.insert(
                format!("achievements.{i}.details"),
                format!("At most {COMMENT_MAX} characters"),
            );
        }
        out.push(Achievement {
            title: title.to_owned(),
            details: details.to_owned(),
        });
    }
    if out.len() > ACHIEVEMENTS_MAX {
        e.insert(
            "achievements".into(),
            format!("At most {ACHIEVEMENTS_MAX} achievements"),
        );
    }
    out
}

/// The report as one text, which is how HR reads it.
fn report_text(comment: Option<&str>, achievements: &[Achievement]) -> String {
    let rows = achievements.iter().enumerate().map(|(i, a)| {
        let details = if a.details.is_empty() {
            String::new()
        } else {
            format!(": {}", a.details)
        };
        format!("{}. {}{details}", i + 1, a.title)
    });
    comment
        .map(str::to_owned)
        .into_iter()
        .chain(rows)
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn check_target(input: &TargetInput) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    match input.self_percent {
        None => {
            e.insert(
                "selfPercent".into(),
                "Completion must be between 0 and 100".into(),
            );
        }
        Some(p) if !(0.0..=100.0).contains(&p) => {
            e.insert(
                "selfPercent".into(),
                "Completion must be between 0 and 100".into(),
            );
        }
        Some(p) if p.fract() != 0.0 => {
            e.insert(
                "selfPercent".into(),
                "Completion must be a whole number".into(),
            );
        }
        Some(_) => {}
    }
    if input
        .achieved_value
        .is_some_and(|v| !v.is_finite() || v < 0.0)
    {
        e.insert("achievedValue".into(), "Enter 0 or more".into());
    }
    let achievements = achievements_of(input, &mut e);
    let comment = blank(input.self_comment.as_ref());
    let report = report_text(comment.as_deref(), &achievements);
    match &comment {
        Some(c) if c.chars().count() > COMMENT_MAX => {
            e.insert(
                "selfComment".into(),
                format!("At most {COMMENT_MAX} characters"),
            );
        }
        _ if report.chars().count() > REPORT_MAX => {
            e.insert(
                "achievements".into(),
                format!("The whole report can have at most {REPORT_MAX} characters"),
            );
        }
        Some(c) if c.chars().count() >= 3 => {}
        None if !achievements.is_empty() => {}
        _ => {
            e.insert("selfComment".into(), "Say what you achieved".into());
        }
    }
    if !e.is_empty() {
        return Err(e);
    }
    let mut out = Map::new();
    out.insert(
        "selfPercent".into(),
        input.self_percent.map_or(Value::Null, Value::from),
    );
    out.insert(
        "achievedValue".into(),
        input.achieved_value.map_or(Value::Null, Value::from),
    );
    out.insert("selfComment".into(), Value::String(report));
    out.insert(
        "reportNote".into(),
        comment.map_or(Value::Null, Value::String),
    );
    out.insert(
        "achievements".into(),
        if achievements.is_empty() {
            Value::Null
        } else {
            Value::String(serde_json::to_string(&achievements).unwrap_or_default())
        },
    );
    Ok(out)
}

/// An expense claim's own rules, for every way a person can write one. The fields' types are the engine's to check.
pub fn check_claim(values: &Map<String, Value>, today: &str) -> Result<(), FieldErrors> {
    let mut e = FieldErrors::new();
    // A form of the app sends it as it was typed.
    let amount = values.get("amount").and_then(|a| match a {
        Value::String(typed) => typed.trim().replace(',', "").parse().ok(),
        other => other.as_f64(),
    });
    if amount.is_some_and(|a| a <= 0.0) {
        e.insert("amount".into(), "Enter an amount greater than 0".into());
    }
    // A day of slack: the server counts in UTC, and the person may already be in tomorrow.
    if text(values, "date").is_some_and(|d| d > add_days(today, 1)) {
        e.insert(
            "date".into(),
            "The spend date cannot be in the future".into(),
        );
    }
    for (key, max) in [
        ("merchant", MERCHANT_MAX),
        ("billNumber", BILL_NUMBER_MAX),
        ("notes", NOTE_MAX),
    ] {
        if text(values, key).is_some_and(|v| v.chars().count() > max) {
            e.insert(key.into(), format!("At most {max} characters"));
        }
    }
    if e.is_empty() { Ok(()) } else { Err(e) }
}

/// A manager's answer on a report's leave.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TeamDecision {
    pub decision: Option<String>,
    pub note: Option<String>,
}

/// `approved` or `declined`, with the note; declining says why.
pub fn check_decision(input: &TeamDecision) -> Result<(String, Option<String>), FieldErrors> {
    let mut e = FieldErrors::new();
    let decision = blank(input.decision.as_ref()).unwrap_or_default();
    if decision != "approved" && decision != "declined" {
        e.insert("decision".into(), "Approve or decline".into());
    }
    let note = blank(input.note.as_ref());
    let length = note.as_ref().map_or(0, |n| n.chars().count());
    if length > REASON_MAX {
        e.insert("note".into(), format!("At most {REASON_MAX} characters"));
    } else if decision == "declined" && length < 3 {
        e.insert("note".into(), "Say why you decline it".into());
    }
    if e.is_empty() {
        Ok((decision, note))
    } else {
        Err(e)
    }
}

/// A new salary account.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BankInput {
    pub account_name: Option<String>,
    pub account_number: Option<String>,
    /// The number typed a second time.
    pub confirm_number: Option<String>,
    pub ifsc: Option<String>,
    pub bank_name: Option<String>,
    pub reason: Option<String>,
    pub proof: Option<Value>,
}

pub fn is_account_number(s: &str) -> bool {
    (6..=18).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn is_ifsc(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 11
        && b[..4].iter().all(u8::is_ascii_uppercase)
        && b[4] == b'0'
        && b[5..]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The bank-change values to save, or what is wrong. The IFSC is upper-cased; the proof must be an uploaded image
/// or PDF.
pub fn check_bank(input: &BankInput) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let name = blank(input.account_name.as_ref());
    match &name {
        Some(n) if n.chars().count() > NAME_MAX => {
            e.insert("accountName".into(), "That name is too long".into());
        }
        Some(n) if n.chars().count() >= 2 => {}
        _ => {
            e.insert("accountName".into(), "Enter the name on the account".into());
        }
    }
    let number = blank(input.account_number.as_ref()).unwrap_or_default();
    if !is_account_number(&number) {
        e.insert(
            "accountNumber".into(),
            "Account number is 6 to 18 digits".into(),
        );
    } else if blank(input.confirm_number.as_ref()).as_deref() != Some(number.as_str()) {
        e.insert(
            "confirmNumber".into(),
            "The two account numbers are not the same".into(),
        );
    }
    let ifsc = blank(input.ifsc.as_ref())
        .unwrap_or_default()
        .to_ascii_uppercase();
    if !is_ifsc(&ifsc) {
        e.insert(
            "ifsc".into(),
            "Enter a valid IFSC (e.g. HDFC0001234)".into(),
        );
    }
    let bank = blank(input.bank_name.as_ref());
    if bank
        .as_ref()
        .is_some_and(|b| b.chars().count() > BANK_NAME_MAX)
    {
        e.insert("bankName".into(), "That bank name is too long".into());
    }
    let reason = blank(input.reason.as_ref());
    if reason
        .as_ref()
        .is_some_and(|r| r.chars().count() > NOTE_MAX)
    {
        e.insert("reason".into(), format!("At most {NOTE_MAX} characters"));
    }
    let proof = input
        .proof
        .clone()
        .filter(|p| p.get("id").and_then(Value::as_str).is_some());
    match &proof {
        None => {
            e.insert(
                "proof".into(),
                "Upload a cancelled cheque or the first page of your passbook".into(),
            );
        }
        Some(p) => {
            let mime = p.get("mime").and_then(Value::as_str).unwrap_or_default();
            if !(mime.starts_with("image/") || mime == "application/pdf") {
                e.insert(
                    "proof".into(),
                    "Upload the proof as an image or a PDF".into(),
                );
            }
        }
    }
    if !e.is_empty() {
        return Err(e);
    }
    let mut out = Map::new();
    out.insert(
        "accountName".into(),
        name.map_or(Value::Null, Value::String),
    );
    out.insert("accountNumber".into(), Value::String(number));
    out.insert("ifsc".into(), Value::String(ifsc));
    out.insert("bankName".into(), bank.map_or(Value::Null, Value::String));
    out.insert("reason".into(), reason.map_or(Value::Null, Value::String));
    out.insert("proof".into(), proof.unwrap_or(Value::Null));
    Ok(out)
}

/// Is this the salary account HR already has (same IFSC, same last four digits)?
pub fn same_account(profile: &Map<String, Value>, number: &str, ifsc: &str) -> bool {
    let masked = text(profile, "bankAccountMasked").unwrap_or_default();
    let last4: String = number
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    text(profile, "ifsc").is_some_and(|i| i.eq_ignore_ascii_case(ifsc))
        && !masked.is_empty()
        && masked.ends_with(&last4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(start: &str, end: &str, half: Option<&str>) -> LeaveInput {
        LeaveInput {
            summary: Some("Family wedding".into()),
            leave_type: Some("casual".into()),
            start_date: Some(start.into()),
            end_date: Some(end.into()),
            half_day: half.map(str::to_owned),
            handover: None,
        }
    }

    #[test]
    fn checks_a_leave_request_like_the_form() {
        let ok = check_leave(&input("2026-12-14", "2026-12-15", None), true).unwrap();
        assert_eq!(ok.start, "2026-12-14");
        let e = check_leave(&input("2026-12-15", "2026-12-14", None), true).unwrap_err();
        assert_eq!(e["endDate"], "The last day cannot be before the first day");
        let e =
            check_leave(&input("2026-12-14", "2026-12-15", Some("first-half")), true).unwrap_err();
        assert_eq!(
            e["halfDay"],
            "A half day must start and end on the same date"
        );
        let e = check_leave(&input("2026-01-01", "2026-04-30", None), true).unwrap_err();
        assert_eq!(e["endDate"], "One request can cover at most 92 days");
        let e = check_leave(&LeaveInput::default(), true).unwrap_err();
        assert_eq!(e["leaveType"], "Choose a leave type");
        assert_eq!(e["startDate"], "Use a YYYY-MM-DD date");
        assert_eq!(e["summary"], "Say why you need the leave");
        // The preview needs no reason.
        let mut no_reason = input("2026-12-14", "2026-12-14", Some("second-half"));
        no_reason.summary = None;
        assert!(check_leave(&no_reason, false).is_ok());
    }

    #[test]
    fn keeps_leave_inside_the_allowed_window() {
        let d = check_leave(&input("2026-11-01", "2026-11-02", None), true).unwrap();
        assert_eq!(
            check_window(&d, "2026-12-12", 30, None, None).unwrap_err(),
            "Leave can be asked for at most 30 days back"
        );
        assert!(check_window(&d, "2026-12-01", 30, Some("2026-10-01"), None).is_ok());
        assert_eq!(
            check_window(&d, "2026-11-05", 30, Some("2026-11-02"), None).unwrap_err(),
            "Leave cannot start before the joining date"
        );
        assert_eq!(
            check_window(&d, "2026-11-05", 30, None, Some("2026-11-01")).unwrap_err(),
            "Leave cannot run past the last working day"
        );
        let far = check_leave(&input("2028-01-03", "2028-01-03", None), true).unwrap();
        assert_eq!(
            check_window(&far, "2026-12-12", 30, None, None).unwrap_err(),
            "Leave can be asked for at most a year ahead"
        );
    }

    #[test]
    fn counts_days_without_offs_and_holidays() {
        let rules = WorkRules::from_values(Some(
            json!({ "weeklyOffDays": ["sat", "sun"], "leaveYearStartMonth": "4", "backdateDays": 10 })
                .as_object()
                .unwrap(),
        ));
        assert_eq!(rules.weekly_offs, [6, 0]);
        assert_eq!(rules.leave_year_start_month, 4);
        assert_eq!(rules.backdate_days, 10);
        // Fri 27 Nov to Tue 1 Dec 2026, Mon 30 Nov a holiday: Fri and Tue.
        let d = check_leave(&input("2026-11-27", "2026-12-01", None), true).unwrap();
        let days = request_days(&d, &rules, &["2026-11-30".to_owned()]);
        assert_eq!(days.len(), 2);
        let weekend = check_leave(&input("2026-11-28", "2026-11-29", None), true).unwrap();
        assert!(request_days(&weekend, &rules, &[]).is_empty());
        assert_eq!(WorkRules::from_values(None), WorkRules::default());
    }

    #[test]
    fn finds_dates_already_taken() {
        let days = vec![("2026-12-14".to_owned(), 0.5)];
        let morning = Booked {
            start: "2026-12-14".into(),
            end: "2026-12-14".into(),
            half_day: Some("first-half".into()),
        };
        assert_eq!(
            taken_date(&days, Some("second-half"), std::slice::from_ref(&morning)),
            None
        );
        assert_eq!(
            taken_date(&days, Some("first-half"), std::slice::from_ref(&morning)),
            Some("2026-12-14".into())
        );
        assert_eq!(
            taken_date(&days, None, &[morning]),
            Some("2026-12-14".into())
        );
    }

    #[test]
    fn checks_the_balance_hr_worked_out() {
        let b = json!({ "year": 2026, "from": "2026-01-01", "to": "2026-12-31", "balances": [
            { "code": "casual", "name": "Casual", "available": 1.5 },
            { "code": "unpaid", "name": "Unpaid", "available": null }
        ]});
        let two = vec![
            ("2026-12-14".to_owned(), 1.0),
            ("2026-12-15".to_owned(), 1.0),
        ];
        assert_eq!(
            balance_problem(Some(&b), "casual", &two).unwrap(),
            "Not enough Casual left: 1.5 day(s) available, this needs 2"
        );
        assert!(balance_problem(Some(&b), "casual", &two[..1]).is_none());
        assert!(balance_problem(Some(&b), "unpaid", &two).is_none());
        let next_year = vec![("2027-01-04".to_owned(), 1.0)];
        assert!(balance_problem(Some(&b), "casual", &next_year).is_none());
        assert!(balance_problem(None, "casual", &two).is_none());
    }

    #[test]
    fn checks_contact_details() {
        let ok = check_contact(&ContactInput {
            phone: Some(" +91 98765 43210 ".into()),
            personal_email: Some(String::new()),
            ..ContactInput::default()
        })
        .unwrap();
        assert_eq!(ok["phone"], "+91 98765 43210");
        assert_eq!(ok["personalEmail"], Value::Null);
        let e = check_contact(&ContactInput {
            personal_email: Some("nope".into()),
            address: Some("x".repeat(501)),
            ..ContactInput::default()
        })
        .unwrap_err();
        assert_eq!(e["personalEmail"], "Enter a valid personal email");
        assert_eq!(e["address"], "At most 500 characters");
    }

    #[test]
    fn an_emergency_contact_is_whole_or_empty() {
        let e = check_contact(&ContactInput {
            emergency_name: Some("Ravi Rao".into()),
            ..ContactInput::default()
        })
        .unwrap_err();
        assert_eq!(e["emergencyRelation"], "Say who they are to you");
        assert_eq!(e["emergencyPhone"], "Enter their phone number");
        let ok = check_contact(&ContactInput {
            emergency_name: Some("Ravi Rao".into()),
            emergency_relation: Some("brother".into()),
            emergency_phone: Some("+91 98765 00000".into()),
            ..ContactInput::default()
        })
        .unwrap();
        assert_eq!(
            emergency_line(&ok).unwrap(),
            "Ravi Rao (brother), +91 98765 00000"
        );
        assert_eq!(
            emergency_line(&check_contact(&ContactInput::default()).unwrap()),
            None
        );
    }

    #[test]
    fn names_months_and_days() {
        assert_eq!(month_name("2026-12"), "December 2026");
        assert_eq!(month_name("soon"), "soon");
        assert_eq!(day_name("2026-01-04"), "4 January 2026");
        assert_eq!(day_name("soon"), "soon");
    }

    #[test]
    fn tells_what_is_left_after_a_request() {
        let b = json!({ "from": "2026-01-01", "to": "2026-12-31", "balances": [
            { "code": "casual", "available": 1.5 }, { "code": "unpaid", "available": null }
        ]});
        let day = [("2026-12-14".to_owned(), 0.5)];
        assert_eq!(left_after(Some(&b), "casual", &day), Some((1.5, 1.0)));
        assert_eq!(left_after(Some(&b), "unpaid", &day), None);
        assert_eq!(
            left_after(Some(&b), "casual", &[("2027-01-04".to_owned(), 1.0)]),
            None
        );
        assert_eq!(left_after(None, "casual", &day), None);
    }

    #[test]
    fn checks_a_claim_and_a_managers_answer() {
        let v = |j: Value| j.as_object().unwrap().clone();
        let e = check_claim(
            &v(json!({ "amount": 0, "date": "2026-12-14", "merchant": "x".repeat(201) })),
            "2026-12-12",
        )
        .unwrap_err();
        assert_eq!(e["amount"], "Enter an amount greater than 0");
        assert_eq!(e["date"], "The spend date cannot be in the future");
        assert_eq!(e["merchant"], "At most 200 characters");
        assert!(
            check_claim(
                &v(json!({ "amount": 5, "date": "2026-12-13" })),
                "2026-12-12"
            )
            .is_ok()
        );

        let answer = |d: &str, n: &str| {
            check_decision(&TeamDecision {
                decision: Some(d.into()),
                note: Some(n.into()),
            })
        };
        assert_eq!(answer("approved", " "), Ok(("approved".into(), None)));
        assert_eq!(
            answer("declined", "ok").unwrap_err()["note"],
            "Say why you decline it"
        );
        assert_eq!(
            answer("maybe", "").unwrap_err()["decision"],
            "Approve or decline"
        );
        assert_eq!(
            answer("approved", &"x".repeat(501)).unwrap_err()["note"],
            "At most 500 characters"
        );
    }

    #[test]
    fn a_report_is_one_text_for_hr() {
        let row = |t: &str, d: &str| Achievement {
            title: t.into(),
            details: d.into(),
        };
        let report = TargetInput {
            self_percent: Some(90.0),
            self_comment: Some("A good month".into()),
            achievements: vec![
                row(" Ten deals ", "two above plan"),
                row("", ""),
                row("Hired Ravi", ""),
            ],
            ..TargetInput::default()
        };
        let out = check_target(&report).unwrap();
        assert_eq!(
            out["selfComment"],
            "A good month\n1. Ten deals: two above plan\n2. Hired Ravi"
        );
        assert_eq!(out["reportNote"], "A good month");
        assert_eq!(
            out["achievements"],
            r#"[{"title":"Ten deals","details":"two above plan"},{"title":"Hired Ravi","details":""}]"#
        );
        // Achievements alone are a report too.
        let mut rows_only = report.clone();
        rows_only.self_comment = None;
        assert_eq!(check_target(&rows_only).unwrap()["reportNote"], Value::Null);

        let mut bad = report.clone();
        bad.achievements = vec![row("", "no name"), row(&"x".repeat(121), &"y".repeat(2001))];
        let e = check_target(&bad).unwrap_err();
        assert_eq!(e["achievements.0.title"], "Name it");
        assert_eq!(e["achievements.1.title"], "At most 120 characters");
        assert_eq!(e["achievements.1.details"], "At most 2000 characters");
        bad.achievements = vec![row("x", ""); 31];
        assert_eq!(
            check_target(&bad).unwrap_err()["achievements"],
            "At most 30 achievements"
        );
        bad.achievements = vec![row("x", &"y".repeat(1900)); 5];
        assert_eq!(
            check_target(&bad).unwrap_err()["achievements"],
            "The whole report can have at most 8000 characters"
        );
    }

    #[test]
    fn checks_a_target_report() {
        let ok = TargetInput {
            achieved_value: Some(12.0),
            self_percent: Some(80.0),
            self_comment: Some("Closed twelve deals".into()),
            ..TargetInput::default()
        };
        assert_eq!(check_target(&ok).unwrap()["selfPercent"], 80.0);
        let e = check_target(&TargetInput {
            self_percent: Some(101.0),
            ..ok.clone()
        })
        .unwrap_err();
        assert_eq!(e["selfPercent"], "Completion must be between 0 and 100");
        let e = check_target(&TargetInput {
            self_percent: Some(50.5),
            self_comment: Some("ok".into()),
            ..ok
        })
        .unwrap_err();
        assert_eq!(e["selfPercent"], "Completion must be a whole number");
        assert_eq!(e["selfComment"], "Say what you achieved");
    }

    #[test]
    fn checks_a_bank_change() {
        let good = BankInput {
            account_name: Some("Asha Rao".into()),
            account_number: Some("123456789012".into()),
            confirm_number: Some("123456789012".into()),
            ifsc: Some("hdfc0001234".into()),
            bank_name: None,
            reason: None,
            proof: Some(
                json!({ "id": "f1", "name": "cheque.pdf", "mime": "application/pdf", "size": 10 }),
            ),
        };
        assert_eq!(check_bank(&good).unwrap()["ifsc"], "HDFC0001234");
        let e = check_bank(&BankInput {
            account_number: Some("12345".into()),
            ifsc: Some("HDFC1234567".into()),
            proof: None,
            account_name: Some("A".into()),
            ..good.clone()
        })
        .unwrap_err();
        assert_eq!(e["accountNumber"], "Account number is 6 to 18 digits");
        assert_eq!(e["ifsc"], "Enter a valid IFSC (e.g. HDFC0001234)");
        assert_eq!(e["accountName"], "Enter the name on the account");
        assert_eq!(
            e["proof"],
            "Upload a cancelled cheque or the first page of your passbook"
        );
        let e = check_bank(&BankInput {
            confirm_number: Some("123456789013".into()),
            ..good.clone()
        })
        .unwrap_err();
        assert_eq!(
            e["confirmNumber"],
            "The two account numbers are not the same"
        );
        let e = check_bank(&BankInput {
            proof: Some(json!({ "id": "f1", "mime": "text/csv" })),
            ..good
        })
        .unwrap_err();
        assert_eq!(e["proof"], "Upload the proof as an image or a PDF");
        let profile = json!({ "ifsc": "HDFC0001234", "bankAccountMasked": "••••9012" });
        assert!(same_account(
            profile.as_object().unwrap(),
            "123456789012",
            "HDFC0001234"
        ));
        assert!(!same_account(
            profile.as_object().unwrap(),
            "123456789013",
            "HDFC0001234"
        ));
    }

    #[test]
    fn orders_numbers_and_text() {
        use std::cmp::Ordering;
        assert_eq!(compare(Some(&json!(2)), Some(&json!(10))), Ordering::Less);
        assert_eq!(
            compare(Some(&json!("2026-12")), Some(&json!("2026-11"))),
            Ordering::Greater
        );
        assert_eq!(compare(None, Some(&json!("a"))), Ordering::Less);
    }

    #[test]
    fn knows_today_and_months() {
        assert!(is_date(&today()));
    }

    #[test]
    fn a_pay_day_fits_the_month_and_belongs_to_the_month_worked() {
        let rules = |timing: &str, day: i64| {
            let v = serde_json::json!({ "payDay": day, "payTiming": timing });
            WorkRules::from_values(v.as_object())
        };
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(
            rules("same-month", 31).pay_dates_in("2026-02"),
            pair("2026-02", "2026-02-28")
        );
        assert_eq!(
            rules("next-month", 5).pay_dates_in("2026-01"),
            pair("2025-12", "2026-01-05")
        );
        assert_eq!(WorkRules::default().pay_dates_in("2026-01"), None);
        assert_eq!(rules("same-month", 5).pay_dates_in("soon"), None);
    }

    #[test]
    fn a_target_is_due_on_its_day_or_at_the_end_of_its_month_and_reminded_around_it() {
        let due = |v: serde_json::Value| due_day(v.as_object().unwrap());
        assert_eq!(
            due(serde_json::json!({ "month": "2026-02" })).unwrap(),
            "2026-02-28"
        );
        let own = serde_json::json!({ "month": "2026-02", "dueDate": "2026-02-10" });
        assert_eq!(due(own).unwrap(), "2026-02-10");
        assert_eq!(due(serde_json::json!({})), None);
        let on = |today: &str| remind_on(today, "2026-02-28", (3, 1));
        assert!(!on("2026-02-24") && on("2026-02-25") && on("2026-03-01") && !on("2026-03-02"));
        let off = serde_json::json!({ "targetReminders": false, "targetRemindBefore": 9 });
        assert_eq!(WorkRules::from_values(off.as_object()).reminders, None);
        let nine = serde_json::json!({ "targetRemindBefore": 9, "targetRemindAfter": 90 });
        assert_eq!(
            WorkRules::from_values(nine.as_object()).reminders,
            Some((9, 28))
        );
        assert!(now_rfc3339().ends_with('Z'));
        assert_eq!(
            month_range("2026-02"),
            Some(("2026-02-01".into(), "2026-02-28".into()))
        );
        assert_eq!(month_range("2026-13"), None);
        let hols = vec![
            json!({ "name": "Christmas", "date": "2026-12-25" })
                .as_object()
                .unwrap()
                .clone(),
            json!({ "name": "Gone", "date": "2026-12-26", "cancelled": true })
                .as_object()
                .unwrap()
                .clone(),
        ];
        assert_eq!(
            holidays_between(&hols, "2026-12-01", "2026-12-31"),
            [("2026-12-25".to_owned(), "Christmas".to_owned(), false)]
        );
    }
}
