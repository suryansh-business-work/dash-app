//! The Communications portal's calculations, with no database: rendering an email from a template and its
//! fragment, the email dashboard and template usage from the message log, mail preferences (which categories a
//! person may switch off, and who is opted out now), OTP analytics by day, and the calls dashboard.

use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

pub const DAY_MS: i64 = 86_400_000;

/// A message field as trimmed text ("" when absent or not text).
pub fn text(values: &Map<String, Value>, key: &str) -> String {
    values
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub fn number(values: &Map<String, Value>, key: &str) -> Option<f64> {
    values.get(key).and_then(Value::as_f64)
}

pub fn flag(values: &Map<String, Value>, key: &str) -> bool {
    values.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Milliseconds since the epoch of an RFC 3339 instant.
pub fn millis(iso: &str) -> Option<i64> {
    mongodb::bson::DateTime::parse_rfc3339_str(iso)
        .ok()
        .map(mongodb::bson::DateTime::timestamp_millis)
}

/// An instant as RFC 3339 (UTC, milliseconds).
pub fn iso(ms: i64) -> String {
    mongodb::bson::DateTime::from_millis(ms)
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

fn re(cell: &'static OnceLock<Regex>, src: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(src).expect("valid pattern"))
}

// ---- Email rendering ----

/// Every `{{ var }}` name a body uses (word characters only), each once, in order of first use.
pub fn detect_variables(source: &str) -> Vec<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    let mut seen = HashSet::new();
    re(&R, r"\{\{\s*([A-Za-z0-9_]+)\s*\}\}")
        .captures_iter(source)
        .map(|c| c[1].to_owned())
        .filter(|v| seen.insert(v.clone()))
        .collect()
}

/// Every `{{ name }}` the text references, dotted names included.
fn referenced(text: &str) -> Vec<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    let mut seen = HashSet::new();
    re(&R, r"\{\{\s*([^{}\s]+)\s*\}\}")
        .captures_iter(text)
        .map(|c| c[1].to_owned())
        .filter(|v| seen.insert(v.clone()))
        .collect()
}

/// Fills the placeholders the text references. A value may bring a placeholder of its own (a footer note written
/// with `{{company}}`), so it repeats, at most four passes, which also stops a value that names itself.
pub fn apply_vars(source: &str, vars: &HashMap<String, String>) -> String {
    let mut out = source.to_owned();
    for _ in 0..4 {
        let pending: Vec<String> = referenced(&out)
            .into_iter()
            .filter(|k| vars.contains_key(k))
            .collect();
        if pending.is_empty() {
            break;
        }
        for k in pending {
            let pattern = Regex::new(&format!(r"\{{\{{\s*{}\s*\}}\}}", regex::escape(&k)))
                .expect("escaped name");
            out = pattern
                .replace_all(&out, regex::NoExpand(&vars[&k]))
                .into_owned();
        }
    }
    out
}

/// Where the header goes in: just inside the opening `<body …>`.
fn body_open_end(html: &str) -> Option<usize> {
    static R: OnceLock<Regex> = OnceLock::new();
    let open = re(&R, r"(?i)<body\b").find(html)?.start();
    html[open..].find('>').map(|close| open + close + 1)
}

/// Wraps a template's HTML in a fragment's header and footer: inside `<body>` when the template is a whole
/// document, around it when it is a piece of HTML. Nothing to add leaves it as it was.
pub fn compose_fragment(body: &str, header: &str, footer: &str) -> (String, bool) {
    let head = if header.trim().is_empty() {
        String::new()
    } else {
        format!("\n{header}\n")
    };
    let foot = if footer.trim().is_empty() {
        String::new()
    } else {
        format!("\n{footer}\n")
    };
    if head.is_empty() && foot.is_empty() {
        return (body.to_owned(), false);
    }
    let start = body_open_end(body);
    let end = body.to_ascii_lowercase().rfind("</body>");
    match (start, end) {
        (Some(s), Some(e)) if e >= s => (
            format!("{}{head}{}{foot}{}", &body[..s], &body[s..e], &body[e..]),
            true,
        ),
        // A body tag that is not a whole document is not something to cut into.
        (Some(_), _) | (_, Some(_)) => (body.to_owned(), false),
        (None, None) => (
            format!("{}{body}{}", head.trim_start(), foot.trim_end()),
            true,
        ),
    }
}

/// `footer_note` for the footer: what the caller passed, else the template's own sentence (its placeholders
/// filled first), else nothing.
pub fn with_footer_note(note: &str, vars: &HashMap<String, String>) -> HashMap<String, String> {
    let mut out = vars.clone();
    if out.contains_key("footer_note") {
        return out;
    }
    let own = note.trim();
    let value = if own.is_empty() {
        String::new()
    } else {
        apply_vars(own, vars)
    };
    out.insert("footer_note".into(), value);
    out
}

/// A fragment as a template names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Fragment {
    pub name: String,
    pub header: String,
    pub footer: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rendered {
    pub html: String,
    pub subject: String,
    /// Stops the send: an empty body.
    pub errors: Vec<String>,
    /// Worth a look, but it still sends: a fragment switched off or missing, a variable with no value.
    pub warnings: Vec<String>,
    /// The variables the wrapped source uses.
    pub variables: Vec<String>,
    pub wrapped: bool,
}

/// The one way a template body becomes an email: wrap it in the fragment, fill the footer sentence, fill the
/// variables. The send, the editor's preview and the test send all go through it.
pub fn render(
    body: &str,
    subject: &str,
    fragment: Option<Result<&Fragment, &str>>,
    footer_note: &str,
    vars: &HashMap<String, String>,
) -> Rendered {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    if body.trim().is_empty() {
        errors.push("No message body".to_owned());
    }
    let (source, wrapped) = match fragment {
        None => (body.to_owned(), false),
        Some(Err(name)) => {
            warnings.push(format!(
                "Fragment \"{name}\" is missing: sending without a header and footer"
            ));
            (body.to_owned(), false)
        }
        Some(Ok(f)) if !f.active => {
            warnings.push(format!(
                "Fragment \"{}\" is switched off: sending without a header and footer",
                f.name
            ));
            (body.to_owned(), false)
        }
        Some(Ok(f)) => compose_fragment(body, &f.header, &f.footer),
    };
    let filled = with_footer_note(footer_note, vars);
    let mut variables = detect_variables(&format!("{subject}\n{source}"));
    // The person's own link is filled in when the email is sent.
    variables.retain(|v| v != "unsubscribe_url");
    for v in &variables {
        if !filled.contains_key(v) {
            warnings.push(format!("No value for {{{{{v}}}}}"));
        }
    }
    Rendered {
        html: apply_vars(&source, &filled),
        subject: apply_vars(subject, &filled),
        errors,
        warnings,
        variables,
        wrapped,
    }
}

/// Variables as a page sends them: an object, or its JSON text. Numbers and booleans become text.
pub fn parse_vars(value: &Value) -> Result<HashMap<String, String>, String> {
    let object = match value {
        Value::Null => return Ok(HashMap::new()),
        Value::String(s) if s.trim().is_empty() => return Ok(HashMap::new()),
        Value::String(s) => serde_json::from_str::<Value>(s)
            .map_err(|_| "The variables are not valid JSON.".to_owned())?,
        other => other.clone(),
    };
    let Value::Object(map) = object else {
        return Err("The variables must be a JSON object of names and values.".into());
    };
    Ok(map
        .into_iter()
        .map(|(k, v)| {
            let s = match v {
                Value::String(s) => s,
                Value::Null => String::new(),
                other => other.to_string(),
            };
            (k, s)
        })
        .collect())
}

/// One template variable as the editor lists it.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, Serialize)]
pub struct Variable {
    pub key: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sample: String,
}

/// A template's `variables` field: its JSON list, or none when absent or broken.
pub fn template_variables(raw: &str) -> Vec<Variable> {
    serde_json::from_str(raw).unwrap_or_default()
}

/// Each listed variable's sample, for a preview with nothing typed in.
pub fn sample_vars(list: &[Variable]) -> HashMap<String, String> {
    list.iter()
        .map(|v| {
            let s = if v.sample.is_empty() {
                format!("{{{{{}}}}}", v.key)
            } else {
                v.sample.clone()
            };
            (v.key.clone(), s)
        })
        .collect()
}

/// A test goes to exactly one address: no lists, no blanks, nothing that is not an address.
pub fn single_email(to: &str) -> Option<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    let t = to.trim();
    (!t.contains([',', ';']) && re(&R, r"^[^\s@]+@[^\s@]+\.[^\s@]+$").is_match(t))
        .then(|| t.to_owned())
}

pub const TEST_REFUSED: &str = "Enter one valid email address to send the test to";

/// The email category a template's category sends as.
pub fn message_category(template_category: &str) -> &str {
    match template_category {
        "utility" | "" => "transactional",
        other => other,
    }
}

// ---- Mail preferences ----

/// Every email category, in send order.
pub const EMAIL_CATEGORIES: [&str; 9] = [
    "transactional",
    "authentication",
    "marketing",
    "service",
    "notification",
    "support",
    "billing",
    "legal",
    "internal",
];

/// Staff-only mail: never offered as a choice.
const HIDDEN: [&str; 1] = ["internal"];
/// Sent whatever the preference says: sign-in codes, receipts, legal notices and the record of something the
/// person just did.
const REQUIRED: [&str; 4] = ["authentication", "billing", "legal", "transactional"];

/// The categories a person sees on their preferences.
pub fn preference_categories() -> Vec<&'static str> {
    EMAIL_CATEGORIES
        .iter()
        .copied()
        .filter(|c| !HIDDEN.contains(c))
        .collect()
}

/// The ones a person can switch off.
pub fn optional_categories() -> Vec<&'static str> {
    preference_categories()
        .into_iter()
        .filter(|c| !REQUIRED.contains(c))
        .collect()
}

pub fn is_optional_category(category: &str) -> bool {
    optional_categories().contains(&category)
}

pub fn is_preference_category(category: &str) -> bool {
    preference_categories().contains(&category)
}

/// The message an opt-out came from (`campaign:<id>` or `template:<name>`); anything else is dropped rather than
/// refused, because a mangled link must still unsubscribe.
pub fn clean_ref(raw: &str) -> String {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = raw.trim();
    if re(&R, r"^(campaign|template):[A-Za-z0-9_.-]{1,80}$").is_match(r) {
        r.to_owned()
    } else {
        String::new()
    }
}

/// A stored ref as its two halves (what a page shows as a link).
#[cfg(test)]
pub fn parse_ref(r: &str) -> Option<(String, String)> {
    let clean = clean_ref(r);
    if clean.is_empty() || clean != r {
        return None;
    }
    let (kind, id) = clean.split_once(':')?;
    Some((kind.to_owned(), id.to_owned()))
}

/// The window the preference report reads: 30 days unless asked, at most a year.
pub fn clamp_preference_days(input: Option<i64>) -> i64 {
    match input {
        Some(n) if n >= 1 => n.min(365),
        _ => 30,
    }
}

/// One preference change, oldest first in the lists below.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub email: String,
    /// The digits of the number a WhatsApp or SMS change is about ("" when it has none).
    pub phone: String,
    pub category: String,
    pub channel: String,
    pub subscribed: bool,
    pub origin: String,
    pub at_ms: i64,
}

impl Change {
    pub fn from_values(values: &Map<String, Value>, at_ms: i64) -> Self {
        Self {
            email: text(values, "email").to_lowercase(),
            phone: phone_digits(&text(values, "phone")),
            category: text(values, "category"),
            channel: {
                let c = text(values, "channel");
                if c.is_empty() { "email".into() } else { c }
            },
            subscribed: flag(values, "subscribed"),
            origin: text(values, "origin"),
            at_ms,
        }
    }
}

/// The categories each address is opted out of now: the latest change per address and category wins.
pub fn opted_out_now(changes: &[Change], channel: &str) -> BTreeMap<String, Vec<String>> {
    let mut latest: BTreeMap<(String, String), (i64, usize, bool)> = BTreeMap::new();
    for (i, c) in changes
        .iter()
        .enumerate()
        .filter(|(_, c)| c.channel == channel)
    {
        let key = (c.email.clone(), c.category.clone());
        let newer = latest
            .get(&key)
            .is_none_or(|(at, j, _)| (c.at_ms, i) >= (*at, *j));
        if newer {
            latest.insert(key, (c.at_ms, i, c.subscribed));
        }
    }
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ((email, category), (_, _, subscribed)) in latest {
        if !subscribed {
            out.entry(email).or_default().push(category);
        }
    }
    out
}

/// The address inside `Asha <asha@acme.com>`, or the text itself.
pub fn bare_address(to: &str) -> String {
    let inner = to
        .rsplit_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .map_or(to, |(address, _)| address);
    inner.trim().to_lowercase()
}

/// A phone number as its digits, without the leading zeros some write before it ("" when it is not a number).
pub fn phone_digits(raw: &str) -> String {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_start_matches('0');
    if (7..=15).contains(&digits.len()) {
        digits.to_owned()
    } else {
        String::new()
    }
}

/// Two ways of writing one number: with or without the country code.
fn same_phone(a: &str, b: &str) -> bool {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    !short.is_empty() && (long == short || (short.len() >= 10 && long.ends_with(short)))
}

/// The channels people have preferences for.
pub const PREFERENCE_CHANNELS: [&str; 3] = ["email", "whatsapp", "sms"];

/// The channel of a preference that was asked for; email when it is none of them.
pub fn preference_channel(asked: &str) -> &'static str {
    let known = PREFERENCE_CHANNELS.iter().find(|c| **c == asked.trim());
    known.unwrap_or(&"email")
}

/// Has `to` switched messages of `category` off on `channel`? Required categories never read a preference.
pub fn blocked(changes: &[Change], channel: &str, to: &str, category: &str) -> bool {
    if !is_optional_category(category) {
        return false;
    }
    let (email, phone) = (bare_address(to), phone_digits(to));
    changes
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.channel == channel
                && c.category == category
                && match channel {
                    "email" => c.email == email,
                    "whatsapp" | "sms" => same_phone(&c.phone, &phone),
                    _ => false,
                }
        })
        .max_by_key(|(i, c)| (c.at_ms, *i))
        .is_some_and(|(_, c)| !c.subscribed)
}

/// Who of a message's recipients still gets it, or None when nobody switched it off (the recipients stay as written).
pub fn still_wanted(
    changes: &[Change],
    channel: &str,
    to: &str,
    category: &str,
) -> Option<Vec<String>> {
    let people: Vec<&str> = to
        .split([',', ';', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let kept: Vec<String> = people
        .iter()
        .filter(|p| !blocked(changes, channel, p, category))
        .map(|p| (*p).to_owned())
        .collect();
    (kept.len() < people.len()).then_some(kept)
}

/// Why a message nobody wants is not sent.
pub fn opted_out_reason(channel: &str, category: &str) -> String {
    let kind = match channel {
        "whatsapp" => "WhatsApp messages",
        "sms" => "SMS",
        _ => "email",
    };
    format!("Opted out of {category} {kind}")
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CategoryRow {
    pub category: String,
    pub opted_out_now: usize,
    pub opt_outs: usize,
    pub opt_ins: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bucket {
    pub key: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreferenceSummary {
    pub range_days: i64,
    pub people_opted_out: usize,
    pub people_opted_out_all: usize,
    pub opt_outs: usize,
    pub opt_ins: usize,
    pub by_category: Vec<CategoryRow>,
    pub by_source: Vec<Bucket>,
}

/// The state (who is opted out now) and the history in the window (opt-outs, opt-ins, where they came from).
/// Someone opted out of one category is still reachable; someone opted out of every optional one is gone.
pub fn preference_summary(
    changes: &[Change],
    channel: &str,
    days: i64,
    now_ms: i64,
) -> PreferenceSummary {
    let since = now_ms - days * DAY_MS;
    let now = opted_out_now(changes, channel);
    let optional = optional_categories();
    let in_window: Vec<&Change> = changes
        .iter()
        .filter(|c| c.channel == channel && c.at_ms >= since)
        .collect();
    let by_category: Vec<CategoryRow> = preference_categories()
        .into_iter()
        .map(|cat| CategoryRow {
            category: cat.to_owned(),
            opted_out_now: now
                .values()
                .filter(|cs| cs.iter().any(|c| c == cat))
                .count(),
            opt_outs: in_window
                .iter()
                .filter(|c| c.category == cat && !c.subscribed)
                .count(),
            opt_ins: in_window
                .iter()
                .filter(|c| c.category == cat && c.subscribed)
                .count(),
        })
        .collect();
    let mut sources: BTreeMap<String, usize> = BTreeMap::new();
    for c in &in_window {
        let key = if c.origin.is_empty() {
            "unrecorded".to_owned()
        } else {
            c.origin.clone()
        };
        *sources.entry(key).or_default() += 1;
    }
    let mut by_source: Vec<Bucket> = sources
        .into_iter()
        .map(|(key, count)| Bucket { key, count })
        .collect();
    by_source.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    PreferenceSummary {
        range_days: days,
        people_opted_out: now.len(),
        people_opted_out_all: now
            .values()
            .filter(|cs| optional.iter().all(|o| cs.iter().any(|c| c == o)))
            .count(),
        opt_outs: by_category.iter().map(|r| r.opt_outs).sum(),
        opt_ins: by_category.iter().map(|r| r.opt_ins).sum(),
        by_category,
        by_source,
    }
}

// ---- Email dashboard and template usage (from the message log) ----

/// The window the email dashboard reads: 7 days unless asked, at most 90.
pub fn clamp_email_days(input: Option<i64>) -> i64 {
    match input {
        Some(n) if n >= 1 => n.min(90),
        _ => 7,
    }
}

/// One email message as the log reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct LogRow {
    pub to: String,
    pub template: String,
    pub status: String,
    pub error: String,
    pub at_ms: i64,
}

impl LogRow {
    pub fn from_values(values: &Map<String, Value>, at_ms: i64) -> Self {
        Self {
            to: text(values, "recipient"),
            template: text(values, "template"),
            status: text(values, "status"),
            error: text(values, "error"),
            at_ms,
        }
    }

    /// Handed to a provider that took it.
    pub fn sent(&self) -> bool {
        matches!(self.status.as_str(), "sent" | "delivered" | "read")
    }

    /// Tried: sent, skipped on purpose or failed (drafts and the queue are not attempts yet).
    pub fn attempted(&self) -> bool {
        self.sent() || matches!(self.status.as_str(), "skipped" | "failed")
    }
}

/// The people a row was addressed to: the `", "`-joined recipients, nobody when blank.
pub fn addresses(to: &str) -> Vec<String> {
    let t = to.trim();
    if t.is_empty() {
        return Vec::new();
    }
    t.split(", ").map(str::to_owned).collect()
}

/// The free-text reason folded into fixed groups, so the chart has bars, not one per message.
pub fn reason_bucket(reason: &str) -> &'static str {
    if reason == "No recipient address" {
        "No recipient address"
    } else if reason == "No message body" {
        "No message body"
    } else if reason.ends_with("is not active") {
        "Template disabled"
    } else if reason.ends_with("does not exist") {
        "Template missing"
    } else if reason.starts_with("Opted out") {
        "Opted out"
    } else if reason.starts_with("Weekly limit") || reason.starts_with("Daily limit") {
        "Sending limit"
    } else if reason.contains("sending is paused") {
        "Channel paused"
    } else if (reason.starts_with("No ") && reason.contains("connection"))
        || reason.starts_with("The default ")
    {
        "No connection"
    } else if reason.starts_with("Refused by the mail server") {
        "Mail server refused"
    } else {
        "Render or transport error"
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FailingAddress {
    pub address: String,
    pub failures: usize,
    pub last_reason: String,
    pub last_failed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EmailDashboard {
    pub range_days: i64,
    pub attempts: usize,
    pub recipients: usize,
    pub sent: usize,
    pub skipped: usize,
    pub failed: usize,
    pub partially_refused: usize,
    pub not_delivered_reasons: Vec<Bucket>,
    pub not_delivered_templates: Vec<Bucket>,
    pub repeat_failures: Vec<FailingAddress>,
}

fn counted(map: BTreeMap<String, usize>, limit: usize) -> Vec<Bucket> {
    let mut rows: Vec<Bucket> = map
        .into_iter()
        .map(|(key, count)| Bucket { key, count })
        .collect();
    rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    if limit > 0 {
        rows.truncate(limit);
    }
    rows
}

/// What the log says about deliverability over the window. `attempts` counts messages and `recipients` counts
/// people: one message can carry several addresses.
pub fn email_dashboard(rows: &[LogRow], days: i64, now_ms: i64) -> EmailDashboard {
    let since = now_ms - days * DAY_MS;
    let window: Vec<&LogRow> = rows
        .iter()
        .filter(|r| r.at_ms >= since && r.attempted())
        .collect();
    let mut reasons = BTreeMap::new();
    let mut templates = BTreeMap::new();
    for r in window.iter().filter(|r| !r.sent()) {
        *reasons
            .entry(reason_bucket(&r.error).to_owned())
            .or_default() += 1;
        *templates.entry(r.template.clone()).or_default() += 1;
    }
    EmailDashboard {
        range_days: days,
        attempts: window.len(),
        recipients: window.iter().map(|r| addresses(&r.to).len()).sum(),
        sent: window.iter().filter(|r| r.sent()).count(),
        skipped: window.iter().filter(|r| r.status == "skipped").count(),
        failed: window.iter().filter(|r| r.status == "failed").count(),
        partially_refused: window
            .iter()
            .filter(|r| r.sent() && !r.error.is_empty())
            .count(),
        not_delivered_reasons: counted(reasons, 0),
        not_delivered_templates: counted(templates, 8),
        repeat_failures: repeat_failures(&window),
    }
}

/// Addresses that failed more than once in the window: the only bounce signal there is. The ten worst, each with
/// its most recent reason.
fn repeat_failures(window: &[&LogRow]) -> Vec<FailingAddress> {
    let mut failed: Vec<&&LogRow> = window.iter().filter(|r| r.status == "failed").collect();
    failed.sort_by_key(|r| std::cmp::Reverse(r.at_ms));
    let mut by: BTreeMap<String, FailingAddress> = BTreeMap::new();
    for r in failed {
        for a in addresses(&r.to) {
            by.entry(a.clone())
                .and_modify(|f| f.failures += 1)
                .or_insert(FailingAddress {
                    address: a,
                    failures: 1,
                    last_reason: r.error.clone(),
                    last_failed_at: Some(iso(r.at_ms)),
                });
        }
    }
    let mut out: Vec<FailingAddress> = by.into_values().filter(|f| f.failures >= 2).collect();
    out.sort_by(|a, b| {
        b.failures
            .cmp(&a.failures)
            .then_with(|| a.address.cmp(&b.address))
    });
    out.truncate(10);
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TemplateUsage {
    pub slug: String,
    pub sent: usize,
    pub skipped: usize,
    pub failed: usize,
    pub total: usize,
    /// None when it has only ever failed, which is not the same as never used.
    pub last_sent_at: Option<String>,
    pub last_attempt_at: Option<String>,
}

/// How much use each template has seen, counted from the log (never stored, so it cannot disagree with it).
/// Messages without a template are left out; there is no time window.
pub fn template_usage(rows: &[LogRow]) -> Vec<TemplateUsage> {
    let mut by: BTreeMap<String, (TemplateUsage, Option<i64>, i64)> = BTreeMap::new();
    for r in rows
        .iter()
        .filter(|r| !r.template.is_empty() && r.attempted())
    {
        let e = by.entry(r.template.clone()).or_insert_with(|| {
            (
                TemplateUsage {
                    slug: r.template.clone(),
                    sent: 0,
                    skipped: 0,
                    failed: 0,
                    total: 0,
                    last_sent_at: None,
                    last_attempt_at: None,
                },
                None,
                i64::MIN,
            )
        });
        e.0.total += 1;
        if r.sent() {
            e.0.sent += 1;
            e.1 = Some(e.1.map_or(r.at_ms, |m| m.max(r.at_ms)));
        } else if r.status == "skipped" {
            e.0.skipped += 1;
        } else {
            e.0.failed += 1;
        }
        e.2 = e.2.max(r.at_ms);
    }
    by.into_values()
        .map(|(mut u, sent, attempt)| {
            u.last_sent_at = sent.map(iso);
            u.last_attempt_at = Some(iso(attempt));
            u
        })
        .collect()
}

// ---- OTP analytics ----

/// The widest analytics window, in days after the first.
pub const OTP_MAX_DAYS: i64 = 31;

/// Both days, in order, no wider than `max_days`, not ending after `today`. Field errors by key.
pub fn check_window(
    start: &str,
    end: &str,
    today: &str,
    max_days: i64,
) -> Result<(), BTreeMap<&'static str, String>> {
    use portal_engine::calendar::day_number;
    let mut errors = BTreeMap::new();
    let (s, e) = (day_number(start), day_number(end));
    if s.is_none() {
        errors.insert("start", "Choose the first day".to_owned());
    }
    if e.is_none() {
        errors.insert("end", "Choose the last day".to_owned());
    }
    if let (Some(s), Some(e)) = (s, e) {
        let span = e - s;
        if span < 0 {
            errors.insert(
                "start",
                "The first day must be on or before the last".into(),
            );
        } else if span > max_days {
            errors.insert(
                "start",
                format!("Choose a window of at most {max_days} days"),
            );
        }
        if day_number(today).is_some_and(|t| e > t) {
            errors.insert("end", "The last day cannot be in the future".into());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// One OTP request as the analytics read it.
#[derive(Debug, Clone, PartialEq)]
pub struct OtpRow {
    pub day: String,
    pub verified: bool,
    pub token_verified: bool,
    pub failed: bool,
    pub expired: bool,
    pub retries: f64,
    pub sms: f64,
    pub whatsapp: f64,
    pub email: f64,
    pub voice: f64,
    /// Another portal checks it: whether it was typed is not known here.
    pub own: bool,
}

impl OtpRow {
    /// The day is the request's own (`requestedAt`), else the day the record was made.
    pub fn from_values(values: &Map<String, Value>, created_at: &str) -> Self {
        let at = text(values, "requestedAt");
        let day = if at.len() >= 10 {
            at
        } else {
            created_at.to_owned()
        };
        let n = |k: &str| number(values, k).unwrap_or(0.0);
        Self {
            day: day.chars().take(10).collect(),
            verified: flag(values, "verified"),
            token_verified: flag(values, "tokenVerified"),
            failed: text(values, "status") == "failed",
            expired: text(values, "status") == "expired",
            retries: n("retries"),
            sms: n("smsCount"),
            whatsapp: n("whatsappCount"),
            email: n("emailCount"),
            voice: n("voiceCount"),
            own: flag(values, "ownCode"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OtpDay {
    pub date: String,
    pub total: usize,
    pub verified: usize,
    pub token_verified: usize,
    pub failed: usize,
    pub expired: usize,
    pub retries: f64,
    pub sms: f64,
    pub whatsapp: f64,
    pub email: f64,
    pub voice: f64,
}

impl OtpDay {
    fn add(&mut self, r: &OtpRow) {
        self.total += 1;
        self.verified += usize::from(r.verified);
        self.token_verified += usize::from(r.token_verified);
        self.failed += usize::from(r.failed);
        self.expired += usize::from(r.expired);
        self.retries += r.retries;
        self.sms += r.sms;
        self.whatsapp += r.whatsapp;
        self.email += r.email;
        self.voice += r.voice;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OtpAnalytics {
    pub days: Vec<OtpDay>,
    pub total: OtpDay,
    /// Verified ÷ requests checked here, rounded to a whole percent; None when there was none.
    pub verify_rate: Option<i64>,
}

/// Every day of the window (empty days included, newest first, as the report lists them) and the total row.
pub fn otp_analytics(rows: &[OtpRow], start: &str, end: &str) -> OtpAnalytics {
    let mut days: Vec<OtpDay> = portal_engine::calendar::each_day(start, end)
        .into_iter()
        .map(|date| OtpDay {
            date,
            ..OtpDay::default()
        })
        .collect();
    let mut total = OtpDay {
        date: "total".into(),
        ..OtpDay::default()
    };
    let mut checked = 0_i64;
    for r in rows {
        if let Some(d) = days.iter_mut().find(|d| d.date == r.day) {
            d.add(r);
            total.add(r);
            checked += i64::from(!r.own);
        }
    }
    days.reverse();
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let verify_rate =
        (checked > 0).then(|| (total.verified as f64 / checked as f64 * 100.0).round() as i64);
    OtpAnalytics {
        days,
        total,
        verify_rate,
    }
}

// ---- Calls dashboard ----

/// The calls dashboard window: 30 days unless asked, from 1 to 366.
pub fn clamp_call_days(input: Option<i64>) -> i64 {
    match input {
        Some(0) | None => 30,
        Some(n) => n.clamp(1, 366),
    }
}

/// Modes the carrier places (a device call rings from a phone and costs the carrier nothing).
const PLACED_MODES: [&str; 2] = ["portal", "ai"];

#[derive(Debug, Clone, PartialEq)]
pub struct CallRow {
    pub provider: String,
    pub status: String,
    pub mode: String,
    pub duration: f64,
    pub cost: Option<f64>,
    pub currency: String,
    pub at_ms: i64,
}

impl CallRow {
    pub fn from_values(values: &Map<String, Value>, at_ms: i64) -> Self {
        let mode = text(values, "mode");
        Self {
            provider: text(values, "provider"),
            status: text(values, "status"),
            mode: if mode.is_empty() {
                "portal".into()
            } else {
                mode
            },
            duration: number(values, "durationSeconds").unwrap_or(0.0),
            cost: number(values, "cost"),
            currency: text(values, "costCurrency").to_uppercase(),
            at_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProviderStats {
    pub provider: String,
    pub calls: usize,
    pub answered: usize,
    pub failed: usize,
    pub ai_calls: usize,
    pub talk_seconds: f64,
    pub cost: f64,
    pub currency: String,
    pub costed_calls: usize,
    /// What an answered call costs on average, over the answered calls the carrier has priced.
    pub avg_cost_per_call: Option<f64>,
}

/// Carriers by how many calls they placed in the window.
pub fn provider_stats(rows: &[CallRow], since_ms: i64) -> Vec<ProviderStats> {
    let mut by: BTreeMap<String, (ProviderStats, usize, f64)> = BTreeMap::new();
    for r in rows
        .iter()
        .filter(|r| r.at_ms >= since_ms && PLACED_MODES.contains(&r.mode.as_str()))
    {
        let name = if r.provider.is_empty() {
            "Unknown".to_owned()
        } else {
            r.provider.clone()
        };
        let e = by.entry(name.clone()).or_insert_with(|| {
            (
                ProviderStats {
                    provider: name,
                    calls: 0,
                    answered: 0,
                    failed: 0,
                    ai_calls: 0,
                    talk_seconds: 0.0,
                    cost: 0.0,
                    currency: String::new(),
                    costed_calls: 0,
                    avg_cost_per_call: None,
                },
                0,
                0.0,
            )
        });
        let answered = r.status == "completed";
        e.0.calls += 1;
        e.0.answered += usize::from(answered);
        e.0.failed += usize::from(matches!(r.status.as_str(), "failed" | "busy" | "no-answer"));
        e.0.ai_calls += usize::from(r.mode == "ai");
        e.0.talk_seconds += r.duration;
        if let Some(c) = r.cost {
            e.0.cost += c;
            e.0.costed_calls += 1;
            if answered {
                e.1 += 1;
                e.2 += c;
            }
        }
        if r.currency > e.0.currency {
            e.0.currency.clone_from(&r.currency);
        }
    }
    let mut out: Vec<ProviderStats> = by
        .into_values()
        .map(|(mut s, costed_answered, answered_cost)| {
            s.avg_cost_per_call =
                (costed_answered > 0).then(|| answered_cost / count(costed_answered));
            s
        })
        .collect();
    out.sort_by(|a, b| {
        b.calls
            .cmp(&a.calls)
            .then_with(|| a.provider.cmp(&b.provider))
    });
    out
}

/// One AI turn's measured latencies.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Turn {
    pub stt: Option<f64>,
    pub llm: Option<f64>,
    pub tts: Option<f64>,
    pub total: Option<f64>,
    pub at_ms: i64,
}

impl Turn {
    pub fn from_values(values: &Map<String, Value>, at_ms: i64) -> Self {
        Self {
            stt: number(values, "sttMs"),
            llm: number(values, "llmFirstTokenMs"),
            tts: number(values, "ttsFirstAudioMs"),
            total: number(values, "totalMs"),
            at_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Latency {
    pub turns: usize,
    pub avg_stt_ms: Option<f64>,
    pub avg_llm_first_token_ms: Option<f64>,
    pub avg_tts_first_audio_ms: Option<f64>,
    pub avg_total_ms: Option<f64>,
    pub p95_total_ms: Option<f64>,
}

#[allow(clippy::cast_precision_loss)]
fn count(n: usize) -> f64 {
    n as f64
}

fn avg(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0_usize), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / count(n))
}

/// How quickly the AI agent answered: averages of what each turn measured, and the 95th percentile of the total
/// (the value at index min(n − 1, ⌊n × 0.95⌋) of the sorted totals).
pub fn latency_stats(turns: &[Turn], since_ms: i64) -> Latency {
    let window: Vec<&Turn> = turns.iter().filter(|t| t.at_ms >= since_ms).collect();
    let mut totals: Vec<f64> = window.iter().filter_map(|t| t.total).collect();
    totals.sort_by(f64::total_cmp);
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let p95 = (!totals.is_empty()).then(|| {
        let n = totals.len();
        totals[(n - 1).min((n as f64 * 0.95).floor() as usize)]
    });
    Latency {
        turns: window.len(),
        avg_stt_ms: avg(window.iter().filter_map(|t| t.stt)),
        avg_llm_first_token_ms: avg(window.iter().filter_map(|t| t.llm)),
        avg_tts_first_audio_ms: avg(window.iter().filter_map(|t| t.tts)),
        avg_total_ms: avg(window.iter().filter_map(|t| t.total)),
        p95_total_ms: p95,
    }
}

// ---- Slack ----

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SlackSummary {
    pub total: usize,
    pub sent: usize,
    pub failed: usize,
    pub waiting: usize,
    pub by_origin: Vec<Bucket>,
}

/// The counts above the Slack log: everything, posted, failed, waiting, and who it was posted for.
pub fn slack_summary(rows: &[Map<String, Value>]) -> SlackSummary {
    let mut origins = BTreeMap::new();
    let mut s = SlackSummary::default();
    for v in rows {
        s.total += 1;
        match text(v, "status").as_str() {
            "sent" => s.sent += 1,
            "failed" => s.failed += 1,
            "queued" => s.waiting += 1,
            _ => {}
        }
        let o = text(v, "origin");
        *origins
            .entry(if o.is_empty() { "manual".into() } else { o })
            .or_default() += 1;
    }
    s.by_origin = counted(origins, 0);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    const T0: i64 = 1_786_000_000_000; // 2026-08-06

    #[test]
    fn detects_each_variable_once() {
        assert_eq!(
            detect_variables("Hi {{ name }}, code {{code}}, again {{ name }}"),
            vec!["name", "code"]
        );
        assert!(detect_variables("No placeholders, {{ two words }}").is_empty());
    }

    #[test]
    fn fills_variables() {
        assert_eq!(
            apply_vars("Hi {{name}}!", &vars(&[("name", "Bob")])),
            "Hi Bob!"
        );
        // Dotted names match literally, a `.` is not any character.
        assert_eq!(
            apply_vars(
                "{{t:email.title}} / {{t:emailxtitle}}",
                &vars(&[("t:email.title", "Hello")])
            ),
            "Hello / {{t:emailxtitle}}"
        );
        // A value bringing its own placeholder is filled on the next pass, whatever the order.
        assert_eq!(
            apply_vars(
                "{{footer_note}}",
                &vars(&[("footer_note", "Sent by {{company}}"), ("company", "Acme")])
            ),
            "Sent by Acme"
        );
        // A value naming itself stops after four passes.
        assert_eq!(apply_vars("{{a}}", &vars(&[("a", "{{a}}!")])), "{{a}}!!!!");
        // `$` in a value is text, not a capture group.
        assert_eq!(
            apply_vars("Pay {{amount}}", &vars(&[("amount", "$1 and $0")])),
            "Pay $1 and $0"
        );
        assert_eq!(
            apply_vars("Hi {{unknown}}", &HashMap::new()),
            "Hi {{unknown}}"
        );
    }

    #[test]
    fn wraps_a_document_inside_its_body() {
        let doc = "<html><body style=\"margin:0\"><p>Hi</p></body></html>";
        let (out, wrapped) = compose_fragment(doc, "<header>H</header>", "<footer>F</footer>");
        assert!(wrapped);
        assert_eq!(
            out,
            "<html><body style=\"margin:0\">\n<header>H</header>\n<p>Hi</p>\n<footer>F</footer>\n</body></html>"
        );
        // A piece of HTML gets the header before it and the footer after it.
        assert_eq!(
            compose_fragment("<p>Hi</p>", "<b>H</b>", "<i>F</i>"),
            ("<b>H</b>\n<p>Hi</p>\n<i>F</i>".to_owned(), true)
        );
        // Nothing to add, or a body tag with no end: left as it was.
        assert_eq!(
            compose_fragment("<p>Hi</p>", "  ", ""),
            ("<p>Hi</p>".to_owned(), false)
        );
        assert_eq!(
            compose_fragment("<body><p>Hi</p>", "<b>H</b>", ""),
            ("<body><p>Hi</p>".to_owned(), false)
        );
    }

    #[test]
    fn renders_through_the_fragment_with_the_footer_note() {
        let f = Fragment {
            name: "General".into(),
            header: "<h1>{{company}}</h1>".into(),
            footer: "<small>{{footer_note}}</small>".into(),
            active: true,
        };
        let r = render(
            "<p>Hi {{name}}</p>",
            "Welcome, {{name}}",
            Some(Ok(&f)),
            "You signed up at {{company}}.",
            &vars(&[("name", "Asha"), ("company", "Acme")]),
        );
        assert_eq!(
            r.html,
            "<h1>Acme</h1>\n<p>Hi Asha</p>\n<small>You signed up at Acme.</small>"
        );
        assert_eq!(r.subject, "Welcome, Asha");
        assert_eq!(r.variables, vec!["name", "company", "footer_note"]);
        assert!(r.errors.is_empty() && r.warnings.is_empty() && r.wrapped);

        // No note of its own: the footer reads empty, never a literal {{footer_note}}.
        let bare = render("<p>x</p>", "", Some(Ok(&f)), "", &vars(&[("company", "A")]));
        assert!(bare.html.ends_with("<small></small>"), "{}", bare.html);

        // A switched-off or missing fragment sends bare, and says so.
        let off = Fragment {
            active: false,
            ..f.clone()
        };
        let r = render("<p>x</p>", "", Some(Ok(&off)), "", &HashMap::new());
        assert_eq!(r.html, "<p>x</p>");
        assert!(r.warnings[0].contains("switched off"));
        let r = render("<p>x</p>", "", Some(Err("gone")), "", &HashMap::new());
        assert!(r.warnings[0].contains("\"gone\" is missing"));

        // An empty body stops the send; a variable with no value is a warning.
        let r = render(" ", "Hi {{name}}", None, "", &HashMap::new());
        assert_eq!(r.errors, vec!["No message body"]);
        assert_eq!(r.warnings, vec!["No value for {{name}}"]);
    }

    #[test]
    fn reads_variables_from_an_object_or_its_json() {
        assert_eq!(
            parse_vars(&json!({ "name": "Asha", "n": 3, "ok": true, "x": null })).unwrap(),
            vars(&[("name", "Asha"), ("n", "3"), ("ok", "true"), ("x", "")])
        );
        assert_eq!(
            parse_vars(&json!("{\"name\":\"Asha\"}")).unwrap(),
            vars(&[("name", "Asha")])
        );
        assert!(parse_vars(&json!("")).unwrap().is_empty());
        assert!(parse_vars(&Value::Null).unwrap().is_empty());
        assert!(parse_vars(&json!("{not json")).is_err());
        assert!(parse_vars(&json!([1, 2])).is_err());
    }

    #[test]
    fn samples_fill_the_preview() {
        let list = template_variables(
            r#"[{"key":"name","description":"Who","sample":"Asha"},{"key":"code"}]"#,
        );
        assert_eq!(list.len(), 2);
        assert_eq!(
            sample_vars(&list),
            vars(&[("name", "Asha"), ("code", "{{code}}")])
        );
        assert!(template_variables("broken").is_empty());
    }

    #[test]
    fn a_test_goes_to_one_address() {
        for bad in [
            "a@example.com, b@example.com",
            "a@example.com;b@example.com",
            "   ",
            "asha at example",
        ] {
            assert_eq!(single_email(bad), None, "{bad}");
        }
        assert_eq!(
            single_email(" asha@example.com ").as_deref(),
            Some("asha@example.com")
        );
    }

    #[test]
    fn template_categories_send_as_email_categories() {
        assert_eq!(message_category("utility"), "transactional");
        assert_eq!(message_category(""), "transactional");
        assert_eq!(message_category("marketing"), "marketing");
    }

    #[test]
    fn only_some_categories_can_be_switched_off() {
        assert_eq!(preference_categories().len(), 8);
        assert!(!is_preference_category("internal"));
        assert_eq!(
            optional_categories(),
            vec!["marketing", "service", "notification", "support"]
        );
        for required in ["authentication", "billing", "legal", "transactional"] {
            assert!(is_preference_category(required) && !is_optional_category(required));
        }
    }

    #[test]
    fn keeps_good_refs_and_drops_the_rest() {
        let longest = "x".repeat(80);
        for (raw, kept) in [
            ("campaign:diwali-2026", "campaign:diwali-2026"),
            ("template:welcome", "template:welcome"),
            ("template:pod.reminder_v2", "template:pod.reminder_v2"),
            ("  campaign:abc  ", "campaign:abc"),
        ] {
            assert_eq!(clean_ref(raw), kept);
        }
        let kept = format!("campaign:{longest}");
        assert_eq!(clean_ref(&kept), kept);
        let too_long = format!("campaign:{longest}x");
        for raw in [
            "",
            "   ",
            "campaign:",
            ":welcome",
            "newsletter:abc",
            "Campaign:abc",
            "campaign:a b",
            "campaign:<script>",
            "campaign:abc:def",
            "campaign:abc\ntemplate:welcome",
            too_long.as_str(),
        ] {
            assert_eq!(clean_ref(raw), "", "{raw:?}");
        }
        assert_eq!(
            parse_ref("campaign:diwali"),
            Some(("campaign".into(), "diwali".into()))
        );
        assert_eq!(
            parse_ref("template:pod.reminder"),
            Some(("template".into(), "pod.reminder".into()))
        );
        for r in ["", "campaign:", "newsletter:abc"] {
            assert_eq!(parse_ref(r), None);
        }
    }

    #[test]
    fn clamps_the_windows() {
        assert_eq!(clamp_email_days(Some(5000)), 90);
        assert_eq!(clamp_email_days(None), 7);
        assert_eq!(clamp_email_days(Some(-3)), 7);
        assert_eq!(clamp_preference_days(Some(1000)), 365);
        assert_eq!(clamp_preference_days(Some(0)), 30);
        assert_eq!(clamp_call_days(None), 30);
        assert_eq!(clamp_call_days(Some(0)), 30);
        assert_eq!(clamp_call_days(Some(-5)), 1);
        assert_eq!(clamp_call_days(Some(999)), 366);
    }

    #[test]
    fn whatsapp_preferences_go_by_the_number_however_it_is_written() {
        assert_eq!(phone_digits("+91 98765-43210"), "919876543210");
        assert_eq!(phone_digits("098765 43210"), "9876543210");
        assert_eq!(phone_digits("asha@acme.com"), "");
        let wa = |phone: &str, subscribed: bool, at: i64| Change {
            phone: phone_digits(phone),
            channel: "whatsapp".into(),
            ..change("asha@x.com", "marketing", subscribed, at, "whatsapp")
        };
        let mut changes = vec![wa("98765 43210", false, 10)];
        assert!(blocked(&changes, "whatsapp", "+919876543210", "marketing"));
        assert!(!blocked(&changes, "whatsapp", "+919876543211", "marketing"));
        assert!(!blocked(&changes, "whatsapp", "", "marketing"));
        assert!(!blocked(&changes, "whatsapp", "+919876543210", "billing"));
        assert!(!blocked(&changes, "email", "asha@x.com", "marketing"));
        // SMS to the same number is a choice of its own.
        assert!(!blocked(&changes, "sms", "+919876543210", "marketing"));
        let mut no_sms = wa("98765 43210", false, 10);
        no_sms.channel = "sms".into();
        assert!(blocked(&[no_sms], "sms", "+919876543210", "marketing"));
        assert_eq!(
            opted_out_reason("sms", "marketing"),
            "Opted out of marketing SMS"
        );
        assert_eq!(
            ["sms", "fax", ""].map(preference_channel),
            ["sms", "email", "email"]
        );
        // The latest change wins, whichever way the number was written.
        changes.push(wa("+91 98765 43210", true, 20));
        assert!(!blocked(&changes, "whatsapp", "9876543210", "marketing"));
        assert_eq!(
            opted_out_reason("whatsapp", "marketing"),
            "Opted out of marketing WhatsApp messages"
        );
    }

    fn change(email: &str, category: &str, subscribed: bool, at: i64, origin: &str) -> Change {
        Change {
            email: email.into(),
            phone: String::new(),
            category: category.into(),
            channel: "email".into(),
            subscribed,
            origin: origin.into(),
            at_ms: at,
        }
    }

    #[test]
    fn the_latest_change_decides_who_is_opted_out() {
        let changes = vec![
            change("a@x.com", "marketing", false, T0, "email"),
            change("a@x.com", "marketing", true, T0 + 1000, "app"),
            change("b@x.com", "marketing", false, T0, "email"),
            change("b@x.com", "service", false, T0, "email"),
            change("b@x.com", "notification", false, T0, "email"),
            change("b@x.com", "support", false, T0, "app"),
            change("c@x.com", "service", false, T0 - 40 * DAY_MS, ""),
        ];
        let now = opted_out_now(&changes, "email");
        assert!(!now.contains_key("a@x.com"), "came back");
        assert_eq!(now["b@x.com"].len(), 4);
        assert!(blocked(&changes, "email", "B@x.com ", "marketing"));
        assert!(blocked(&changes, "email", "Bina <b@x.com>", "marketing"));
        assert!(!blocked(&changes, "email", "a@x.com", "marketing"));
        assert!(!blocked(&changes, "whatsapp", "b@x.com", "marketing"));
        assert!(!blocked(&changes, "sms", "b@x.com", "marketing"));
        assert_eq!(
            still_wanted(&changes, "email", "a@x.com; b@x.com,z@x.com", "marketing"),
            Some(vec!["a@x.com".to_owned(), "z@x.com".to_owned()])
        );
        assert_eq!(
            still_wanted(&changes, "email", "b@x.com", "marketing"),
            Some(vec![])
        );
        assert_eq!(
            still_wanted(&changes, "email", "a@x.com", "marketing"),
            None
        );
        assert_eq!(still_wanted(&changes, "email", "", "marketing"), None);
        // Required categories never read a preference.
        let otp = vec![change("d@x.com", "authentication", false, T0, "")];
        assert!(!blocked(&otp, "email", "d@x.com", "authentication"));

        let s = preference_summary(&changes, "email", 30, T0 + DAY_MS);
        assert_eq!(s.range_days, 30);
        assert_eq!((s.people_opted_out, s.people_opted_out_all), (2, 1));
        assert_eq!(
            (s.opt_outs, s.opt_ins),
            (5, 1),
            "c's change is outside the window"
        );
        let marketing = s
            .by_category
            .iter()
            .find(|r| r.category == "marketing")
            .unwrap();
        assert_eq!(
            (
                marketing.opted_out_now,
                marketing.opt_outs,
                marketing.opt_ins
            ),
            (1, 2, 1)
        );
        let service = s
            .by_category
            .iter()
            .find(|r| r.category == "service")
            .unwrap();
        assert_eq!(service.opted_out_now, 2);
        assert_eq!(
            s.by_source,
            vec![
                Bucket {
                    key: "email".into(),
                    count: 4
                },
                Bucket {
                    key: "app".into(),
                    count: 2
                }
            ]
        );
        assert_eq!(s.by_category.len(), 8);
    }

    fn log(to: &str, template: &str, status: &str, error: &str, at: i64) -> LogRow {
        LogRow {
            to: to.into(),
            template: template.into(),
            status: status.into(),
            error: error.into(),
            at_ms: at,
        }
    }

    #[test]
    fn names_and_counts_the_people_of_a_row() {
        assert_eq!(addresses("a@x.com, b@x.com"), vec!["a@x.com", "b@x.com"]);
        assert!(addresses("  ").is_empty());
        assert_eq!(addresses("a@x.com").len(), 1);
    }

    #[test]
    fn folds_reasons_into_groups() {
        assert_eq!(
            reason_bucket("No recipient address"),
            "No recipient address"
        );
        assert_eq!(reason_bucket("No message body"), "No message body");
        assert_eq!(
            reason_bucket("Template \"welcome\" is not active"),
            "Template disabled"
        );
        assert_eq!(
            reason_bucket("Template \"x\" does not exist"),
            "Template missing"
        );
        assert_eq!(reason_bucket("Opted out of marketing email"), "Opted out");
        assert_eq!(
            reason_bucket(
                "No email connection is available to Communications: connect one in Integrations."
            ),
            "No connection"
        );
        assert_eq!(
            reason_bucket("Refused by the mail server: 550"),
            "Mail server refused"
        );
        assert_eq!(reason_bucket("socket hang up"), "Render or transport error");
    }

    #[test]
    fn reports_zeroes_for_an_empty_window() {
        let d = email_dashboard(&[], 30, T0);
        assert_eq!(d.range_days, 30);
        assert_eq!(
            (
                d.attempts,
                d.recipients,
                d.sent,
                d.skipped,
                d.failed,
                d.partially_refused
            ),
            (0, 0, 0, 0, 0, 0)
        );
        assert!(d.not_delivered_reasons.is_empty() && d.not_delivered_templates.is_empty());
        assert!(d.repeat_failures.is_empty());
    }

    #[test]
    fn splits_the_dashboard_totals() {
        let mut rows = vec![
            log("a@x.com, b@x.com", "welcome", "sent", "", T0),
            log("c@x.com", "welcome", "delivered", "Refused for d@x.com", T0),
            log("e@x.com", "", "read", "", T0),
            log(
                "bounces@x.com",
                "welcome",
                "failed",
                "No message body",
                T0 - 3000,
            ),
            log(
                "bounces@x.com",
                "reset",
                "failed",
                "Template \"reset\" is not active",
                T0 - 2000,
            ),
            log(
                "bounces@x.com, f@x.com",
                "",
                "failed",
                "socket hang up",
                T0 - 1000,
            ),
            log(
                "g@x.com",
                "promo",
                "skipped",
                "Opted out of marketing email",
                T0,
            ),
            log("h@x.com", "welcome", "queued", "", T0),
            log("i@x.com", "welcome", "draft", "", T0),
            log("old@x.com", "welcome", "failed", "x", T0 - 8 * DAY_MS),
        ];
        rows.push(log(
            "f@x.com",
            "welcome",
            "failed",
            "Template \"welcome\" does not exist",
            T0 - 500,
        ));
        let d = email_dashboard(&rows, 7, T0 + 1);
        assert_eq!(
            d.attempts, 8,
            "drafts, the queue and last week are not counted"
        );
        assert_eq!(d.recipients, 10);
        assert_eq!((d.sent, d.skipped, d.failed), (3, 1, 4));
        assert_eq!(d.partially_refused, 1);
        assert_eq!(
            d.not_delivered_templates,
            vec![
                Bucket {
                    key: "welcome".into(),
                    count: 2
                },
                Bucket {
                    key: String::new(),
                    count: 1
                },
                Bucket {
                    key: "promo".into(),
                    count: 1
                },
                Bucket {
                    key: "reset".into(),
                    count: 1
                },
            ]
        );
        assert_eq!(d.not_delivered_reasons.len(), 5);
        assert_eq!(
            d.repeat_failures,
            vec![
                FailingAddress {
                    address: "bounces@x.com".into(),
                    failures: 3,
                    last_reason: "socket hang up".into(),
                    last_failed_at: Some(iso(T0 - 1000)),
                },
                FailingAddress {
                    address: "f@x.com".into(),
                    failures: 2,
                    last_reason: "Template \"welcome\" does not exist".into(),
                    last_failed_at: Some(iso(T0 - 500)),
                },
            ]
        );
    }

    #[test]
    fn counts_template_use_without_a_window() {
        let sent_at = T0;
        let mut rows: Vec<LogRow> = (0..128)
            .map(|i| {
                log(
                    "a@x.com",
                    "pod-backout-spot-filled",
                    "sent",
                    "",
                    sent_at - i,
                )
            })
            .collect();
        rows.extend(
            (0..2).map(|_| log("a@x.com", "pod-backout-spot-filled", "skipped", "", T0 - 10)),
        );
        rows.extend((0..3).map(|_| {
            log(
                "a@x.com",
                "pod-backout-spot-filled",
                "failed",
                "",
                T0 + 5000,
            )
        }));
        rows.extend((0..40).map(|_| log("a@x.com", "broken", "failed", "", T0 - 400 * DAY_MS)));
        rows.push(log("a@x.com", "", "sent", "", T0));
        rows.push(log("a@x.com", "drafty", "draft", "", T0));
        let usage = template_usage(&rows);
        assert_eq!(
            usage.len(),
            2,
            "raw sends and never-attempted templates are left out"
        );
        assert_eq!(
            usage[1],
            TemplateUsage {
                slug: "pod-backout-spot-filled".into(),
                sent: 128,
                skipped: 2,
                failed: 3,
                total: 133,
                last_sent_at: Some(iso(sent_at)),
                last_attempt_at: Some(iso(T0 + 5000)),
            }
        );
        assert_eq!(usage[0].slug, "broken");
        assert_eq!(usage[0].last_sent_at, None);
        assert_eq!(usage[0].last_attempt_at, Some(iso(T0 - 400 * DAY_MS)));
    }

    #[test]
    fn checks_the_otp_window() {
        assert!(check_window("2026-12-01", "2026-12-05", "2026-12-12", 5).is_ok());
        assert!(check_window("2026-12-01", "2026-12-06", "2026-12-12", 5).is_ok());
        let wide = check_window("2026-12-01", "2026-12-07", "2026-12-12", 5).unwrap_err();
        assert_eq!(wide["start"], "Choose a window of at most 5 days");
        let order = check_window("2026-12-05", "2026-12-01", "2026-12-12", 5).unwrap_err();
        assert_eq!(
            order["start"],
            "The first day must be on or before the last"
        );
        let future = check_window("2026-12-10", "2026-12-13", "2026-12-12", 5).unwrap_err();
        assert_eq!(future["end"], "The last day cannot be in the future");
        let missing = check_window("", "nope", "2026-12-12", 5).unwrap_err();
        assert_eq!(missing.len(), 2);
    }

    #[test]
    fn otp_analytics_by_day_with_a_total() {
        let row =
            |day: &str, verified: bool, token: bool, retries: f64, sms: f64, wa: f64| OtpRow {
                day: day.into(),
                verified,
                token_verified: token,
                failed: !verified && retries > 1.0,
                expired: !verified && retries < 2.0,
                retries,
                sms,
                whatsapp: wa,
                email: 0.0,
                voice: 0.0,
                own: false,
            };
        let rows = vec![
            row("2026-12-10", true, true, 0.0, 1.0, 0.0),
            row("2026-12-10", false, false, 2.0, 2.0, 1.0),
            row("2026-12-12", true, false, 1.0, 1.0, 1.0),
            row("2026-11-30", true, true, 0.0, 1.0, 0.0),
        ];
        let a = otp_analytics(&rows, "2026-12-10", "2026-12-12");
        assert_eq!(
            a.days.iter().map(|d| d.date.as_str()).collect::<Vec<_>>(),
            vec!["2026-12-12", "2026-12-11", "2026-12-10"]
        );
        assert_eq!(a.days[1].total, 0);
        assert_eq!(
            (a.days[2].total, a.days[2].verified, a.days[2].retries),
            (2, 1, 2.0)
        );
        assert_eq!(
            (
                a.total.total,
                a.total.verified,
                a.total.token_verified,
                a.total.sms,
                a.total.whatsapp
            ),
            (3, 2, 1, 4.0, 2.0)
        );
        assert_eq!((a.total.failed, a.total.expired), (1, 0));
        assert_eq!(a.verify_rate, Some(67));
        assert_eq!(
            otp_analytics(&[], "2026-12-10", "2026-12-10").verify_rate,
            None
        );
        let v = json!({ "requestedAt": "2026-12-10T05:00:00Z", "verified": true, "retries": 2, "smsCount": 1 });
        let r = OtpRow::from_values(v.as_object().unwrap(), "2026-12-11T00:00:00Z");
        assert_eq!(
            (r.day.as_str(), r.verified, r.retries, r.sms),
            ("2026-12-10", true, 2.0, 1.0)
        );
        let r = OtpRow::from_values(&Map::new(), "2026-12-11T00:00:00Z");
        assert_eq!(
            (r.day.as_str(), r.failed, r.expired),
            ("2026-12-11", false, false)
        );
        let late = json!({ "status": "expired" });
        assert!(OtpRow::from_values(late.as_object().unwrap(), "").expired);
    }

    fn call(provider: &str, status: &str, mode: &str, duration: f64, cost: Option<f64>) -> CallRow {
        CallRow {
            provider: provider.into(),
            status: status.into(),
            mode: mode.into(),
            duration,
            cost,
            currency: "INR".into(),
            at_ms: T0,
        }
    }

    #[test]
    fn call_stats_by_carrier() {
        let rows = vec![
            call("Vobiz", "completed", "portal", 60.0, Some(1.5)),
            call("Vobiz", "completed", "ai", 120.0, Some(3.0)),
            call("Vobiz", "completed", "portal", 30.0, None),
            call("Vobiz", "no-answer", "portal", 0.0, Some(0.0)),
            call("Vobiz", "busy", "portal", 0.0, None),
            call("Twilio", "failed", "portal", 0.0, None),
            call("Twilio", "completed", "device", 300.0, Some(9.0)),
            CallRow {
                at_ms: T0 - 40 * DAY_MS,
                ..call("Twilio", "completed", "portal", 10.0, Some(1.0))
            },
        ];
        let stats = provider_stats(&rows, T0 - 30 * DAY_MS);
        assert_eq!(stats.len(), 2);
        let v = &stats[0];
        assert_eq!(v.provider, "Vobiz");
        assert_eq!((v.calls, v.answered, v.failed, v.ai_calls), (5, 3, 2, 1));
        assert!((v.talk_seconds - 210.0).abs() < 1e-9);
        assert!((v.cost - 4.5).abs() < 1e-9);
        assert_eq!(v.costed_calls, 3);
        assert_eq!(
            v.avg_cost_per_call,
            Some(2.25),
            "over the two answered calls with a price"
        );
        assert_eq!(v.currency, "INR");
        let t = &stats[1];
        assert_eq!(
            (t.calls, t.answered, t.failed),
            (1, 0, 1),
            "device calls are not the carrier's"
        );
        assert_eq!(t.avg_cost_per_call, None);
    }

    #[test]
    fn ai_latency_with_a_95th_percentile() {
        let turns: Vec<Turn> = (1..=20)
            .map(|i| Turn {
                stt: Some(100.0),
                llm: if i % 2 == 0 { Some(300.0) } else { None },
                tts: None,
                total: Some(f64::from(i) * 100.0),
                at_ms: T0,
            })
            .collect();
        let l = latency_stats(&turns, T0 - 1);
        assert_eq!(l.turns, 20);
        assert_eq!(l.avg_stt_ms, Some(100.0));
        assert_eq!(l.avg_llm_first_token_ms, Some(300.0));
        assert_eq!(l.avg_tts_first_audio_ms, None);
        assert_eq!(l.avg_total_ms, Some(1050.0));
        // min(19, floor(20 × 0.95) = 19) → the 20th value.
        assert_eq!(l.p95_total_ms, Some(2000.0));
        let few = latency_stats(&turns[..3], T0 - 1);
        assert_eq!(few.p95_total_ms, Some(300.0), "min(2, floor(2.85) = 2)");
        let none = latency_stats(&[], T0);
        assert_eq!((none.turns, none.p95_total_ms), (0, None));
    }

    #[test]
    fn slack_counts() {
        let rows: Vec<Map<String, Value>> = [
            json!({ "status": "sent", "origin": "support" }),
            json!({ "status": "sent", "origin": "finance" }),
            json!({ "status": "failed", "origin": "support" }),
            json!({ "status": "queued" }),
            json!({ "status": "draft", "origin": "manual" }),
        ]
        .into_iter()
        .map(|v| v.as_object().unwrap().clone())
        .collect();
        let s = slack_summary(&rows);
        assert_eq!((s.total, s.sent, s.failed, s.waiting), (5, 2, 1, 1));
        assert_eq!(
            s.by_origin,
            vec![
                Bucket {
                    key: "manual".into(),
                    count: 2
                },
                Bucket {
                    key: "support".into(),
                    count: 2
                },
                Bucket {
                    key: "finance".into(),
                    count: 1
                },
            ]
        );
    }

    #[test]
    fn reads_instants() {
        assert_eq!(millis("2026-08-01T09:30:00.000Z"), Some(1_785_576_600_000));
        assert_eq!(millis(&iso(1_785_576_600_000)), Some(1_785_576_600_000));
        assert!(iso(1_785_576_600_000).starts_with("2026-08-01T09:30:00"));
        assert_eq!(millis("nope"), None);
    }
}
