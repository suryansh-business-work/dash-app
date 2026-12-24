//! What the Support portal works out and checks before it writes, with no database in it: reference numbers,
//! response times (SLA), the reopen window, ticket and chat status moves, call outcomes, transcripts, the mailbox
//! reply template, the Report a Problem form, learnings and their insights, and the settings. Messages are the ones
//! the pages show.

use crate::chat_clock::or_never;
use crate::hours::{self, Hours, HoursInput};
use crate::promises::{self, Promises, PromisesInput};
use mongodb::bson::DateTime;
use portal_engine::calendar::add_days;
use portal_engine::values::{FieldErrors, is_date, is_email};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const HOUR_MS: i64 = 3_600_000;
pub const DAY_MS: i64 = 86_400_000;
const MINUTE_MS: i64 = 60_000;

// ---------- values and time ----------

pub use portal_engine::values::{field_flag as flag, field_number as number, field_text as text};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

/// An instant as the engine stores datetime fields (RFC 3339, UTC).
pub fn iso(ms: i64) -> String {
    DateTime::from_millis(ms)
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

pub fn parse_ms(s: &str) -> Option<i64> {
    DateTime::parse_rfc3339_str(s)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// The calendar day of an instant in a zone `offset_minutes` from UTC.
pub fn day_at(ms: i64, offset_minutes: i64) -> String {
    add_days(
        "1970-01-01",
        (ms + offset_minutes * MINUTE_MS).div_euclid(DAY_MS),
    )
}

// ---------- reference numbers ----------

/// `ST-1A2B3C`: the prefix and the last six characters of the record id, upper-cased. Collision-free without a
/// shared counter, because record ids are unique.
pub fn ticket_no(prefix: &str, id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(6)..].iter().collect();
    format!("{prefix}-{}", tail.to_uppercase())
}

/// `RPT-000042`: reported problems are numbered in order and never reuse a number.
pub fn report_no(seq: u64) -> String {
    format!("RPT-{seq:06}")
}

/// The number after the highest `RPT-…` already given.
pub fn next_report_seq<'a>(existing: impl Iterator<Item = &'a str>) -> u64 {
    existing
        .filter_map(|s| s.strip_prefix("RPT-"))
        .filter_map(|n| n.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        + 1
}

// ---------- settings ----------

/// First-reply times by priority, in hours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sla {
    pub urgent: f64,
    pub high: f64,
    pub medium: f64,
    pub low: f64,
}

impl Default for Sla {
    fn default() -> Self {
        Self {
            urgent: 1.0,
            high: 4.0,
            medium: 24.0,
            low: 72.0,
        }
    }
}

impl Sla {
    pub fn hours(&self, priority: &str) -> f64 {
        match priority {
            "urgent" => self.urgent,
            "high" => self.high,
            "low" => self.low,
            _ => self.medium,
        }
    }
}

/// A category on the Report a Problem form. The key is stored on reports, so renaming a label never orphans them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub key: String,
    pub label: String,
    pub active: bool,
    pub sort_order: i64,
}

pub fn default_categories() -> Vec<Category> {
    ["Bug", "Idea", "Question", "Other"]
        .iter()
        .zip(0..)
        .map(|(label, i)| Category {
            key: category_key(label),
            label: (*label).to_owned(),
            active: true,
            sort_order: i,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProblemForm {
    pub categories: Vec<Category>,
    pub question: String,
    pub hint: String,
    pub min_length: usize,
    pub screenshots: bool,
    pub max_screenshots: usize,
}

/// The rules for learnings (Learnings › Settings).
#[derive(Debug, Clone, PartialEq)]
pub struct LearningRules {
    pub max_video_mb: i64,
    pub formats: Vec<String>,
    pub min_seconds: i64,
    pub max_seconds: i64,
    pub vertical: bool,
    pub thumbnail: bool,
    pub description: bool,
    pub comments: bool,
    pub share: bool,
    pub download: bool,
    pub save: bool,
    pub rating: bool,
    pub insights: bool,
}

pub const HELP_EXTRAS: [&str; 5] = ["chat", "tickets", "sos", "learnings", "sum"];
const WELCOME: &str = "Hi! How can we help?";
pub const VIDEO_FORMATS: [&str; 4] = ["mp4", "mov", "webm", "m4v"];
pub const MAX_VIDEO_MB: i64 = 300;
pub const MAX_LEARNING_SECONDS: i64 = 15 * 60;

/// Everything the Settings page keeps (the `settings` record), with defaults until someone saves it.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub sla: Sla,
    /// By when a ticket has to be resolved, and which priorities have no promise.
    pub promises: Promises,
    pub reopen_days: i64,
    pub utc_offset_minutes: i64,
    /// Ticket updates also go to the customer's phone on WhatsApp.
    pub customer_whatsapp: bool,
    /// A customer's callback reason is read by AI before the request is taken.
    pub callback_ai_check: bool,
    /// The help page at `/help/<org>` answers visitors who are not signed in.
    pub public_help: bool,
    /// What the help page offers besides its FAQs and forms: `chat`, `tickets`, `sos`, `learnings`; `sum` makes
    /// its forms ask a small sum, against robots (`sums.rs`).
    pub help_extras: Vec<String>,
    /// AI answers a visitor's chat until a person is needed.
    pub chat_ai: bool,
    /// The first line a visitor reads in the chat.
    pub chat_welcome: String,
    /// When people answer the chat.
    pub chat_hours: Hours,
    /// Emails of the colleagues new chats go to (`chat_desk.rs`); with none, a chat waits for anyone.
    pub chat_agents: Vec<String>,
    /// Seconds a visitor waits for a person before AI answers, minutes without a message before a chat closes; 0 is never.
    pub chat_ai_after: i64,
    pub chat_idle: i64,
    /// A closed chat is emailed to its visitor.
    pub chat_transcript: bool,
    pub problem: ProblemForm,
    pub learning: LearningRules,
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(n: f64) -> i64 {
    n.floor() as i64
}

/// The words of a multiselect field.
fn words(v: &Map<String, Value>, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

impl Settings {
    /// Whether the open help page offers `extra` (one of [`HELP_EXTRAS`]).
    pub fn offers(&self, extra: &str) -> bool {
        self.public_help && self.help_extras.iter().any(|e| e == extra)
    }

    pub fn from_values(values: Option<&Map<String, Value>>) -> Self {
        let empty = Map::new();
        let v = values.unwrap_or(&empty);
        let hours = |k: &str, d: f64| number(v, k).filter(|n| *n > 0.0).unwrap_or(d);
        let int = |k: &str, d: i64| number(v, k).map_or(d, whole);
        let yes = |k: &str, d: bool| flag(v, k).unwrap_or(d);
        let categories = text(v, "problemCategories")
            .and_then(|s| serde_json::from_str::<Vec<Category>>(&s).ok())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(default_categories);
        let mut formats = words(v, "learningFormats");
        if formats.is_empty() {
            formats = VIDEO_FORMATS.iter().map(|s| (*s).to_owned()).collect();
        }
        let defaults = Sla::default();
        Self {
            sla: Sla {
                urgent: hours("slaUrgentHours", defaults.urgent),
                high: hours("slaHighHours", defaults.high),
                medium: hours("slaMediumHours", defaults.medium),
                low: hours("slaLowHours", defaults.low),
            },
            promises: Promises::read(text(v, "promises").as_deref()),
            reopen_days: int("reopenDays", 3).max(0),
            utc_offset_minutes: int("utcOffsetMinutes", 330),
            customer_whatsapp: yes("customerWhatsapp", false),
            callback_ai_check: yes("callbackAiCheck", false),
            public_help: yes("publicHelp", false),
            help_extras: words(v, "helpExtras"),
            chat_ai: yes("chatAi", false),
            chat_welcome: text(v, "chatWelcome").unwrap_or_else(|| WELCOME.into()),
            chat_hours: Hours::read(text(v, "chatHours").as_deref()),
            chat_agents: words(v, "chatAgents"),
            chat_ai_after: int("chatAiAfter", 0),
            chat_idle: int("chatIdleMinutes", 0),
            chat_transcript: yes("chatTranscript", false),
            problem: ProblemForm {
                categories,
                question: text(v, "problemQuestion").unwrap_or_else(|| "What's going on?".into()),
                hint: text(v, "problemHint").unwrap_or_else(|| "At least 10 characters.".into()),
                min_length: usize::try_from(int("problemMinLength", 10).max(1)).unwrap_or(1),
                screenshots: yes("problemScreenshots", true),
                max_screenshots: usize::try_from(int("problemMaxScreenshots", 5).clamp(1, 10))
                    .unwrap_or(5),
            },
            learning: LearningRules {
                max_video_mb: int("learningMaxVideoMb", 100),
                formats,
                min_seconds: int("learningMinSeconds", 0),
                max_seconds: int("learningMaxSeconds", MAX_LEARNING_SECONDS),
                vertical: yes("learningVertical", false),
                thumbnail: yes("learningThumbnail", false),
                description: yes("learningDescription", false),
                comments: yes("learningComments", true),
                share: yes("learningShare", true),
                download: yes("learningDownload", false),
                save: yes("learningSave", true),
                rating: yes("learningRating", true),
                insights: yes("learningInsights", true),
            },
        }
    }

    /// The settings as the page reads them.
    pub fn json(&self) -> Value {
        let p = &self.problem;
        let l = &self.learning;
        json!({
            "sla": { "urgent": self.sla.urgent, "high": self.sla.high, "medium": self.sla.medium, "low": self.sla.low },
            "promises": self.promises,
            "reopenDays": self.reopen_days,
            "utcOffsetMinutes": self.utc_offset_minutes,
            "customerWhatsapp": self.customer_whatsapp,
            "callbackAiCheck": self.callback_ai_check,
            "publicHelp": self.public_help,
            "helpExtras": self.help_extras,
            "chatAi": self.chat_ai,
            "chatWelcome": self.chat_welcome,
            "chatHours": self.chat_hours,
            "chatAgents": self.chat_agents,
            "chatAiAfter": self.chat_ai_after, "chatIdleMinutes": self.chat_idle, "chatTranscript": self.chat_transcript,
            "problem": {
                "categories": p.categories, "question": p.question, "hint": p.hint, "minLength": p.min_length,
                "screenshots": p.screenshots, "maxScreenshots": p.max_screenshots,
            },
            "learning": {
                "maxVideoMb": l.max_video_mb, "formats": l.formats, "minSeconds": l.min_seconds, "maxSeconds": l.max_seconds,
                "vertical": l.vertical, "thumbnail": l.thumbnail, "description": l.description, "comments": l.comments,
                "share": l.share, "download": l.download, "save": l.save, "rating": l.rating, "insights": l.insights,
            },
        })
    }

    /// The `settings` record's values.
    pub fn values(&self) -> Map<String, Value> {
        let p = &self.problem;
        let l = &self.learning;
        let v = json!({
            "name": "Support settings",
            "slaUrgentHours": self.sla.urgent, "slaHighHours": self.sla.high,
            "slaMediumHours": self.sla.medium, "slaLowHours": self.sla.low,
            "promises": serde_json::to_string(&self.promises).unwrap_or_default(),
            "reopenDays": self.reopen_days, "utcOffsetMinutes": self.utc_offset_minutes,
            "customerWhatsapp": self.customer_whatsapp, "callbackAiCheck": self.callback_ai_check,
            "publicHelp": self.public_help, "helpExtras": self.help_extras,
            "chatAi": self.chat_ai, "chatWelcome": self.chat_welcome,
            "chatAgents": self.chat_agents,
            "chatAiAfter": self.chat_ai_after, "chatIdleMinutes": self.chat_idle, "chatTranscript": self.chat_transcript,
            "chatHours": serde_json::to_string(&self.chat_hours).unwrap_or_default(),
            "problemCategories": serde_json::to_string(&p.categories).unwrap_or_default(),
            "problemQuestion": p.question, "problemHint": p.hint, "problemMinLength": p.min_length,
            "problemScreenshots": p.screenshots, "problemMaxScreenshots": p.max_screenshots,
            "learningMaxVideoMb": l.max_video_mb, "learningFormats": l.formats,
            "learningMinSeconds": l.min_seconds, "learningMaxSeconds": l.max_seconds,
            "learningVertical": l.vertical, "learningThumbnail": l.thumbnail, "learningDescription": l.description,
            "learningComments": l.comments, "learningShare": l.share, "learningDownload": l.download,
            "learningSave": l.save, "learningRating": l.rating, "learningInsights": l.insights,
        });
        v.as_object().cloned().unwrap_or_default()
    }
}

/// A category as the Settings page sends it: a new one has no key yet.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryInput {
    pub key: Option<String>,
    pub label: Option<String>,
    pub active: Option<bool>,
    pub sort_order: Option<f64>,
}

/// `Lost booking!` → `LOST_BOOKING_`: the label upper-cased, every run of other characters one underscore.
pub fn category_key(label: &str) -> String {
    static RUNS: LazyLock<Regex> = LazyLock::new(|| Regex::new("[^A-Z0-9]+").expect("regex"));
    RUNS.replace_all(&label.trim().to_uppercase(), "_")
        .into_owned()
}

/// The categories as saved: trimmed, keyed (a new one from its label), without blanks or repeated keys. At least
/// one must remain.
pub fn normalize_categories(rows: &[CategoryInput]) -> Result<Vec<Category>, String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let label = row.label.as_deref().unwrap_or("").trim().to_owned();
        let key = row
            .key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map_or_else(|| category_key(&label), str::to_owned);
        if key.is_empty() || label.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        out.push(Category {
            key,
            label,
            active: row.active != Some(false),
            sort_order: row
                .sort_order
                .filter(|n| n.is_finite())
                .map_or_else(|| i64::try_from(i).unwrap_or(0), whole),
        });
    }
    if out.is_empty() {
        return Err("Keep at least one category".into());
    }
    Ok(out)
}

/// What the Settings page saves.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsInput {
    pub sla_urgent_hours: Option<f64>,
    pub sla_high_hours: Option<f64>,
    pub sla_medium_hours: Option<f64>,
    pub sla_low_hours: Option<f64>,
    #[serde(flatten)]
    pub promises: PromisesInput,
    pub reopen_days: Option<f64>,
    pub utc_offset_minutes: Option<f64>,
    pub customer_whatsapp: Option<bool>,
    pub callback_ai_check: Option<bool>,
    pub public_help: Option<bool>,
    pub help_extras: Option<Vec<String>>,
    pub chat_ai: Option<bool>,
    pub chat_welcome: Option<String>,
    #[serde(flatten)]
    pub chat_hours: HoursInput,
    pub chat_agents: Option<Vec<String>>,
    pub chat_ai_after: Option<f64>,
    pub chat_idle_minutes: Option<f64>,
    pub chat_transcript: Option<bool>,
    pub problem_categories: Option<Vec<CategoryInput>>,
    pub problem_question: Option<String>,
    pub problem_hint: Option<String>,
    pub problem_min_length: Option<f64>,
    pub problem_screenshots: Option<bool>,
    pub problem_max_screenshots: Option<f64>,
    pub learning_max_video_mb: Option<f64>,
    pub learning_formats: Option<Vec<String>>,
    pub learning_min_seconds: Option<f64>,
    pub learning_max_seconds: Option<f64>,
    pub learning_vertical: Option<bool>,
    pub learning_thumbnail: Option<bool>,
    pub learning_description: Option<bool>,
    pub learning_comments: Option<bool>,
    pub learning_share: Option<bool>,
    pub learning_download: Option<bool>,
    pub learning_save: Option<bool>,
    pub learning_rating: Option<bool>,
    pub learning_insights: Option<bool>,
}

fn int_in(
    errors: &mut FieldErrors,
    key: &str,
    raw: Option<f64>,
    (lo, hi): (i64, i64),
    current: i64,
) -> i64 {
    match raw {
        None => current,
        #[allow(clippy::cast_precision_loss)]
        Some(n) if n.fract() == 0.0 && n >= lo as f64 && n <= hi as f64 => whole(n),
        Some(_) => {
            errors.insert(key.into(), format!("Use a whole number from {lo} to {hi}"));
            current
        }
    }
}

/// `current` with what the page changed; every number is checked, the problem form's numbers are clamped the way
/// they always were (fewest characters at least 1, screenshots 1 to 10).
pub fn apply_settings(current: &Settings, input: &SettingsInput) -> Result<Settings, FieldErrors> {
    let mut e = FieldErrors::new();
    let mut s = current.clone();
    for (key, raw, slot) in [
        ("slaUrgentHours", input.sla_urgent_hours, &mut s.sla.urgent),
        ("slaHighHours", input.sla_high_hours, &mut s.sla.high),
        ("slaMediumHours", input.sla_medium_hours, &mut s.sla.medium),
        ("slaLowHours", input.sla_low_hours, &mut s.sla.low),
    ] {
        match raw {
            None => {}
            Some(h) if h.is_finite() && h > 0.0 && h <= 720.0 => *slot = h,
            Some(_) => {
                e.insert(key.into(), "Use more than 0 and at most 720 hours".into());
            }
        }
    }
    promises::apply(&mut s.promises, &input.promises, &mut e);
    s.reopen_days = int_in(
        &mut e,
        "reopenDays",
        input.reopen_days,
        (0, 30),
        s.reopen_days,
    );
    s.utc_offset_minutes = int_in(
        &mut e,
        "utcOffsetMinutes",
        input.utc_offset_minutes,
        (-720, 840),
        s.utc_offset_minutes,
    );
    for (raw, slot) in [
        (input.customer_whatsapp, &mut s.customer_whatsapp),
        (input.callback_ai_check, &mut s.callback_ai_check),
        (input.public_help, &mut s.public_help),
        (input.chat_ai, &mut s.chat_ai),
        (input.chat_transcript, &mut s.chat_transcript),
    ] {
        if let Some(b) = raw {
            *slot = b;
        }
    }
    if let Some(picked) = &input.help_extras {
        s.help_extras = HELP_EXTRAS
            .iter()
            .filter(|x| picked.iter().any(|p| p == *x))
            .map(|x| (*x).to_owned())
            .collect();
    }
    if let Some(w) = input.chat_welcome.as_deref().map(str::trim) {
        if w.chars().count() > 300 {
            e.insert("chatWelcome".into(), "Use at most 300 characters".into());
        } else {
            s.chat_welcome = if w.is_empty() { WELCOME } else { w }.to_owned();
        }
    }
    s.chat_ai_after = or_never(
        &mut e,
        "chatAiAfter",
        input.chat_ai_after,
        (30, 3600),
        s.chat_ai_after,
    );
    s.chat_idle = or_never(
        &mut e,
        "chatIdleMinutes",
        input.chat_idle_minutes,
        (5, 1440),
        s.chat_idle,
    );
    if let Some(emails) = &input.chat_agents {
        let mut seen = BTreeSet::new();
        s.chat_agents = emails
            .iter()
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty() && seen.insert(e.clone()))
            .collect();
    }
    hours::apply(&mut s.chat_hours, &input.chat_hours, &mut e);
    if let Some(rows) = &input.problem_categories {
        match normalize_categories(rows) {
            Ok(c) => s.problem.categories = c,
            Err(m) => {
                e.insert("problemCategories".into(), m);
            }
        }
    }
    for (key, raw, slot) in [
        (
            "problemQuestion",
            &input.problem_question,
            &mut s.problem.question,
        ),
        ("problemHint", &input.problem_hint, &mut s.problem.hint),
    ] {
        if let Some(t) = raw {
            let t = t.trim();
            if t.chars().count() > 500 {
                e.insert(key.into(), "Use at most 500 characters".into());
            } else {
                t.clone_into(slot);
            }
        }
    }
    if let Some(n) = input.problem_min_length.filter(|n| n.is_finite()) {
        s.problem.min_length = usize::try_from(whole(n).max(1)).unwrap_or(1);
    }
    if let Some(b) = input.problem_screenshots {
        s.problem.screenshots = b;
    }
    if let Some(n) = input.problem_max_screenshots.filter(|n| n.is_finite()) {
        s.problem.max_screenshots = usize::try_from(whole(n).clamp(1, 10)).unwrap_or(1);
    }
    let l = &mut s.learning;
    l.max_video_mb = int_in(
        &mut e,
        "learningMaxVideoMb",
        input.learning_max_video_mb,
        (1, MAX_VIDEO_MB),
        l.max_video_mb,
    );
    if let Some(f) = &input.learning_formats {
        let picked: Vec<String> = VIDEO_FORMATS
            .iter()
            .filter(|v| f.iter().any(|x| x == *v))
            .map(|v| (*v).to_owned())
            .collect();
        if picked.is_empty() {
            e.insert(
                "learningFormats".into(),
                "Allow at least one video format".into(),
            );
        } else {
            l.formats = picked;
        }
    }
    l.min_seconds = int_in(
        &mut e,
        "learningMinSeconds",
        input.learning_min_seconds,
        (0, MAX_LEARNING_SECONDS),
        l.min_seconds,
    );
    l.max_seconds = int_in(
        &mut e,
        "learningMaxSeconds",
        input.learning_max_seconds,
        (1, MAX_LEARNING_SECONDS),
        l.max_seconds,
    );
    if l.min_seconds > l.max_seconds && !e.contains_key("learningMinSeconds") {
        e.insert(
            "learningMinSeconds".into(),
            "The shortest length cannot be more than the longest".into(),
        );
    }
    for (raw, slot) in [
        (input.learning_vertical, &mut l.vertical),
        (input.learning_thumbnail, &mut l.thumbnail),
        (input.learning_description, &mut l.description),
        (input.learning_comments, &mut l.comments),
        (input.learning_share, &mut l.share),
        (input.learning_download, &mut l.download),
        (input.learning_save, &mut l.save),
        (input.learning_rating, &mut l.rating),
        (input.learning_insights, &mut l.insights),
    ] {
        if let Some(b) = raw {
            *slot = b;
        }
    }
    if e.is_empty() { Ok(s) } else { Err(e) }
}

// ---------- response times and the reopen window ----------

/// When the first reply is due: `hours` after the ticket was opened.
#[allow(clippy::cast_possible_truncation)]
pub fn first_reply_due(opened_ms: i64, hours: f64) -> i64 {
    opened_ms + (hours * HOUR_MS as f64).round() as i64
}

/// Where a ticket stands against its first-reply time: `met` or `late` once answered; `overdue`, `due-soon` (the
/// last quarter of the window) or `on-track` while waiting; `none` without a due time.
pub fn sla_state(
    opened_ms: Option<i64>,
    due_ms: Option<i64>,
    first_reply_ms: Option<i64>,
    now: i64,
) -> &'static str {
    let Some(due) = due_ms else { return "none" };
    if let Some(first) = first_reply_ms {
        return if first <= due { "met" } else { "late" };
    }
    if now >= due {
        return "overdue";
    }
    let window = opened_ms.map_or(0, |o| due - o);
    if window > 0 && due - now <= window / 4 {
        "due-soon"
    } else {
        "on-track"
    }
}

/// The instant the reopen window closes: `days` whole calendar days after the day it was resolved, counted in the
/// zone `offset_minutes` from UTC, so the time of day of the resolution does not matter.
pub fn reopen_deadline(resolved_ms: i64, days: i64, offset_minutes: i64) -> i64 {
    let offset = offset_minutes * MINUTE_MS;
    (resolved_ms + offset).div_euclid(DAY_MS) * DAY_MS - offset + days * DAY_MS
}

pub fn reopen_expired(resolved_ms: Option<i64>, now: i64, days: i64, offset_minutes: i64) -> bool {
    resolved_ms.is_some_and(|r| now >= reopen_deadline(r, days, offset_minutes))
}

pub fn reopen_expired_message(days: i64) -> String {
    format!(
        "This ticket can no longer be reopened — the {days}-day window has passed. Please raise a new ticket."
    )
}

// ---------- tickets ----------

pub const TICKET_STATUSES: [&str; 4] = ["open", "waiting-on-customer", "resolved", "closed"];
pub const PRIORITIES: [&str; 4] = ["low", "medium", "high", "urgent"];

pub fn is_done(status: &str) -> bool {
    matches!(status, "resolved" | "closed")
}

/// An agent's reply to an open ticket leaves it waiting on the customer.
pub fn after_agent_reply(status: &str) -> &str {
    if status == "open" {
        "waiting-on-customer"
    } else {
        status
    }
}

/// A customer's reply opens a waiting, resolved or closed ticket again: they still have a question.
pub fn after_customer_reply(status: &str) -> &str {
    match status {
        "waiting-on-customer" | "resolved" | "closed" => "open",
        other => other,
    }
}

/// A rating is given once, from 1 to 5, after the ticket is resolved or closed.
pub fn check_feedback(status: &str, existing: Option<f64>, rating: f64) -> Result<i64, String> {
    if rating.fract() != 0.0 || !(1.0..=5.0).contains(&rating) {
        return Err("Rating must be 1-5".into());
    }
    if !is_done(status) {
        return Err("Ticket must be resolved before feedback".into());
    }
    if existing.is_some() {
        return Err("Feedback already submitted".into());
    }
    Ok(whole(rating))
}

/// A new ticket as the page sends it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TicketInput {
    pub subject: String,
    pub customer: String,
    pub email: String,
    pub phone: String,
    pub channel: Option<String>,
    pub category: Option<String>,
    pub priority: Option<String>,
    pub description: String,
    /// The message with its formatting; the description is then its plain text.
    pub description_html: Option<String>,
    pub assignee: String,
    pub attachments: Vec<Value>,
}

pub fn check_ticket(t: &TicketInput) -> FieldErrors {
    let mut e = FieldErrors::new();
    let subject = t.subject.trim();
    if subject.is_empty() {
        e.insert("subject".into(), "Subject is required".into());
    } else if subject.chars().count() > 200 {
        e.insert("subject".into(), "Use at most 200 characters".into());
    }
    if t.description.trim().is_empty() {
        e.insert("description".into(), "Message is required".into());
    } else if t.description.trim().chars().count() > 10_000 {
        e.insert("description".into(), "Use at most 10000 characters".into());
    }
    if t.customer.trim().chars().count() > 120 {
        e.insert("customer".into(), "Use at most 120 characters".into());
    }
    for (key, value) in [("email", &t.email), ("assignee", &t.assignee)] {
        if !value.trim().is_empty() && !is_email(value.trim()) {
            e.insert(key.into(), "Enter a valid email".into());
        }
    }
    if let Some(p) = &t.priority
        && !PRIORITIES.contains(&p.as_str())
    {
        e.insert("priority".into(), "Choose one of the options.".into());
    }
    e
}

/// A reply's text: required unless there are attachments, at most 10 000 characters.
pub fn check_body(body: &str, attachments: usize) -> Result<String, String> {
    let body = body.trim();
    if body.is_empty() && attachments == 0 {
        return Err("Reply text is required".into());
    }
    if body.chars().count() > 10_000 {
        return Err("Use at most 10000 characters".into());
    }
    Ok(body.to_owned())
}

// ---------- callbacks ----------

/// Minutes typed on the call outcome, as whole seconds; nothing for a blank, zero or negative entry.
#[allow(clippy::cast_possible_truncation)]
pub fn duration_seconds(minutes: Option<f64>) -> Option<i64> {
    minutes
        .filter(|m| m.is_finite() && *m > 0.0)
        .map(|m| (m * 60.0).round() as i64)
}

/// `contacted` moves a pending request on; `close` ends any request that is not closed yet.
pub fn callback_after(status: &str, action: &str) -> Result<&'static str, String> {
    match (action, status) {
        (_, "closed") => Err("This request is already closed".into()),
        ("contacted", "pending") => Ok("contacted"),
        ("contacted", _) => Err("Only a pending request can be marked contacted".into()),
        ("close", _) => Ok("closed"),
        _ => Err("Unknown action".into()),
    }
}

// ---------- chats ----------

pub fn claim_notice(name: &str) -> String {
    format!(
        "Support executive {} will be assisting you now.",
        if name.is_empty() {
            "a support executive"
        } else {
            name
        }
    )
}

/// The line shown in the inbox for a message.
pub fn preview_of(body: &str) -> String {
    let body = body.trim();
    if body.is_empty() {
        return "Attachment".into();
    }
    let line: String = body.chars().take(120).collect();
    line.replace(['\n', '\r'], " ")
}

// ---------- personal links ----------

/// What a record keeps in place of a personal link.
pub const LINK_LEFT_OUT: &str = "(personal link, not kept here)";

/// `body` without the personal links in it (`https://…/s/<token>`): who has such a link is let in without signing
/// in, so records, which the whole team reads, never hold one.
pub fn without_links(body: &str) -> String {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"https?://[^\s/]+/s/[A-Za-z0-9_-]{20,}").expect("regex"));
    LINK.replace_all(body, LINK_LEFT_OUT).into_owned()
}

// ---------- transcripts ----------

/// "1 file is attached to your ticket.": what an email says in place of the files it cannot carry.
pub fn files_line(n: usize) -> String {
    if n == 1 {
        "1 file was added to your ticket.".into()
    } else {
        format!("{n} files were added to your ticket.")
    }
}

/// How many files a message carries.
pub fn files_of(values: &Map<String, Value>) -> usize {
    values
        .get("attachments")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

/// What a message reads as in a transcript: its text, its files, or both.
pub fn said(body: &str, files: usize) -> String {
    let body = body.trim();
    let body = if body == "(attachment)" { "" } else { body };
    match (body.is_empty(), files) {
        (_, 0) => body.to_owned(),
        (true, n) => format!("[{n} attachment{}]", if n == 1 { "" } else { "s" }),
        (false, n) => format!("{body} [{n} attachment{}]", if n == 1 { "" } else { "s" }),
    }
}

pub struct TranscriptLine {
    pub who: String,
    pub when: String,
    pub body: String,
}

const SEPARATOR: &str = "------------------------------------------------";

/// A conversation as plain text: the title, `Label: value` rows, a separator, then `[when] who: body` lines.
pub fn transcript_text(
    title: &str,
    header: &[(String, String)],
    lines: &[TranscriptLine],
) -> String {
    let mut out: Vec<String> = vec![title.to_owned()];
    out.extend(header.iter().map(|(l, v)| format!("{l}: {v}")));
    out.push(SEPARATOR.into());
    out.push(String::new());
    out.extend(
        lines
            .iter()
            .map(|l| format!("[{}] {}: {}", l.when, l.who, l.body)),
    );
    out.join("\n")
}

// ---------- mail automation ----------

pub const TICKET_TOKEN: &str = "{{ticket_no}}";
pub const SLA_HOURS: (i64, i64) = (1, 720);

/// "24-48 hours", or "24 hours" when the two ends are the same.
pub fn sla_label(min_hours: i64, max_hours: i64) -> String {
    let low = min_hours.min(max_hours);
    let high = min_hours.max(max_hours);
    let unit = if high == 1 { "hour" } else { "hours" };
    if low == high {
        format!("{high} {unit}")
    } else {
        format!("{low}-{high} {unit}")
    }
}

pub struct ReplyContext {
    pub ticket_no: String,
    pub sender_name: String,
    pub sender_email: String,
    pub subject: String,
}

/// The sample a preview is rendered with.
pub fn preview_context() -> ReplyContext {
    ReplyContext {
        ticket_no: "ST-PREVIEW".into(),
        sender_name: "Asha".into(),
        sender_email: "asha@example.com".into(),
        subject: "Refund for an order that never arrived".into(),
    }
}

/// The placeholders a reply may use, resolved. A sender without a name is greeted by address.
pub fn template_variables(
    mailbox: &str,
    min_hours: i64,
    max_hours: i64,
    ctx: &ReplyContext,
) -> BTreeMap<String, String> {
    let name = if ctx.sender_name.trim().is_empty() {
        ctx.sender_email.clone()
    } else {
        ctx.sender_name.clone()
    };
    [
        ("ticket_no", ctx.ticket_no.clone()),
        ("sla", sla_label(min_hours, max_hours)),
        ("sla_min_hours", min_hours.to_string()),
        ("sla_max_hours", max_hours.to_string()),
        ("sender_name", name),
        ("sender_email", ctx.sender_email.clone()),
        ("subject", ctx.subject.clone()),
        ("mailbox", mailbox.to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

/// `{{name}}` → value. An unknown placeholder is left standing, so a typo shows in the preview instead of quietly
/// deleting a sentence.
pub fn render_template(template: &str, variables: &BTreeMap<String, String>) -> String {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{\{\s*(\w+)\s*\}\}").expect("regex"));
    TOKEN
        .replace_all(template, |c: &regex::Captures| {
            variables
                .get(&c[1])
                .cloned()
                .unwrap_or_else(|| c[0].to_owned())
        })
        .into_owned()
}

/// A mailbox's rule: the reply must carry the reference, and the response window is 1 to 720 hours, low end first.
pub fn check_mail_rule(template: &str, min_hours: f64, max_hours: f64) -> FieldErrors {
    let mut e = FieldErrors::new();
    let t = template.trim();
    if t.is_empty() {
        e.insert("replyTemplate".into(), "Write the reply".into());
    } else if !t.contains(TICKET_TOKEN) {
        e.insert(
            "replyTemplate".into(),
            "The reply message must include {{ticket_no}} — it is the reference the sender quotes back."
                .into(),
        );
    }
    let range = "Use a whole number of hours from 1 to 720";
    #[allow(clippy::cast_precision_loss)]
    let ok = |n: f64| n.fract() == 0.0 && n >= SLA_HOURS.0 as f64 && n <= SLA_HOURS.1 as f64;
    if !ok(min_hours) {
        e.insert("slaMinHours".into(), range.into());
    }
    if !ok(max_hours) {
        e.insert("slaMaxHours".into(), range.into());
    }
    if ok(min_hours) && ok(max_hours) && min_hours > max_hours {
        e.insert(
            "slaMaxHours".into(),
            "The longest time cannot be shorter than the shortest".into(),
        );
    }
    e
}

// ---------- reported problems ----------

/// The category a report was filed under (its label), the screenshots it keeps, or what is wrong with it.
pub fn check_report(
    form: &ProblemForm,
    category: &str,
    message: &str,
    screenshots: usize,
) -> Result<(String, usize), FieldErrors> {
    let mut e = FieldErrors::new();
    let category = category.trim();
    let picked = form.categories.iter().find(|c| {
        c.active && (c.key.eq_ignore_ascii_case(category) || c.label.eq_ignore_ascii_case(category))
    });
    if category.is_empty() {
        e.insert("category".into(), "Pick a category".into());
    } else if picked.is_none() {
        e.insert("category".into(), "Pick one of the categories".into());
    }
    if message.trim().chars().count() < form.min_length {
        e.insert(
            "message".into(),
            format!("Please write at least {} characters", form.min_length),
        );
    }
    if !e.is_empty() {
        return Err(e);
    }
    let keep = if form.screenshots {
        screenshots.min(form.max_screenshots)
    } else {
        0
    };
    Ok((picked.map(|c| c.label.clone()).unwrap_or_default(), keep))
}

// ---------- FAQ submissions ----------

pub fn check_question(question: &str, email: &str) -> FieldErrors {
    let mut e = FieldErrors::new();
    let q = question.trim();
    let n = q.chars().count();
    if q.is_empty() {
        e.insert("question".into(), "Question is required".into());
    } else if n < 5 {
        e.insert("question".into(), "Use at least 5 characters".into());
    } else if n > 500 {
        e.insert("question".into(), "Use at most 500 characters".into());
    }
    let email = email.trim();
    if !email.is_empty() && (!is_email(email) || email.chars().count() > 160) {
        e.insert("email".into(), "Invalid email".into());
    }
    e
}

pub fn check_faq(question: &str, answer: &str) -> FieldErrors {
    let mut e = FieldErrors::new();
    if question.trim().is_empty() {
        e.insert("question".into(), "Question and answer are required".into());
    } else if question.trim().chars().count() > 500 {
        e.insert("question".into(), "Use at most 500 characters".into());
    }
    if answer.trim().is_empty() {
        e.insert("answer".into(), "Question and answer are required".into());
    } else if answer.trim().chars().count() > 5000 {
        e.insert("answer".into(), "Use at most 5000 characters".into());
    }
    e
}

// ---------- learnings ----------

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LearningInput {
    pub title: String,
    pub description: String,
    pub topic: String,
    pub language: Option<String>,
    pub video_url: String,
    /// A video sent from a device (`video.rs`): it takes the place of the link.
    pub video_file: Option<String>,
    pub thumbnail: Option<Value>,
    pub duration_sec: Option<f64>,
    pub status: Option<String>,
    pub sort_order: Option<f64>,
    /// The same recording in other languages (`versions.rs`).
    pub audio_versions: Vec<crate::versions::AudioVersion>,
    /// Who may watch it, and where it belongs (`audience.rs`); what is left out stays as it is.
    #[serde(flatten)]
    pub placement: crate::audience::Placement,
    /// Jump points of the video; left out, they stay as they are.
    pub chapters: Option<Vec<crate::audience::Chapter>>,
}

/// The file extension of a link's path, lower-cased; empty when it has none.
pub fn extension_of(link: &str) -> String {
    let path = url::Url::parse(link)
        .map(|u| u.path().to_owned())
        .unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or("");
    name.rfind('.')
        .map(|i| name[i + 1..].to_lowercase())
        .unwrap_or_default()
}

fn is_https(link: &str) -> bool {
    url::Url::parse(link).is_ok_and(|u| u.scheme() == "https")
}

/// The fixed checks and the Settings rules. `previous_video` is the link already saved on an edit: an untouched
/// video is never judged again, so tightening a limit cannot lock an older learning.
pub fn check_learning(
    input: &LearningInput,
    rules: &LearningRules,
    previous_video: Option<&str>,
) -> FieldErrors {
    let mut e = FieldErrors::new();
    let title = input.title.trim();
    if title.is_empty() {
        e.insert("title".into(), "Give the learning a title".into());
    } else if title.chars().count() > 120 {
        e.insert("title".into(), "Use at most 120 characters".into());
    }
    let description = input.description.trim();
    if description.chars().count() > 1000 {
        e.insert("description".into(), "Use at most 1000 characters".into());
    }
    if input.topic.trim().is_empty() {
        e.insert("topic".into(), "Pick a topic".into());
    }
    let video = input.video_url.trim();
    let uploaded = input
        .video_file
        .as_deref()
        .is_some_and(|f| !f.trim().is_empty());
    if uploaded {
        // The file was judged when it arrived.
    } else if video.is_empty() {
        e.insert(
            "videoUrl".into(),
            "Add the video link or send a video".into(),
        );
    } else if !is_https(video) {
        e.insert("videoUrl".into(), "The video must be an https link".into());
    }
    let seconds = input.duration_sec.unwrap_or(0.0);
    #[allow(clippy::cast_precision_loss)]
    let longest = MAX_LEARNING_SECONDS as f64;
    if seconds.fract() != 0.0 || !(0.0..=longest).contains(&seconds) {
        e.insert(
            "durationSec".into(),
            format!("Use a whole number of seconds from 0 to {MAX_LEARNING_SECONDS}"),
        );
    }
    if let Some(o) = input.sort_order
        && (o.fract() != 0.0 || !(0.0..=9999.0).contains(&o))
    {
        e.insert(
            "sortOrder".into(),
            "Use a whole number from 0 to 9999".into(),
        );
    }
    let has_thumbnail = input.thumbnail.as_ref().is_some_and(|t| !t.is_null());
    if rules.thumbnail && !has_thumbnail {
        e.insert("thumbnail".into(), "Add a thumbnail".into());
    }
    if rules.description && description.is_empty() {
        e.insert("description".into(), "Add a description".into());
    }
    if uploaded || Some(video) == previous_video.map(str::trim) || e.contains_key("videoUrl") {
        return e;
    }
    // Zero is "not read": nothing to check.
    let secs = whole(seconds);
    if secs > 0 && secs < rules.min_seconds {
        e.entry("durationSec".into()).or_insert(format!(
            "The video is too short (at least {} seconds)",
            rules.min_seconds
        ));
    }
    if secs > rules.max_seconds {
        e.entry("durationSec".into()).or_insert(format!(
            "The video is too long (at most {} seconds)",
            rules.max_seconds
        ));
    }
    let ext = extension_of(video);
    if !ext.is_empty() && !rules.formats.contains(&ext) {
        e.insert(
            "videoUrl".into(),
            format!(
                "Video format not allowed (allowed: {})",
                rules.formats.join(", ")
            ),
        );
    }
    e
}

/// Learning activity kinds and the counter each one adds to.
pub const METRICS: [&str; 10] = [
    "plays",
    "views",
    "likes",
    "comments",
    "saves",
    "shares",
    "downloads",
    "helpful",
    "notHelpful",
    "linkClicks",
];

pub fn metric_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "view" => "views",
        "play" => "plays",
        "like" => "likes",
        "comment" => "comments",
        "save" => "saves",
        "share" => "shares",
        "download" => "downloads",
        "helpful" => "helpful",
        "not-helpful" => "notHelpful",
        "link" => "linkClicks",
        _ => return None,
    })
}

/// Whether the Settings allow this kind of activity.
pub fn check_activity(kind: &str, comment: &str, rules: &LearningRules) -> Result<(), String> {
    let off = |what: &str| Err(format!("{what} are switched off for learnings"));
    match kind {
        "comment" if !rules.comments => off("Comments"),
        "comment" if comment.trim().is_empty() => Err("Write the comment".into()),
        "comment" if comment.trim().chars().count() > 500 => {
            Err("Use at most 500 characters".into())
        }
        "share" if !rules.share => off("Shares"),
        "download" if !rules.download => off("Downloads"),
        "save" if !rules.save => off("Saves"),
        "helpful" | "not-helpful" if !rules.rating => off("Ratings"),
        _ if metric_of(kind).is_none() => Err("Unknown activity".into()),
        _ => Ok(()),
    }
}

pub const MAX_WINDOW_DAYS: usize = 366;

/// Every day from `from` to `to`, both included.
pub fn window(from: &str, to: &str) -> Result<Vec<String>, String> {
    if !is_date(from) || !is_date(to) {
        return Err("Pick the first and last day".into());
    }
    if to < from {
        return Err("The window ends before it starts.".into());
    }
    if portal_engine::calendar::calendar_days(from, to)
        > i64::try_from(MAX_WINDOW_DAYS).unwrap_or(0)
    {
        return Err(format!("Pick at most {MAX_WINDOW_DAYS} days."));
    }
    let mut days = Vec::new();
    let mut d = from.to_owned();
    while d.as_str() <= to {
        days.push(d.clone());
        d = add_days(&d, 1);
    }
    Ok(days)
}

/// A share of a whole, as a percentage to one decimal. An empty whole is 0%, never NaN.
#[allow(clippy::cast_precision_loss)]
pub fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64 * 1000.0).round() / 10.0
    }
}

pub struct Activity {
    pub learning: String,
    pub kind: String,
    pub day: String,
    pub viewer: String,
    pub completed: Option<bool>,
}

pub struct LearningFacts {
    pub id: String,
    pub title: String,
    pub topic: String,
    pub topic_label: String,
    pub language: String,
    pub status: String,
}

const TOP_LIMIT: usize = 20;

fn breakdown(
    learnings: &[LearningFacts],
    per: &HashMap<&str, BTreeMap<&str, u64>>,
    key_of: impl Fn(&LearningFacts) -> (String, String),
) -> Vec<Value> {
    let mut rows: BTreeMap<String, (String, u64, u64)> = BTreeMap::new();
    for l in learnings {
        let (key, label) = key_of(l);
        let row = rows.entry(key).or_insert((label, 0, 0));
        let counts = per.get(l.id.as_str());
        row.1 += counts.and_then(|c| c.get("views")).copied().unwrap_or(0);
        row.2 += counts.and_then(|c| c.get("plays")).copied().unwrap_or(0);
    }
    let mut list: Vec<(String, String, u64, u64)> = rows
        .into_iter()
        .map(|(k, (label, v, p))| (k, label, v, p))
        .collect();
    list.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
    list.into_iter()
        .map(|(key, label, views, plays)| json!({ "key": key, "label": label, "views": views, "plays": plays }))
        .collect()
}

/// The Insights report for the learnings covered, over the days of `days`: totals of every activity, people who
/// watched, the share of plays watched to the end and of ratings that were helpful, a day-by-day series, the 20
/// most-watched learnings and views by topic and by language.
pub fn insights(days: &[String], learnings: &[LearningFacts], activity: &[Activity]) -> Value {
    let covered: BTreeSet<&str> = learnings.iter().map(|l| l.id.as_str()).collect();
    let first = days.first().map_or("", String::as_str);
    let last = days.last().map_or("", String::as_str);
    let rows: Vec<&Activity> = activity
        .iter()
        .filter(|a| {
            covered.contains(a.learning.as_str())
                && a.day.as_str() >= first
                && a.day.as_str() <= last
        })
        .collect();
    let mut totals: BTreeMap<&str, u64> = METRICS.iter().map(|m| (*m, 0)).collect();
    let mut daily: BTreeMap<&str, BTreeMap<&str, u64>> = BTreeMap::new();
    let mut per: HashMap<&str, BTreeMap<&str, u64>> = HashMap::new();
    let mut viewers = BTreeSet::new();
    let mut completed = 0_u64;
    for a in &rows {
        let Some(metric) = metric_of(&a.kind) else {
            continue;
        };
        *totals.entry(metric).or_default() += 1;
        *daily
            .entry(a.day.as_str())
            .or_default()
            .entry(metric)
            .or_default() += 1;
        *per.entry(a.learning.as_str())
            .or_default()
            .entry(metric)
            .or_default() += 1;
        if metric == "views" {
            viewers.insert(a.viewer.to_lowercase());
            if a.completed != Some(false) {
                completed += 1;
            }
        }
    }
    let total = |m: &str| totals.get(m).copied().unwrap_or(0);
    let series: Vec<Value> = days
        .iter()
        .map(|d| {
            let mut day = Map::new();
            day.insert("date".into(), json!(d));
            for m in METRICS {
                let n = daily
                    .get(d.as_str())
                    .and_then(|x| x.get(m))
                    .copied()
                    .unwrap_or(0);
                day.insert(m.into(), json!(n));
            }
            Value::Object(day)
        })
        .collect();
    let mut top: Vec<(&LearningFacts, BTreeMap<&str, u64>)> = learnings
        .iter()
        .map(|l| (l, per.get(l.id.as_str()).cloned().unwrap_or_default()))
        .collect();
    let count = |c: &BTreeMap<&str, u64>, m: &str| c.get(m).copied().unwrap_or(0);
    top.sort_by(|(la, a), (lb, b)| {
        count(b, "views")
            .cmp(&count(a, "views"))
            .then_with(|| count(b, "plays").cmp(&count(a, "plays")))
            .then_with(|| la.title.cmp(&lb.title))
    });
    let top: Vec<Value> = top
        .into_iter()
        .take(TOP_LIMIT)
        .map(|(l, c)| {
            let mut row = Map::new();
            row.insert("id".into(), json!(l.id));
            row.insert("title".into(), json!(l.title));
            row.insert("status".into(), json!(l.status));
            for m in METRICS {
                row.insert(m.into(), json!(count(&c, m)));
            }
            Value::Object(row)
        })
        .collect();
    let mut out = Map::new();
    out.insert("from".into(), json!(first));
    out.insert("to".into(), json!(last));
    out.insert(
        "published".into(),
        json!(learnings.iter().filter(|l| l.status == "published").count()),
    );
    out.insert("total".into(), json!(learnings.len()));
    for m in METRICS {
        out.insert(m.into(), json!(total(m)));
    }
    out.insert("uniqueViewers".into(), json!(viewers.len()));
    out.insert("completedViews".into(), json!(completed));
    out.insert(
        "completionRate".into(),
        json!(percent(completed, total("plays")).min(100.0)),
    );
    out.insert(
        "helpfulRate".into(),
        json!(percent(
            total("helpful"),
            total("helpful") + total("notHelpful")
        )),
    );
    out.insert("daily".into(), Value::Array(series));
    out.insert("top".into(), Value::Array(top));
    out.insert(
        "byTopic".into(),
        Value::Array(breakdown(learnings, &per, |l| {
            (l.topic.clone(), l.topic_label.clone())
        })),
    );
    out.insert(
        "byLanguage".into(),
        Value::Array(breakdown(learnings, &per, |l| {
            (l.language.clone(), l.language.clone())
        })),
    );
    Value::Object(out)
}

// ---------- alerts ----------

pub const ALERT_EVENTS: [&str; 16] = [
    "ticket-created",
    "ticket-reopened",
    "ticket-due-soon",
    "ticket-overdue",
    "low-rating",
    "callback-requested",
    "chat-started",
    "faq-submitted",
    "problem-reported",
    "sos-raised",
    "survey-answered",
    "booking-made",
    "booking-cancelled",
    "booking-result",
    "partner-joined",
    "application-sent",
];

/// The subject and text of an alert about `title` (and a line of `detail`).
pub fn alert_message(event: &str, title: &str, detail: &str) -> (String, String) {
    let what = match event {
        "ticket-created" => "New ticket",
        "ticket-reopened" => "Ticket reopened",
        "ticket-due-soon" => "Ticket due soon",
        "ticket-overdue" => "Ticket overdue",
        "low-rating" => "Low rating",
        "callback-requested" => "Callback requested",
        "chat-started" => "New chat",
        "faq-submitted" => "New FAQ question",
        "problem-reported" => "Problem reported",
        "sos-raised" => "URGENT: someone needs help",
        "survey-answered" => "Survey answered",
        "booking-made" => "New booking",
        "booking-cancelled" => "Booking cancelled",
        "booking-result" => "Meeting result",
        "partner-joined" => "New partner",
        "application-sent" => "New application",
        _ => "Support alert",
    };
    let subject: String = format!("{what}: {title}").chars().take(200).collect();
    let body = if detail.trim().is_empty() {
        subject.clone()
    } else {
        format!("{subject}\n\n{}", detail.trim())
    };
    (subject, body)
}

/// An alert in a rule's own words; `{{title}}` and `{{detail}}` are what the usual text says.
pub fn own_words(words: &str, title: &str, detail: &str) -> String {
    // In one pass, so that what a customer wrote is never read as a placeholder.
    words
        .trim()
        .split("{{title}}")
        .map(|part| part.replace("{{detail}}", detail.trim()))
        .collect::<Vec<_>>()
        .join(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> i64 {
        parse_ms(s).unwrap()
    }

    #[test]
    fn reference_numbers_are_the_id_tail_and_reports_count_up() {
        assert_eq!(ticket_no("ST", "665f1c2e9b1d4a0012abcdef"), "ST-ABCDEF");
        assert_eq!(ticket_no("CB", "abc"), "CB-ABC");
        assert_eq!(report_no(1), "RPT-000001");
        assert_eq!(
            next_report_seq(["RPT-000007", "RPT-000002", "x"].into_iter()),
            8
        );
        assert_eq!(next_report_seq(std::iter::empty()), 1);
    }

    #[test]
    fn reopen_window_is_three_calendar_days_in_the_zone() {
        // 12:00 UTC on 10 June is 17:30 in India: reopenable through 12 June, closed from the start of 13 June IST.
        let resolved = at("2026-06-10T12:00:00Z");
        assert_eq!(
            iso(reopen_deadline(resolved, 3, 330)),
            "2026-06-12T18:30:00Z"
        );
        // 20:00 UTC is already 11 June in India.
        assert_eq!(
            iso(reopen_deadline(at("2026-06-10T20:00:00Z"), 3, 330)),
            "2026-06-13T18:30:00Z"
        );
        assert!(!reopen_expired(
            Some(resolved),
            at("2026-06-12T18:00:00Z"),
            3,
            330
        ));
        assert!(reopen_expired(
            Some(resolved),
            at("2026-06-12T18:30:00Z"),
            3,
            330
        ));
        assert!(reopen_expired(
            Some(resolved),
            at("2026-06-15T00:00:00Z"),
            3,
            330
        ));
        assert!(!reopen_expired(None, at("2030-01-01T00:00:00Z"), 3, 330));
        // UTC and New York (EDT, -240).
        assert_eq!(iso(reopen_deadline(resolved, 3, 0)), "2026-06-13T00:00:00Z");
        assert!(!reopen_expired(
            Some(resolved),
            at("2026-06-12T23:59:00Z"),
            3,
            0
        ));
        assert!(reopen_expired(
            Some(resolved),
            at("2026-06-13T00:00:00Z"),
            3,
            0
        ));
        assert_eq!(
            iso(reopen_deadline(resolved, 3, -240)),
            "2026-06-13T04:00:00Z"
        );
    }

    #[test]
    fn first_reply_times_follow_the_priority() {
        let s = Settings::from_values(None);
        assert_eq!(s.sla.hours("urgent"), 1.0);
        assert_eq!(s.sla.hours("high"), 4.0);
        assert_eq!(s.sla.hours("anything"), 24.0);
        let opened = at("2026-06-10T09:00:00Z");
        let due = first_reply_due(opened, 4.0);
        assert_eq!(iso(due), "2026-06-10T13:00:00Z");
        assert_eq!(
            sla_state(Some(opened), Some(due), None, at("2026-06-10T10:00:00Z")),
            "on-track"
        );
        assert_eq!(
            sla_state(Some(opened), Some(due), None, at("2026-06-10T12:30:00Z")),
            "due-soon"
        );
        assert_eq!(
            sla_state(Some(opened), Some(due), None, at("2026-06-10T13:00:00Z")),
            "overdue"
        );
        assert_eq!(
            sla_state(Some(opened), Some(due), Some(at("2026-06-10T11:00:00Z")), 0),
            "met"
        );
        assert_eq!(
            sla_state(Some(opened), Some(due), Some(at("2026-06-10T14:00:00Z")), 0),
            "late"
        );
        assert_eq!(sla_state(None, None, None, 0), "none");
        assert_eq!(day_at(at("2026-06-10T20:00:00Z"), 330), "2026-06-11");
        assert_eq!(day_at(at("2026-06-10T20:00:00Z"), 0), "2026-06-10");
    }

    #[test]
    fn replies_move_the_status_like_the_queue_expects() {
        assert_eq!(after_agent_reply("open"), "waiting-on-customer");
        assert_eq!(after_agent_reply("resolved"), "resolved");
        for s in ["waiting-on-customer", "resolved", "closed"] {
            assert_eq!(after_customer_reply(s), "open");
        }
        assert_eq!(after_customer_reply("open"), "open");
        assert_eq!(check_body("  hi ", 0).unwrap(), "hi");
        assert_eq!(check_body(" ", 0).unwrap_err(), "Reply text is required");
        assert_eq!(check_body("", 1).unwrap(), "");
    }

    #[test]
    fn feedback_is_once_from_one_to_five_after_resolving() {
        assert_eq!(check_feedback("resolved", None, 5.0), Ok(5));
        assert_eq!(check_feedback("closed", None, 1.0), Ok(1));
        assert_eq!(
            check_feedback("resolved", None, 6.0).unwrap_err(),
            "Rating must be 1-5"
        );
        assert_eq!(
            check_feedback("resolved", None, 0.0).unwrap_err(),
            "Rating must be 1-5"
        );
        assert_eq!(
            check_feedback("resolved", None, 2.5).unwrap_err(),
            "Rating must be 1-5"
        );
        assert_eq!(
            check_feedback("open", None, 4.0).unwrap_err(),
            "Ticket must be resolved before feedback"
        );
        assert_eq!(
            check_feedback("closed", Some(3.0), 4.0).unwrap_err(),
            "Feedback already submitted"
        );
    }

    #[test]
    fn a_new_ticket_needs_a_subject_and_a_message() {
        let e = check_ticket(&TicketInput::default());
        assert_eq!(e["subject"], "Subject is required");
        assert_eq!(e["description"], "Message is required");
        let t = TicketInput {
            subject: "Refund".into(),
            description: "Please".into(),
            email: "nope".into(),
            priority: Some("whenever".into()),
            ..TicketInput::default()
        };
        let e = check_ticket(&t);
        assert_eq!(e["email"], "Enter a valid email");
        assert!(e.contains_key("priority"));
        assert!(!e.contains_key("subject"));
    }

    #[test]
    fn call_outcomes_record_minutes_as_seconds() {
        assert_eq!(duration_seconds(Some(2.5)), Some(150));
        assert_eq!(duration_seconds(Some(0.0)), None);
        assert_eq!(duration_seconds(Some(-3.0)), None);
        assert_eq!(duration_seconds(None), None);
        assert_eq!(callback_after("pending", "contacted"), Ok("contacted"));
        assert_eq!(callback_after("contacted", "close"), Ok("closed"));
        assert_eq!(callback_after("pending", "close"), Ok("closed"));
        assert!(callback_after("contacted", "contacted").is_err());
        assert_eq!(
            callback_after("closed", "close").unwrap_err(),
            "This request is already closed"
        );
    }

    #[test]
    fn transcripts_have_a_header_and_stamped_lines() {
        let text = transcript_text(
            "Support chat transcript",
            &[
                ("Ticket".into(), "CH-ABC123".into()),
                ("Status".into(), "closed".into()),
            ],
            &[
                TranscriptLine {
                    who: "Asha".into(),
                    when: "2026-06-26T10:00:00.000Z".into(),
                    body: "Hi there".into(),
                },
                TranscriptLine {
                    who: "System".into(),
                    when: "2026-06-26T10:01:00.000Z".into(),
                    body: "Chat marked resolved.".into(),
                },
            ],
        );
        assert!(
            text.starts_with("Support chat transcript\nTicket: CH-ABC123\nStatus: closed\n-----")
        );
        assert!(text.contains("[2026-06-26T10:00:00.000Z] Asha: Hi there"));
        assert!(text.ends_with("[2026-06-26T10:01:00.000Z] System: Chat marked resolved."));
        assert_eq!(
            claim_notice("Ravi"),
            "Support executive Ravi will be assisting you now."
        );
        assert_eq!(preview_of("  "), "Attachment");
        assert_eq!(preview_of("a\nb"), "a b");
    }

    #[test]
    fn sla_labels_read_like_the_reply() {
        for (min, max, label) in [
            (24, 48, "24-48 hours"),
            (48, 24, "24-48 hours"),
            (24, 24, "24 hours"),
            (1, 1, "1 hour"),
            (1, 2, "1-2 hours"),
        ] {
            assert_eq!(sla_label(min, max), label);
        }
    }

    #[test]
    fn templates_resolve_every_placeholder_and_leave_unknown_ones() {
        let ctx = ReplyContext {
            ticket_no: "ST-1".into(),
            sender_name: String::new(),
            sender_email: "asha@example.com".into(),
            subject: "Refund".into(),
        };
        let vars = template_variables("support@acme.com", 24, 48, &ctx);
        let expected: BTreeMap<String, String> = [
            ("ticket_no", "ST-1"),
            ("sla", "24-48 hours"),
            ("sla_min_hours", "24"),
            ("sla_max_hours", "48"),
            ("sender_name", "asha@example.com"),
            ("sender_email", "asha@example.com"),
            ("subject", "Refund"),
            ("mailbox", "support@acme.com"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        assert_eq!(vars, expected);
        let only: BTreeMap<String, String> = [("ticket_no".to_owned(), "ST-1".to_owned())].into();
        assert_eq!(
            render_template("{{ticket_no}} {{ typo }} {{constructor}}", &only),
            "ST-1 {{ typo }} {{constructor}}"
        );
        let named = ReplyContext {
            sender_name: "Asha".into(),
            ..ctx
        };
        let vars = template_variables("support@acme.com", 24, 48, &named);
        assert_eq!(
            render_template(
                "Hi {{sender_name}}, ticket {{ticket_no}} within {{sla}}.",
                &vars
            ),
            "Hi Asha, ticket ST-1 within 24-48 hours."
        );
        let p = preview_context();
        let vars = template_variables("m@x.com", 24, 48, &p);
        assert_eq!(
            render_template("{{sender_name}}|{{ticket_no}}|{{subject}}", &vars),
            "Asha|ST-PREVIEW|Refund for an order that never arrived"
        );
    }

    #[test]
    fn mailbox_rules_need_the_reference_and_a_sane_window() {
        assert!(check_mail_rule("Ref {{ticket_no}}", 24.0, 48.0).is_empty());
        let e = check_mail_rule("No reference", 24.0, 48.0);
        assert!(e["replyTemplate"].contains("{{ticket_no}}"));
        assert_eq!(
            check_mail_rule(" ", 24.0, 48.0)["replyTemplate"],
            "Write the reply"
        );
        let e = check_mail_rule("{{ticket_no}}", 0.0, 721.0);
        assert!(e.contains_key("slaMinHours") && e.contains_key("slaMaxHours"));
        let e = check_mail_rule("{{ticket_no}}", 48.0, 24.0);
        assert_eq!(
            e["slaMaxHours"],
            "The longest time cannot be shorter than the shortest"
        );
    }

    #[test]
    fn problem_categories_get_stable_keys_and_one_must_remain() {
        assert_eq!(category_key("Lost booking!"), "LOST_BOOKING_");
        assert_eq!(category_key(" bug "), "BUG");
        let rows = vec![
            CategoryInput {
                label: Some("Payments".into()),
                ..CategoryInput::default()
            },
            CategoryInput {
                key: Some("BUG".into()),
                label: Some("Bugs".into()),
                active: Some(false),
                sort_order: Some(7.0),
            },
            CategoryInput {
                label: Some("payments".into()),
                ..CategoryInput::default()
            },
            CategoryInput {
                label: Some("  ".into()),
                ..CategoryInput::default()
            },
        ];
        let out = normalize_categories(&rows).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            Category {
                key: "PAYMENTS".into(),
                label: "Payments".into(),
                active: true,
                sort_order: 0
            }
        );
        assert_eq!(
            out[1],
            Category {
                key: "BUG".into(),
                label: "Bugs".into(),
                active: false,
                sort_order: 7
            }
        );
        assert_eq!(
            normalize_categories(&[]).unwrap_err(),
            "Keep at least one category"
        );
        assert_eq!(
            default_categories()
                .iter()
                .map(|c| c.key.as_str())
                .collect::<Vec<_>>(),
            ["BUG", "IDEA", "QUESTION", "OTHER"]
        );
    }

    #[test]
    fn reports_check_the_category_length_and_screenshots() {
        let form = Settings::from_values(None).problem;
        assert_eq!(form.min_length, 10);
        assert_eq!(
            check_report(&form, "bug", "The page will not load", 7).unwrap(),
            ("Bug".to_owned(), 5)
        );
        assert_eq!(
            check_report(&form, "", "x", 0).unwrap_err()["category"],
            "Pick a category"
        );
        assert_eq!(
            check_report(&form, "Nope", "long enough text", 0).unwrap_err()["category"],
            "Pick one of the categories"
        );
        assert_eq!(
            check_report(&form, "Idea", "short", 0).unwrap_err()["message"],
            "Please write at least 10 characters"
        );
        let off = ProblemForm {
            screenshots: false,
            ..form
        };
        assert_eq!(
            check_report(&off, "Idea", "A much longer idea", 3)
                .unwrap()
                .1,
            0
        );
    }

    #[test]
    fn settings_clamp_like_the_form_and_check_the_rest() {
        let s = Settings::from_values(None);
        let input = SettingsInput {
            problem_min_length: Some(0.4),
            problem_max_screenshots: Some(40.0),
            sla_high_hours: Some(8.0),
            learning_formats: Some(vec!["webm".into(), "avi".into()]),
            ..SettingsInput::default()
        };
        let out = apply_settings(&s, &input).unwrap();
        assert_eq!(out.problem.min_length, 1);
        assert_eq!(out.problem.max_screenshots, 10);
        assert_eq!(out.sla.high, 8.0);
        assert_eq!(out.learning.formats, ["webm"]);
        let bad = SettingsInput {
            sla_low_hours: Some(0.0),
            reopen_days: Some(31.0),
            learning_formats: Some(vec![]),
            learning_min_seconds: Some(600.0),
            learning_max_seconds: Some(60.0),
            problem_categories: Some(vec![]),
            ..SettingsInput::default()
        };
        let e = apply_settings(&s, &bad).unwrap_err();
        assert_eq!(e["slaLowHours"], "Use more than 0 and at most 720 hours");
        assert_eq!(e["reopenDays"], "Use a whole number from 0 to 30");
        assert_eq!(e["learningFormats"], "Allow at least one video format");
        assert_eq!(
            e["learningMinSeconds"],
            "The shortest length cannot be more than the longest"
        );
        assert_eq!(e["problemCategories"], "Keep at least one category");
        // Saved values read back the same.
        let back = Settings::from_values(Some(&out.values()));
        assert_eq!(back, out);
    }

    #[test]
    fn faq_questions_and_answers_are_checked() {
        assert_eq!(check_question("", "")["question"], "Question is required");
        assert_eq!(
            check_question("Why", "")["question"],
            "Use at least 5 characters"
        );
        assert_eq!(
            check_question("Why is it slow?", "bad")["email"],
            "Invalid email"
        );
        assert!(check_question("Why is it slow?", "a@b.co").is_empty());
        assert!(check_faq("Q?", "").contains_key("answer"));
    }

    #[test]
    fn learnings_follow_the_fixed_checks_and_the_settings() {
        let mut rules = Settings::from_values(None).learning;
        let ok = LearningInput {
            title: "Getting started".into(),
            topic: "t1".into(),
            video_url: "https://cdn.example.com/v/start.mp4?sig=1".into(),
            duration_sec: Some(120.0),
            ..LearningInput::default()
        };
        assert!(check_learning(&ok, &rules, None).is_empty());
        assert_eq!(
            extension_of("https://cdn.example.com/v/start.MP4?x=1"),
            "mp4"
        );
        assert_eq!(extension_of("https://cdn.example.com/watch"), "");
        let e = check_learning(&LearningInput::default(), &rules, None);
        assert_eq!(e["title"], "Give the learning a title");
        assert_eq!(e["topic"], "Pick a topic");
        assert_eq!(e["videoUrl"], "Add the video link or send a video");
        let http = LearningInput {
            video_url: "http://x.com/a.mp4".into(),
            ..ok.clone()
        };
        assert_eq!(
            check_learning(&http, &rules, None)["videoUrl"],
            "The video must be an https link"
        );
        rules.thumbnail = true;
        rules.description = true;
        rules.min_seconds = 150;
        rules.formats = vec!["webm".into()];
        let e = check_learning(&ok, &rules, None);
        assert_eq!(e["thumbnail"], "Add a thumbnail");
        assert_eq!(e["description"], "Add a description");
        assert_eq!(
            e["durationSec"],
            "The video is too short (at least 150 seconds)"
        );
        assert_eq!(e["videoUrl"], "Video format not allowed (allowed: webm)");
        // The same video as before is not judged again.
        let e = check_learning(
            &ok,
            &rules,
            Some("https://cdn.example.com/v/start.mp4?sig=1"),
        );
        assert!(!e.contains_key("durationSec") && !e.contains_key("videoUrl"));
        rules.max_seconds = 100;
        rules.min_seconds = 0;
        let e = check_learning(&ok, &rules, None);
        assert_eq!(
            e["durationSec"],
            "The video is too long (at most 100 seconds)"
        );
    }

    #[test]
    fn activity_respects_the_switches() {
        let mut rules = Settings::from_values(None).learning;
        assert!(check_activity("view", "", &rules).is_ok());
        assert_eq!(
            check_activity("download", "", &rules).unwrap_err(),
            "Downloads are switched off for learnings"
        );
        assert_eq!(
            check_activity("comment", " ", &rules).unwrap_err(),
            "Write the comment"
        );
        rules.rating = false;
        assert!(check_activity("not-helpful", "", &rules).is_err());
        assert!(check_activity("dance", "", &rules).is_err());
        assert_eq!(metric_of("not-helpful"), Some("notHelpful"));
    }

    fn act(
        learning: &str,
        kind: &str,
        day: &str,
        viewer: &str,
        completed: Option<bool>,
    ) -> Activity {
        Activity {
            learning: learning.into(),
            kind: kind.into(),
            day: day.into(),
            viewer: viewer.into(),
            completed,
        }
    }

    #[test]
    fn insights_count_every_activity_in_the_window() {
        let days = window("2026-06-01", "2026-06-03").unwrap();
        assert_eq!(days, ["2026-06-01", "2026-06-02", "2026-06-03"]);
        assert_eq!(
            window("2026-06-03", "2026-06-01").unwrap_err(),
            "The window ends before it starts."
        );
        assert_eq!(
            window("2025-01-01", "2026-06-01").unwrap_err(),
            "Pick at most 366 days."
        );
        assert_eq!(
            window("", "2026-06-01").unwrap_err(),
            "Pick the first and last day"
        );
        let learnings = vec![
            LearningFacts {
                id: "a".into(),
                title: "Alpha".into(),
                topic: "t1".into(),
                topic_label: "Basics".into(),
                language: "en".into(),
                status: "published".into(),
            },
            LearningFacts {
                id: "b".into(),
                title: "Beta".into(),
                topic: "t2".into(),
                topic_label: "Billing".into(),
                language: "hi".into(),
                status: "draft".into(),
            },
            LearningFacts {
                id: "c".into(),
                title: "Gamma".into(),
                topic: "t1".into(),
                topic_label: "Basics".into(),
                language: "en".into(),
                status: "published".into(),
            },
        ];
        let activity = vec![
            act("a", "view", "2026-06-01", "x@a.com", Some(true)),
            act("a", "view", "2026-06-02", "X@a.com", Some(false)),
            act("a", "play", "2026-06-01", "x@a.com", None),
            act("a", "play", "2026-06-02", "x@a.com", None),
            act("b", "view", "2026-06-02", "y@a.com", None),
            act("b", "helpful", "2026-06-02", "y@a.com", None),
            act("b", "not-helpful", "2026-06-03", "z@a.com", None),
            act("b", "helpful", "2026-06-03", "w@a.com", None),
            act("c", "play", "2026-06-03", "y@a.com", None),
            act("c", "view", "2026-05-31", "y@a.com", None), // outside the window
            act("zz", "view", "2026-06-02", "y@a.com", None), // not covered
        ];
        let r = insights(&days, &learnings, &activity);
        assert_eq!(r["views"], 3);
        assert_eq!(r["plays"], 3);
        assert_eq!(r["helpful"], 2);
        assert_eq!(r["notHelpful"], 1);
        assert_eq!(r["uniqueViewers"], 2);
        // Views not marked unfinished count as completed: 2 of 3 plays.
        assert_eq!(r["completedViews"], 2);
        assert_eq!(r["completionRate"], 66.7);
        assert_eq!(r["helpfulRate"], 66.7);
        assert_eq!(r["published"], 2);
        assert_eq!(r["total"], 3);
        assert_eq!(r["daily"][1]["views"], 2);
        assert_eq!(r["daily"][2]["plays"], 1);
        assert_eq!(r["top"][0]["title"], "Alpha");
        assert_eq!(r["top"][1]["title"], "Beta");
        assert_eq!(r["top"][2]["title"], "Gamma");
        assert_eq!(
            r["byTopic"][0],
            json!({ "key": "t1", "label": "Basics", "views": 2, "plays": 3 })
        );
        assert_eq!(
            r["byLanguage"][1],
            json!({ "key": "hi", "label": "hi", "views": 1, "plays": 0 })
        );
        assert_eq!(percent(1, 3), 33.3);
        assert_eq!(percent(1, 0), 0.0);
    }

    #[test]
    fn alerts_name_the_event() {
        let (subject, body) = alert_message("ticket-created", "Refund", "From asha@acme.com");
        assert_eq!(subject, "New ticket: Refund");
        assert_eq!(body, "New ticket: Refund\n\nFrom asha@acme.com");
        assert_eq!(alert_message("low-rating", "X", "").1, "Low rating: X");
    }
}
