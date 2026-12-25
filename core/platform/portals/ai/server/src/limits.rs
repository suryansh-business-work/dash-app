//! AI usage limits, with no database and no clock in them: the calendar period an allowance is counted in, the
//! ceilings in force for a person, a channel or an app, how much of them is used, and whether the next call may run.
//!
//! A limit is an allowance of USD (and, when set, tokens) for one period, kept for three kinds of thing: a person,
//! a channel (web, mobile, the portals) and a single app or portal. The same call counts against all three, and the
//! first one that is used up blocks the next call.

use crate::util::{flag, iso, list, midnight, num, round1, round6, same_email, text, text_or};
use portal_engine::calendar::{add_days, day_number, weekday};
use serde::Serialize;
use serde_json::{Map, Value};

/// The share of an allowance after which it is shown as nearly used.
pub const NEAR_LIMIT_PERCENT: f64 = 80.0;
/// The bounds every form and every API call is held to.
pub const MAX_USD: f64 = 100_000.0;
pub const MAX_TOKENS: f64 = 10_000_000_000.0;
pub const MAX_NOTE: usize = 300;
pub const REASON_MIN: usize = 10;
pub const REASON_MAX: usize = 500;
/// The channels that carry a budget out of the box; background work and anything else have none until set.
pub const BUDGETED_CHANNELS: [&str; 3] = ["web", "mobile", "portal"];
pub const CHANNELS: [&str; 6] = ["web", "mobile", "portal", "own-ai-app", "system", "other"];
/// Calls made through a person's own AI app run on their own subscription: counted, never limited.
pub const OWN_AI_APP: &str = "own-ai-app";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Person,
    Channel,
    App,
    /// Everything the organization uses together: only its monthly budget (`budget`), never a limit to set.
    Organization,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "person" => Some(Self::Person),
            "channel" => Some(Self::Channel),
            "app" => Some(Self::App),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Channel => "channel",
            Self::App => "app",
            Self::Organization => "organization",
        }
    }
}

/// ISO day of the week: Monday 1 … Sunday 7.
fn iso_weekday(day: &str) -> i64 {
    match weekday(day) {
        Some(0) | None => 7,
        Some(d) => i64::from(d),
    }
}

/// The ISO week key (`2026-W49`) of a day: the week belongs to the year its Thursday falls in.
fn iso_week(day: &str) -> String {
    let thursday = add_days(day, 4 - iso_weekday(day));
    let year = &thursday[0..4];
    let jan1 = format!("{year}-01-01");
    let ordinal = day_number(&thursday).unwrap_or(0) - day_number(&jan1).unwrap_or(0);
    format!("{year}-W{:02}", ordinal / 7 + 1)
}

/// The counter key of the period `today` falls in: `2026-12`, `2026-W49` or `2026-12-01`.
pub fn period_key(period: Period, today: &str) -> String {
    match period {
        Period::Day => today.to_owned(),
        Period::Week => iso_week(today),
        Period::Month => today[0..7].to_owned(),
    }
}

/// The first day of the period `today` falls in.
pub fn first_day(period: Period, today: &str) -> String {
    match period {
        Period::Day => today.to_owned(),
        Period::Week => add_days(today, 1 - iso_weekday(today)),
        Period::Month => format!("{}-01", &today[0..7]),
    }
}

/// The first day of the NEXT period.
pub fn next_first_day(period: Period, today: &str) -> String {
    match period {
        Period::Day => add_days(today, 1),
        Period::Week => add_days(today, 8 - iso_weekday(today)),
        Period::Month => {
            let year: i64 = today[0..4].parse().unwrap_or(1970);
            let month: u32 = today[5..7].parse().unwrap_or(1);
            if month == 12 {
                format!("{}-01-01", year + 1)
            } else {
                format!("{year}-{:02}-01", month + 1)
            }
        }
    }
}

/// When the period started and when every allowance starts again, as instants in the admin's time zone.
pub fn period_bounds(period: Period, today: &str, offset_min: i64) -> (i64, i64) {
    (
        midnight(&first_day(period, today), offset_min),
        midnight(&next_first_day(period, today), offset_min),
    )
}

/// Everything the limits are computed from (the `limit-settings` record).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    pub period: Period,
    pub default_person_usd: f64,
    pub default_person_tokens: Option<f64>,
    pub default_channel_usd: f64,
    pub exempt_features: Vec<String>,
    pub email_admins: bool,
    pub email_people: bool,
    pub alert_emails: Vec<String>,
    pub utc_offset_minutes: i64,
    /// USD for the whole organization per calendar month; None = no budget.
    pub monthly_budget_usd: Option<f64>,
    pub budget_warn_percent: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            period: Period::Month,
            default_person_usd: 5.0,
            default_person_tokens: None,
            default_channel_usd: 5.0,
            exempt_features: Vec::new(),
            email_admins: true,
            email_people: true,
            alert_emails: Vec::new(),
            utc_offset_minutes: 330,
            monthly_budget_usd: None,
            budget_warn_percent: NEAR_LIMIT_PERCENT,
        }
    }
}

impl Settings {
    /// The settings record's values; the shipped defaults for anything missing.
    pub fn from_values(v: Option<&Map<String, Value>>) -> Self {
        let d = Self::default();
        let Some(v) = v else { return d };
        #[allow(clippy::cast_possible_truncation)]
        let offset = num(v, "utcOffsetMinutes")
            .map_or(d.utc_offset_minutes, |n| n.round() as i64)
            .clamp(-12 * 60, 14 * 60);
        Self {
            enabled: flag(v, "enabled", d.enabled),
            period: text(v, "period")
                .and_then(|p| Period::parse(&p))
                .unwrap_or(d.period),
            default_person_usd: num(v, "defaultPersonUsd").unwrap_or(d.default_person_usd),
            default_person_tokens: num(v, "defaultPersonTokens").filter(|n| *n >= 1.0),
            default_channel_usd: num(v, "defaultChannelUsd").unwrap_or(d.default_channel_usd),
            exempt_features: list(v, "exemptFeatures"),
            email_admins: flag(v, "emailAdmins", d.email_admins),
            email_people: flag(v, "emailPeople", d.email_people),
            alert_emails: list(v, "alertEmails"),
            utc_offset_minutes: offset,
            monthly_budget_usd: num(v, "monthlyBudgetUsd"),
            budget_warn_percent: num(v, "budgetWarnPercent")
                .unwrap_or(d.budget_warn_percent)
                .clamp(1.0, 99.0),
        }
    }
}

/// The limit of one person, channel or app (a `limits` record). No record: the default applies.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rule {
    pub limit_usd: Option<f64>,
    pub limit_tokens: Option<f64>,
    pub unlimited: bool,
    pub blocked: bool,
    pub bonus_usd: f64,
    pub bonus_period: String,
    pub note: String,
}

impl Rule {
    pub fn from_values(v: &Map<String, Value>) -> Self {
        Self {
            limit_usd: num(v, "limitUsd"),
            limit_tokens: num(v, "limitTokens"),
            unlimited: flag(v, "unlimited", false),
            blocked: flag(v, "blocked", false),
            bonus_usd: num(v, "bonusUsd").unwrap_or(0.0),
            bonus_period: text_or(v, "bonusPeriod"),
            note: text_or(v, "note"),
        }
    }
}

/// One thing a call counts against.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    pub scope: Scope,
    pub key: String,
}

impl Target {
    pub fn new(scope: Scope, key: &str) -> Self {
        let key = key.trim();
        let key = if scope == Scope::Person {
            key.to_lowercase()
        } else {
            key.to_owned()
        };
        Self { scope, key }
    }
}

/// Everything one call counts against: its person (when known), its channel and its app.
pub fn targets_of(person: &str, channel: &str, app: &str) -> Vec<Target> {
    let mut out = Vec::new();
    if !person.trim().is_empty() {
        out.push(Target::new(Scope::Person, person));
    }
    let channel = if CHANNELS.contains(&channel) {
        channel
    } else {
        "other"
    };
    out.push(Target::new(Scope::Channel, channel));
    out.push(Target::new(
        Scope::App,
        if app.trim().is_empty() { "other" } else { app },
    ));
    out
}

/// What one target used in the period.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Used {
    pub cost_usd: f64,
    pub tokens: f64,
    pub calls: u64,
    pub blocked_calls: u64,
    pub last_at: Option<String>,
}

/// Where an allowance stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    Near,
    Reached,
    Blocked,
    Unlimited,
}

/// What stopped a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Blocked,
    Usd,
    Tokens,
}

/// One allowance resolved for this moment: the ceiling, what is used, and where that leaves it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Allowance {
    pub scope: Scope,
    pub key: String,
    /// USD for the period; None = no USD ceiling.
    pub limit_usd: Option<f64>,
    /// Tokens for the period; None = no token ceiling.
    pub limit_tokens: Option<f64>,
    /// The part of `limit_usd` granted for this period only.
    pub bonus_usd: f64,
    pub used_usd: f64,
    pub used_tokens: f64,
    pub calls: u64,
    pub blocked_calls: u64,
    /// How much of the tighter ceiling is used, 0 and up; 0 when there is no ceiling.
    pub percent: f64,
    pub state: State,
    /// True when an admin set this one, false when it follows the default.
    pub custom: bool,
    pub note: String,
    pub last_at: Option<String>,
}

/// The ceilings in force: `(limit_usd, limit_tokens, bonus_usd)`.
pub fn ceilings(
    target: &Target,
    settings: &Settings,
    rule: Option<&Rule>,
    period: &str,
) -> (Option<f64>, Option<f64>, f64) {
    if rule.is_some_and(|r| r.unlimited) {
        return (None, None, 0.0);
    }
    let default_usd = match target.scope {
        Scope::Person => Some(settings.default_person_usd),
        Scope::Channel if BUDGETED_CHANNELS.contains(&target.key.as_str()) => {
            Some(settings.default_channel_usd)
        }
        _ => None,
    };
    let base = rule.and_then(|r| r.limit_usd).or(default_usd);
    let bonus = rule
        .filter(|r| r.bonus_period == period)
        .map_or(0.0, |r| r.bonus_usd);
    let default_tokens = if target.scope == Scope::Person {
        settings.default_person_tokens
    } else {
        None
    };
    (
        base.map(|b| round6(b + bonus)),
        rule.and_then(|r| r.limit_tokens).or(default_tokens),
        if base.is_some() { bonus } else { 0.0 },
    )
}

/// How much of one ceiling is used; a ceiling of zero is used up before the first call.
fn share(used: f64, limit: Option<f64>) -> f64 {
    match limit {
        None => 0.0,
        Some(l) if l <= 0.0 => 100.0,
        Some(l) => used / l * 100.0,
    }
}

/// One allowance as it stands right now.
pub fn resolve(
    target: &Target,
    settings: &Settings,
    rule: Option<&Rule>,
    used: &Used,
    period: &str,
) -> Allowance {
    let (limit_usd, limit_tokens, bonus_usd) = ceilings(target, settings, rule, period);
    let used_usd = round6(used.cost_usd);
    let percent = round1(share(used_usd, limit_usd).max(share(used.tokens, limit_tokens)));
    let state = if rule.is_some_and(|r| r.blocked) {
        State::Blocked
    } else if limit_usd.is_none() && limit_tokens.is_none() {
        State::Unlimited
    } else if percent >= 100.0 {
        State::Reached
    } else if percent >= NEAR_LIMIT_PERCENT {
        State::Near
    } else {
        State::Ok
    };
    Allowance {
        scope: target.scope,
        key: target.key.clone(),
        limit_usd,
        limit_tokens,
        bonus_usd,
        used_usd,
        used_tokens: used.tokens,
        calls: used.calls,
        blocked_calls: used.blocked_calls,
        percent,
        state,
        custom: rule
            .is_some_and(|r| r.limit_usd.is_some() || r.limit_tokens.is_some() || r.unlimited),
        note: rule.map(|r| r.note.clone()).unwrap_or_default(),
        last_at: used.last_at.clone(),
    }
}

/// Why the next call may not run on this allowance, or None when it may.
pub fn stop_reason(a: &Allowance) -> Option<Reason> {
    match a.state {
        State::Blocked => Some(Reason::Blocked),
        State::Reached => {
            let over_usd = a.limit_usd.is_some_and(|l| a.used_usd >= l);
            Some(if over_usd {
                Reason::Usd
            } else {
                Reason::Tokens
            })
        }
        _ => None,
    }
}

/// A channel in words.
pub fn channel_name(key: &str) -> String {
    match key {
        "web" => "Web".into(),
        "mobile" => "Mobile app".into(),
        "portal" => "Portals".into(),
        "own-ai-app" => "Own AI apps".into(),
        "system" => "Background work".into(),
        "other" => "Other".into(),
        k => k.into(),
    }
}

/// "$5.00".
pub fn money(n: f64) -> String {
    format!("${n:.2}")
}

/// "12,345".
pub fn thousands(n: f64) -> String {
    #[allow(clippy::cast_possible_truncation)]
    let digits = (n.round() as i64).abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0.0 { format!("-{out}") } else { out }
}

/// Why a call was refused, in full, so the screen that shows it needs no second read.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Refusal {
    pub scope: Scope,
    pub key: String,
    pub reason: Reason,
    pub limit_usd: Option<f64>,
    pub limit_tokens: Option<f64>,
    pub used_usd: f64,
    pub used_tokens: f64,
    pub period: Period,
    pub resets_at: String,
    pub message: String,
}

fn owner_of(a: &Allowance) -> String {
    match a.scope {
        Scope::Person => "Your".into(),
        Scope::Channel => format!("The {}", channel_name(&a.key)),
        Scope::App | Scope::Organization => format!("The {}", a.key),
    }
}

/// The refusal of a call on `a`, for `reason`; the allowance starts again at `resets_at`.
pub fn refusal(a: &Allowance, reason: Reason, period: Period, resets_at: i64) -> Refusal {
    let message = match reason {
        Reason::Blocked => match a.scope {
            Scope::Person => {
                "AI usage is switched off for your account. You can request it from an admin."
                    .into()
            }
            Scope::Channel => format!("AI usage is switched off for {}.", channel_name(&a.key)),
            Scope::App | Scope::Organization => {
                format!("AI usage is switched off for {}.", a.key)
            }
        },
        _ => {
            let limit = if reason == Reason::Usd {
                format!("${}", a.limit_usd.unwrap_or(0.0))
            } else {
                format!("{} token", thousands(a.limit_tokens.unwrap_or(0.0)))
            };
            format!(
                "{} AI usage limit of {limit} is used up. It starts again on {}. You can request more.",
                owner_of(a),
                &iso(resets_at)[0..10]
            )
        }
    };
    Refusal {
        scope: a.scope,
        key: a.key.clone(),
        reason,
        limit_usd: a.limit_usd,
        limit_tokens: a.limit_tokens,
        used_usd: a.used_usd,
        used_tokens: a.used_tokens,
        period,
        resets_at: iso(resets_at),
        message,
    }
}

/// The used figure as the ceiling is set: dollars, or tokens when only tokens are limited.
pub fn used_text(a: &Allowance) -> String {
    if a.limit_usd.is_none() && a.limit_tokens.is_some() {
        format!("{} tokens", thousands(a.used_tokens))
    } else {
        money(a.used_usd)
    }
}

/// The ceiling in words: "$5.00", "$5.00 / 2,000 tokens", "No limit".
pub fn limit_text(a: &Allowance) -> String {
    match (a.limit_usd, a.limit_tokens) {
        (None, None) => "No limit".into(),
        (Some(u), None) => money(u),
        (None, Some(t)) => format!("{} tokens", thousands(t)),
        (Some(u), Some(t)) => format!("{} / {} tokens", money(u), thousands(t)),
    }
}

/// Is `key` a target that can carry a limit of `scope`?
pub fn check_target(scope: Scope, key: &str) -> Result<(), &'static str> {
    let key = key.trim();
    match scope {
        Scope::Person if key.contains('@') && key.len() <= 254 => Ok(()),
        Scope::Person => Err("Enter the person's email."),
        Scope::Channel if CHANNELS.contains(&key) => Ok(()),
        Scope::Channel => Err("That channel is not known."),
        Scope::App if !key.is_empty() && key.len() <= 60 => Ok(()),
        Scope::App => Err("Enter the app or portal id, e.g. crm."),
        Scope::Organization => Err("The organization has a monthly budget instead."),
    }
}

/// Only a platform admin changes their own allowance; anybody else needs a second person.
pub fn is_own(target: &Target, actor: &str) -> bool {
    target.scope == Scope::Person && same_email(&target.key, actor)
}

/// Input of "set a limit".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LimitInput {
    pub limit_usd: Option<f64>,
    pub limit_tokens: Option<f64>,
    pub unlimited: bool,
    pub note: String,
}

fn usd_error(n: f64, min: f64) -> Option<String> {
    if !n.is_finite() {
        Some("Enter a number.".into())
    } else if n < min {
        Some(format!("Enter {min} or more."))
    } else if n > MAX_USD {
        Some(format!("Enter {MAX_USD} or less."))
    } else {
        None
    }
}

fn note_error(note: &str) -> Option<String> {
    (note.chars().count() > MAX_NOTE).then(|| format!("Use {MAX_NOTE} characters at most."))
}

/// The field errors of a limit, by field key; empty when it may be saved.
pub fn check_limit(input: &LimitInput) -> Map<String, Value> {
    let mut e = Map::new();
    if let Some(m) = input.limit_usd.and_then(|n| usd_error(n, 0.0)) {
        e.insert("limitUsd".into(), Value::String(m));
    }
    if let Some(t) = input.limit_tokens {
        let m = if t.fract() != 0.0 {
            Some("Enter a whole number.".to_owned())
        } else if t < 1.0 {
            Some("Enter 1 or more.".into())
        } else if t > MAX_TOKENS {
            Some(format!("Enter {MAX_TOKENS} or less."))
        } else {
            None
        };
        if let Some(m) = m {
            e.insert("limitTokens".into(), Value::String(m));
        }
    }
    if let Some(m) = note_error(&input.note) {
        e.insert("note".into(), Value::String(m));
    }
    e
}

/// The field errors of "give extra".
pub fn check_extra(amount: f64, note: &str) -> Map<String, Value> {
    let mut e = Map::new();
    if let Some(m) = usd_error(amount, 0.01) {
        e.insert("amountUsd".into(), Value::String(m));
    }
    if let Some(m) = note_error(note) {
        e.insert("note".into(), Value::String(m));
    }
    e
}

/// The field errors of a request for more.
pub fn check_request(amount: f64, reason: &str) -> Map<String, Value> {
    let mut e = Map::new();
    if !amount.is_finite() {
        e.insert("amountUsd".into(), "Enter an amount in USD".into());
    } else if amount < 0.01 {
        e.insert("amountUsd".into(), "Enter at least 0.01 USD".into());
    } else if amount > MAX_USD {
        e.insert(
            "amountUsd".into(),
            format!("The most you can ask for is {MAX_USD} USD").into(),
        );
    }
    let n = reason.trim().chars().count();
    if n < REASON_MIN {
        e.insert(
            "reason".into(),
            format!("Say what you need it for in at least {REASON_MIN} characters").into(),
        );
    } else if n > REASON_MAX {
        e.insert(
            "reason".into(),
            format!("The reason can be {REASON_MAX} characters at most").into(),
        );
    }
    e
}

/// The field errors of an answer to a request: an approval needs an amount, a decline needs a note.
pub fn check_decision(approve: bool, amount: Option<f64>, note: &str) -> Map<String, Value> {
    let mut e = Map::new();
    if approve {
        if let Some(m) = amount.and_then(|n| usd_error(n, 0.01)) {
            e.insert("amountUsd".into(), Value::String(m));
        }
    } else if note.trim().is_empty() {
        e.insert("note".into(), "Say why you decline.".into());
    }
    if let Some(m) = note_error(note) {
        e.insert("note".into(), Value::String(m));
    }
    e
}

/// The new limit when an approval raises it for every period: the base limit (without this period's extra) plus
/// the amount, capped.
pub fn raised_limit(a: &Allowance, amount: f64) -> f64 {
    let base = a.limit_usd.unwrap_or(0.0) - a.bonus_usd;
    round6((base + amount).min(MAX_USD))
}

/// The new extra when more is given for this period: on top of whatever this period already had; an extra from an
/// earlier period is not room in this one.
pub fn added_bonus(rule: Option<&Rule>, period: &str, amount: f64) -> f64 {
    let current = rule
        .filter(|r| r.bonus_period == period)
        .map_or(0.0, |r| r.bonus_usd);
    round6(current + amount)
}

/// One email saying an allowance is used up (a `limit-alerts` record, sent by the Communications portal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitAlert {
    pub recipient: String,
    pub subject: String,
    pub body: String,
}

/// Who hears that an allowance is used up: the person it belongs to (`emailPeople`) and the alert addresses
/// (`emailAdmins` with `alertEmails`). A blocked allowance alerts nobody: someone switched it off on purpose.
pub fn limit_alerts(settings: &Settings, r: &Refusal) -> Vec<LimitAlert> {
    if r.reason == Reason::Blocked {
        return Vec::new();
    }
    let who = match r.scope {
        Scope::Channel => channel_name(&r.key),
        _ => r.key.clone(),
    };
    let day = r.resets_at.get(0..10).unwrap_or(&r.resets_at);
    let every = match r.period {
        Period::Day => "daily",
        Period::Week => "weekly",
        Period::Month => "monthly",
    };
    let mut out: Vec<LimitAlert> = Vec::new();
    if settings.email_people && r.scope == Scope::Person && r.key.contains('@') {
        out.push(LimitAlert {
            recipient: r.key.clone(),
            subject: "Your AI usage limit is used up".into(),
            body: r.message.clone(),
        });
    }
    if settings.email_admins {
        for to in &settings.alert_emails {
            let to = to.trim().to_lowercase();
            if to.contains('@') && !out.iter().any(|a| a.recipient == to) {
                out.push(LimitAlert {
                    recipient: to,
                    subject: format!("AI usage limit used up: {who}"),
                    body: format!(
                        "The {every} AI usage limit of {who} is used up. Its next calls are refused until {day}, unless you raise the limit or give extra."
                    ),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::instant_ms;

    fn settings() -> Settings {
        Settings::default()
    }

    fn rule() -> Rule {
        Rule::default()
    }

    fn used(cost: f64, tokens: f64) -> Used {
        Used {
            cost_usd: cost,
            tokens,
            calls: 3,
            ..Used::default()
        }
    }

    fn person() -> Target {
        Target::new(Scope::Person, "u1@acme.com")
    }

    fn today_in_india(at: &str) -> String {
        crate::util::day_of(instant_ms(at).unwrap(), 330)
    }

    #[test]
    fn names_the_calendar_period_in_the_admin_zone_not_utc() {
        // 20:00 UTC on the 30th is already 01:30 on 1 December in India.
        let today = today_in_india("2026-11-30T20:00:00Z");
        assert_eq!(period_key(Period::Month, &today), "2026-12");
        assert_eq!(period_key(Period::Day, &today), "2026-12-01");
        assert_eq!(period_key(Period::Week, &today), "2026-W49");
        assert_eq!(period_key(Period::Week, "2027-01-01"), "2026-W53");
        assert_eq!(period_key(Period::Week, "2026-01-01"), "2026-W01");
    }

    #[test]
    fn starts_and_ends_at_local_midnight() {
        let today = today_in_india("2026-12-01T06:00:00Z");
        let at = |p| {
            let (s, e) = period_bounds(p, &today, 330);
            (iso(s), iso(e))
        };
        assert_eq!(
            at(Period::Month),
            (
                "2026-11-30T18:30:00.000Z".into(),
                "2026-12-31T18:30:00.000Z".into()
            )
        );
        assert_eq!(
            at(Period::Day),
            (
                "2026-11-30T18:30:00.000Z".into(),
                "2026-12-01T18:30:00.000Z".into()
            )
        );
        // 1 December 2026 is a Tuesday: the week runs Monday 30 November to Monday 7 December.
        assert_eq!(
            at(Period::Week),
            (
                "2026-11-29T18:30:00.000Z".into(),
                "2026-12-06T18:30:00.000Z".into()
            )
        );
    }

    #[test]
    fn rolls_into_the_next_month_within_a_year() {
        let today = today_in_india("2026-08-15T06:00:00Z");
        assert_eq!(
            iso(period_bounds(Period::Month, &today, 330).1),
            "2026-08-31T18:30:00.000Z"
        );
        assert_eq!(next_first_day(Period::Month, "2026-12-15"), "2027-01-01");
    }

    #[test]
    fn gives_a_person_and_each_budgeted_channel_the_default_and_everything_else_no_ceiling() {
        let s = settings();
        assert_eq!(ceilings(&person(), &s, None, "2026-12").0, Some(5.0));
        let more = Settings {
            default_channel_usd: 8.0,
            ..settings()
        };
        assert_eq!(
            ceilings(&Target::new(Scope::Channel, "web"), &more, None, "2026-12").0,
            Some(8.0)
        );
        assert_eq!(
            ceilings(&Target::new(Scope::Channel, "system"), &s, None, "2026-12").0,
            None
        );
        assert_eq!(
            ceilings(&Target::new(Scope::App, "crm"), &s, None, "2026-12").0,
            None
        );
    }

    #[test]
    fn applies_the_default_token_ceiling_to_people_only() {
        let s = Settings {
            default_person_tokens: Some(1000.0),
            ..settings()
        };
        assert_eq!(ceilings(&person(), &s, None, "2026-12").1, Some(1000.0));
        assert_eq!(
            ceilings(&Target::new(Scope::Channel, "web"), &s, None, "2026-12").1,
            None
        );
        let own = Rule {
            limit_tokens: Some(50.0),
            ..rule()
        };
        assert_eq!(ceilings(&person(), &s, Some(&own), "2026-12").1, Some(50.0));
    }

    #[test]
    fn adds_extra_only_in_the_period_it_was_given_for() {
        let extra = Rule {
            bonus_usd: 3.0,
            bonus_period: "2026-12".into(),
            ..rule()
        };
        assert_eq!(
            ceilings(&person(), &settings(), Some(&extra), "2026-12"),
            (Some(8.0), None, 3.0)
        );
        assert_eq!(
            ceilings(&person(), &settings(), Some(&extra), "2027-01"),
            (Some(5.0), None, 0.0)
        );
        // Extra on something with no ceiling is not a ceiling.
        let crm = Target::new(Scope::App, "crm");
        assert_eq!(
            ceilings(&crm, &settings(), Some(&extra), "2026-12"),
            (None, None, 0.0)
        );
    }

    #[test]
    fn reads_the_state_off_the_tighter_of_the_two_ceilings() {
        let at = |cost: f64, tokens: f64, r: Option<&Rule>| {
            resolve(&person(), &settings(), r, &used(cost, tokens), "2026-12")
        };
        assert_eq!(at(0.0, 0.0, None).state, State::Ok);
        assert_eq!(at(3.99, 0.0, None).state, State::Ok);
        assert_eq!(at(4.0, 0.0, None).state, State::Near);
        assert_eq!(at(5.0, 0.0, None).state, State::Reached);
        assert!((at(9.0, 0.0, None).percent - 180.0).abs() < f64::EPSILON);
        let tokens = Rule {
            limit_tokens: Some(1000.0),
            ..rule()
        };
        let near = at(1.0, 900.0, Some(&tokens));
        assert_eq!((near.state, near.percent), (State::Near, 90.0));
        assert_eq!(at(1.0, 1000.0, Some(&tokens)).state, State::Reached);
        let unlimited = at(
            50.0,
            0.0,
            Some(&Rule {
                unlimited: true,
                ..rule()
            }),
        );
        assert_eq!(
            (
                unlimited.state,
                unlimited.percent,
                unlimited.limit_usd,
                unlimited.custom
            ),
            (State::Unlimited, 0.0, None, true)
        );
        let blocked = at(
            0.0,
            0.0,
            Some(&Rule {
                blocked: true,
                note: "abuse".into(),
                ..rule()
            }),
        );
        assert_eq!(
            (blocked.state, blocked.note.as_str(), blocked.custom),
            (State::Blocked, "abuse", false)
        );
    }

    #[test]
    fn treats_a_limit_of_zero_as_used_up_before_the_first_call() {
        let s = Settings {
            default_person_usd: 0.0,
            ..settings()
        };
        let a = resolve(&person(), &s, None, &Used::default(), "2026-12");
        assert_eq!((a.state, a.calls, a.percent), (State::Reached, 0, 100.0));
    }

    #[test]
    fn says_what_stopped_the_next_call() {
        let reason = |cost: f64, tokens: f64, r: Option<&Rule>| {
            stop_reason(&resolve(
                &person(),
                &settings(),
                r,
                &used(cost, tokens),
                "2026-12",
            ))
        };
        assert_eq!(reason(4.9, 0.0, None), None);
        assert_eq!(reason(5.0, 0.0, None), Some(Reason::Usd));
        let tokens = Rule {
            limit_tokens: Some(10.0),
            ..rule()
        };
        assert_eq!(reason(1.0, 10.0, Some(&tokens)), Some(Reason::Tokens));
        assert_eq!(
            reason(
                0.0,
                0.0,
                Some(&Rule {
                    blocked: true,
                    ..rule()
                })
            ),
            Some(Reason::Blocked)
        );
    }

    #[test]
    fn counts_a_call_against_its_person_channel_and_app() {
        let keys = |t: Vec<Target>| {
            t.into_iter()
                .map(|t| format!("{}:{}", t.scope.as_str(), t.key))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(targets_of("U1@acme.com", "web", "crm")),
            vec!["person:u1@acme.com", "channel:web", "app:crm"]
        );
        assert_eq!(
            keys(targets_of("", "system", "")),
            vec!["channel:system", "app:other"]
        );
        // A made-up channel is filed in one shared bucket, so a request cannot mint counters.
        assert_eq!(
            keys(targets_of("", "not-a-channel", "crm"))[0],
            "channel:other"
        );
    }

    #[test]
    fn prints_money_and_tokens_the_way_the_ceiling_is_set() {
        let a = resolve(
            &person(),
            &settings(),
            None,
            &used(5.0, 12_345.0),
            "2026-12",
        );
        assert_eq!(money(5.0), "$5.00");
        assert_eq!(used_text(&a), "$5.00");
        assert_eq!(
            used_text(&Allowance {
                limit_usd: None,
                limit_tokens: Some(1.0),
                ..a.clone()
            }),
            "12,345 tokens"
        );
        assert_eq!(limit_text(&a), "$5.00");
        assert_eq!(
            limit_text(&Allowance {
                limit_tokens: Some(2000.0),
                ..a.clone()
            }),
            "$5.00 / 2,000 tokens"
        );
        assert_eq!(
            limit_text(&Allowance {
                limit_usd: None,
                ..a
            }),
            "No limit"
        );
    }

    #[test]
    fn explains_the_refusal_for_a_person_a_channel_an_app_and_a_switched_off_account() {
        let a = resolve(
            &person(),
            &settings(),
            None,
            &used(5.0, 12_345.0),
            "2026-12",
        );
        let resets = instant_ms("2026-12-31T18:30:00Z").unwrap();
        let say = |a: &Allowance, r| refusal(a, r, Period::Month, resets).message;
        assert_eq!(
            say(&a, Reason::Usd),
            "Your AI usage limit of $5 is used up. It starts again on 2026-12-31. You can request more."
        );
        let tokens = Allowance {
            limit_tokens: Some(2000.0),
            ..a.clone()
        };
        assert!(
            say(&tokens, Reason::Tokens)
                .starts_with("Your AI usage limit of 2,000 token is used up")
        );
        let web = Allowance {
            scope: Scope::Channel,
            key: "web".into(),
            ..a.clone()
        };
        assert!(say(&web, Reason::Usd).starts_with("The Web AI usage limit"));
        let crm = Allowance {
            scope: Scope::App,
            key: "crm".into(),
            ..a.clone()
        };
        assert!(say(&crm, Reason::Usd).starts_with("The crm AI usage limit"));
        assert!(say(&a, Reason::Blocked).contains("switched off for your account"));
        let mobile = Allowance {
            scope: Scope::Channel,
            key: "mobile".into(),
            ..a.clone()
        };
        assert_eq!(
            say(&mobile, Reason::Blocked),
            "AI usage is switched off for Mobile app."
        );
        assert_eq!(
            say(&crm, Reason::Blocked),
            "AI usage is switched off for crm."
        );
        let full = refusal(&a, Reason::Usd, Period::Month, resets);
        assert_eq!(
            (full.limit_usd, full.used_usd, full.used_tokens, full.period),
            (Some(5.0), 5.0, 12_345.0, Period::Month)
        );
    }

    #[test]
    fn checks_the_forms_like_the_screens_do() {
        assert!(
            check_limit(&LimitInput {
                limit_usd: Some(5.0),
                ..LimitInput::default()
            })
            .is_empty()
        );
        assert_eq!(
            check_limit(&LimitInput {
                limit_usd: Some(-1.0),
                ..LimitInput::default()
            })["limitUsd"],
            "Enter 0 or more."
        );
        assert_eq!(
            check_limit(&LimitInput {
                limit_tokens: Some(1.5),
                ..LimitInput::default()
            })["limitTokens"],
            "Enter a whole number."
        );
        assert_eq!(check_extra(0.0, "")["amountUsd"], "Enter 0.01 or more.");
        assert_eq!(
            check_request(1.0, "short")["reason"],
            "Say what you need it for in at least 10 characters"
        );
        assert!(check_request(2.0, "A report for the board").is_empty());
        assert_eq!(
            check_decision(false, None, " ")["note"],
            "Say why you decline."
        );
        assert!(check_decision(true, Some(3.0), "").is_empty());
    }

    #[test]
    fn raises_from_the_base_and_adds_extra_on_top_of_this_period_only() {
        let extra = Rule {
            bonus_usd: 3.0,
            bonus_period: "2026-12".into(),
            ..rule()
        };
        let a = resolve(
            &person(),
            &settings(),
            Some(&extra),
            &Used::default(),
            "2026-12",
        );
        assert!((raised_limit(&a, 10.0) - 15.0).abs() < 1e-9);
        assert!((added_bonus(Some(&extra), "2026-12", 2.0) - 5.0).abs() < 1e-9);
        assert!((added_bonus(Some(&extra), "2027-01", 2.0) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn knows_which_targets_exist_and_whose_they_are() {
        assert!(check_target(Scope::Person, "a@b.co").is_ok());
        assert!(check_target(Scope::Channel, "fax").is_err());
        assert!(check_target(Scope::App, "crm").is_ok());
        assert!(is_own(
            &Target::new(Scope::Person, "Asha@acme.com"),
            "asha@acme.com"
        ));
        assert!(!is_own(
            &Target::new(Scope::App, "asha@acme.com"),
            "asha@acme.com"
        ));
    }
    #[test]
    fn alerts_the_person_and_the_alert_addresses_when_an_allowance_is_used_up() {
        let used_up = |scope, key: &str, reason| Refusal {
            scope,
            key: key.into(),
            reason,
            limit_usd: Some(5.0),
            limit_tokens: None,
            used_usd: 5.0,
            used_tokens: 0.0,
            period: Period::Month,
            resets_at: "2027-01-01T00:00:00Z".into(),
            message: "Your AI usage limit of $5 is used up.".into(),
        };
        let mut s = settings();
        s.alert_emails = vec!["Ops@Acme.com".into(), "u1@acme.com".into(), "nobody".into()];
        let to = |alerts: Vec<LimitAlert>| -> Vec<String> {
            alerts.into_iter().map(|a| a.recipient).collect()
        };
        let alerts = limit_alerts(&s, &used_up(Scope::Person, "u1@acme.com", Reason::Usd));
        assert_eq!(alerts[0].subject, "Your AI usage limit is used up");
        assert!(
            alerts[1]
                .body
                .contains("monthly AI usage limit of u1@acme.com")
        );
        assert!(alerts[1].body.contains("2027-01-01"));
        assert_eq!(to(alerts), ["u1@acme.com", "ops@acme.com"]);
        assert_eq!(
            to(limit_alerts(
                &s,
                &used_up(Scope::Channel, "web", Reason::Tokens)
            )),
            ["ops@acme.com", "u1@acme.com"]
        );
        assert!(
            limit_alerts(&s, &used_up(Scope::Person, "u1@acme.com", Reason::Blocked)).is_empty()
        );
        s.email_people = false;
        s.email_admins = false;
        assert!(limit_alerts(&s, &used_up(Scope::Person, "u1@acme.com", Reason::Usd)).is_empty());
    }
}
