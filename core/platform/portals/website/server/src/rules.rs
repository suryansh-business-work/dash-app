//! The Website portal's rules, free of I/O: where a job stands, what a job post and the careers settings must hold,
//! who may apply, application counts, addresses (slugs, paths, navigation links), and composing a page from its
//! components and the site's design tokens. Routes call these; the unit tests below pin them.

use mongodb::bson::DateTime;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

pub type Errors = BTreeMap<String, String>;

// ---- Values ----

/// A trimmed, non-empty string value.
pub fn text(values: &Map<String, Value>, key: &str) -> Option<String> {
    values
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn flag(values: &Map<String, Value>, key: &str) -> bool {
    values.get(key).and_then(Value::as_bool) == Some(true)
}

pub fn number(values: &Map<String, Value>, key: &str) -> Option<f64> {
    values.get(key).and_then(Value::as_f64)
}

pub fn same_email(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Milliseconds since the epoch of an RFC 3339 instant.
pub fn instant(s: &str) -> Option<i64> {
    DateTime::parse_rfc3339_str(s.trim())
        .ok()
        .map(DateTime::timestamp_millis)
}

pub fn now_millis() -> i64 {
    DateTime::now().timestamp_millis()
}

pub fn now_rfc3339() -> String {
    DateTime::now().try_to_rfc3339_string().unwrap_or_default()
}

/// `millis` as an RFC 3339 instant.
pub fn rfc3339(millis: i64) -> String {
    DateTime::from_millis(millis)
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "2026-12-19" or a full time → "19 Dec 2026"; anything else stays as it is.
pub fn long_day(s: &str) -> String {
    let mut parts = s.get(..10).unwrap_or_default().splitn(3, '-');
    let mut next = || parts.next().and_then(|p| p.parse::<usize>().ok());
    match (next(), next(), next()) {
        (Some(y), Some(m @ 1..=12), Some(d)) => format!("{d} {} {y}", MONTHS[m - 1]),
        _ => s.to_owned(),
    }
}

// ---- Addresses ----

/// "Senior Engineer (Remote)!" → "senior-engineer-remote": lowercase words joined by hyphens, at most 180 characters.
pub fn slugify(value: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in value.trim().to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out.chars()
        .take(180)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

static PATH: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^/(?:[a-z0-9]+(?:[-/][a-z0-9]+)*)?$").expect("path pattern")
});
static TOKEN: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^--[a-z0-9-]{1,60}$").expect("token pattern"));
static FONT_FAMILY: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9][A-Za-z0-9 -]{0,79}$").expect("font pattern"));
static FRAGMENT_TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"<cms-fragment data-key="([a-z0-9-]+)"></cms-fragment>"#)
        .expect("fragment tag")
});

/// `/`, `/about`, `/safety/tools`: lowercase, no trailing slash.
pub fn is_site_path(s: &str) -> bool {
    PATH.is_match(s)
}

/// `/careers/post` draws every job, so no job may take the slug `post`.
pub const RESERVED_JOB_SLUGS: &[&str] = &["post"];

/// The error pages a site designs as ordinary pages: not found, something broke, down for maintenance.
pub const ERROR_CODES: [u16; 3] = [404, 500, 503];

pub fn error_code_of(path: &str) -> Option<u16> {
    ERROR_CODES.into_iter().find(|c| path == format!("/{c}"))
}

/// A navigation link: an http(s) link, a path on the site, mailto or tel.
pub fn is_nav_url(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return false;
    }
    if s.starts_with('/') {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("mailto:") || lower.starts_with("tel:") {
        return s.len() > lower.find(':').unwrap_or(0) + 1;
    }
    is_web_link(s)
}

/// An http or https address with a host.
pub fn is_web_link(s: &str) -> bool {
    url::Url::parse(s).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
}

/// Blank, an https link, or a path on the site itself (never `//host`, which loads from anywhere).
pub fn is_https_or_site_path(s: &str) -> bool {
    s.is_empty()
        || (s.starts_with('/') && !s.starts_with("//"))
        || url::Url::parse(s).is_ok_and(|u| u.scheme() == "https")
}

/// A file this portal serves itself (`/media/…`), also on a local server without https.
pub fn is_own_file(s: &str) -> bool {
    let own = format!("{}/media/", portal_engine::config::portal_url("website"));
    s.strip_prefix(&own).is_some_and(|rest| {
        rest.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/-_.".contains(c))
    })
}

pub fn is_json_or_blank(s: &str) -> bool {
    s.trim().is_empty() || serde_json::from_str::<Value>(s).is_ok()
}

fn is_email(s: &str) -> bool {
    let Some((user, domain)) = s.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !s.chars().any(char::is_whitespace)
        && !domain.contains('@')
}

/// The collections a site can publish: its value, the field with its address and the address it has until set.
pub const COLLECTIONS: [(&str, &str, &str); 6] = [
    ("blog", "blogPath", "/blog"),
    ("careers", "careersPath", "/careers"),
    ("newsletter", "newsletterPath", "/newsletter"),
    ("case-studies", "caseStudiesPath", "/case-studies"),
    ("newsroom", "newsroomPath", "/newsroom"),
    ("products", "productsPath", "/products"),
];

/// Does the site publish `collection`?
pub fn publishes(site: &Map<String, Value>, collection: &str) -> bool {
    site.get("collections")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|c| c.as_str() == Some(collection)))
}

/// What is wrong with the addresses of the site's collections: each has its own, and none is the home page.
pub fn collection_paths(site: &Map<String, Value>) -> Errors {
    let mut e = Errors::new();
    let mut seen = HashSet::new();
    for (collection, field, default) in COLLECTIONS {
        if !publishes(site, collection) {
            continue;
        }
        let path = text(site, field).unwrap_or_else(|| default.to_owned());
        if path == "/" {
            e.insert(field.into(), "The home page is at /. Use a path.".into());
        } else if !seen.insert(path) {
            e.insert(
                field.into(),
                "Another collection already uses this path.".into(),
            );
        }
    }
    e
}

static DOMAIN: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z][a-z0-9-]{0,61}[a-z0-9]$")
        .expect("domain pattern")
});

/// "https://WWW.Example.com/about" → "www.example.com".
pub fn clean_domain(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    s.split('/').next().unwrap_or_default().to_owned()
}

pub fn is_domain(s: &str) -> bool {
    s.len() <= 253 && DOMAIN.is_match(s)
}

static OPEN_TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?s)<[a-zA-Z/!](?:[^>"']|"[^"]*"|'[^']*')*>?"#).expect("tag pattern")
});
static BAD_TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)<\s*/?\s*(?:script|iframe|frame|object|embed|applet|form|style|link|meta|base|svg|math)\b",
    )
    .expect("bad tag pattern")
});
static QUOTED: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r#"(?s)"[^"]*"|'[^']*'"#).expect("quoted pattern"));
static HANDLER: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)[\s/]on[a-z]+\s*=").expect("handler pattern"));
static SCRIPT_URL: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)(?:javascript|vbscript)\s*:|data\s*:\s*text|&#").expect("url pattern")
});

/// Does rich text hold anything that could run or load a frame? The editor never writes it; an API caller might.
pub fn is_active_html(html: &str) -> bool {
    BAD_TAG.is_match(html)
        || OPEN_TAG.find_iter(html).any(|t| {
            SCRIPT_URL.is_match(t.as_str())
                || HANDLER.is_match(&QUOTED.replace_all(t.as_str(), "\"\" "))
        })
}

/// Rich text for a page: as it is when nothing in it can run, and only its words otherwise.
pub fn calm_html(html: &str) -> String {
    if is_active_html(html) {
        body_html(&OPEN_TAG.replace_all(html, " ").replace('<', " "))
    } else {
        html.to_owned()
    }
}

/// Does a design bring something that runs? The designer's own blocks never do; HTML typed into it may.
pub fn is_active_design(html: &str, blocks: &str) -> bool {
    // The designer writes an apostrophe in a text as `&#39;`, which is no hidden letter of a script's address.
    let active = |html: &str| is_active_html(&html.replace("&#39;", ""));
    fn typed(v: &Value, found: &mut Vec<String>) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| typed(x, found)),
            Value::Object(o) => {
                for (k, x) in o {
                    match x {
                        Value::String(s) if k == "html" => found.push(s.clone()),
                        x => typed(x, found),
                    }
                }
            }
            _ => {}
        }
    }
    let mut own = vec![html.to_owned()];
    if let Ok(v) = serde_json::from_str(blocks) {
        typed(&v, &mut own);
    }
    own.iter().any(|h| active(h))
}

/// Text written before the editor, or through an API, as HTML: paragraphs and line breaks. HTML stays as it is.
pub fn body_html(body: &str) -> String {
    if OPEN_TAG.is_match(body) {
        return body.to_owned();
    }
    body.replace("\r\n", "\n")
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            format!(
                "<p>{}</p>",
                portal_engine::mail::escape(p).replace('\n', "<br>")
            )
        })
        .collect()
}

/// The keys of the components placed in `html`.
pub fn components_in(html: &str) -> std::collections::BTreeSet<String> {
    FRAGMENT_TAG
        .captures_iter(html)
        .map(|c| c[1].to_owned())
        .collect()
}

/// `+919876543210`: digits with an optional + prefix, 6 to 15 of them.
pub fn is_plain_phone(s: &str) -> bool {
    let digits = s.strip_prefix('+').unwrap_or(s);
    (6..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

// ---- Careers ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Draft,
    Open,
    Closed,
    Expired,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Expired => "expired",
        }
    }
}

/// One rule for where a role stands, used by the portal, the site and apply: a draft, then closed by hand, then
/// expired once its apply-by moment has come, else open.
pub fn job_status(published: bool, closed: bool, apply_by: Option<i64>, now: i64) -> JobStatus {
    if !published {
        return JobStatus::Draft;
    }
    if closed {
        return JobStatus::Closed;
    }
    match apply_by {
        Some(at) if at <= now => JobStatus::Expired,
        _ => JobStatus::Open,
    }
}

/// [`job_status`] of a job record's values.
pub fn status_of(values: &Map<String, Value>, now: i64) -> JobStatus {
    job_status(
        flag(values, "published"),
        flag(values, "applicationsClosed"),
        text(values, "applyBy").and_then(|s| instant(&s)),
        now,
    )
}

/// Careers settings, or their defaults until somebody saves.
#[derive(Debug, Clone, PartialEq)]
pub struct CareerSettings {
    pub hr_email: String,
    pub hr_name: String,
    pub hr_phone: String,
    pub country_code: String,
    pub default_expiry_days: i64,
    pub show_closed_jobs: bool,
    pub show_applicant_count: bool,
    pub require_phone: bool,
    pub require_resume: bool,
    pub notify_hr: bool,
    pub confirm_applicants: bool,
}

impl Default for CareerSettings {
    fn default() -> Self {
        Self {
            hr_email: String::new(),
            hr_name: String::new(),
            hr_phone: String::new(),
            country_code: "IN".into(),
            default_expiry_days: 30,
            show_closed_jobs: false,
            show_applicant_count: false,
            require_phone: false,
            require_resume: false,
            notify_hr: true,
            confirm_applicants: true,
        }
    }
}

impl CareerSettings {
    /// A saved settings record's values; whatever it leaves out keeps the default.
    pub fn from_values(values: Option<&Map<String, Value>>) -> Self {
        let d = Self::default();
        let Some(v) = values else { return d };
        let bool_or =
            |key: &str, fallback: bool| v.get(key).and_then(Value::as_bool).unwrap_or(fallback);
        Self {
            hr_email: text(v, "hrEmail").unwrap_or(d.hr_email),
            hr_name: text(v, "hrName").unwrap_or(d.hr_name),
            hr_phone: text(v, "hrPhone").unwrap_or(d.hr_phone),
            country_code: text(v, "countryCode").unwrap_or(d.country_code),
            #[allow(clippy::cast_possible_truncation)]
            default_expiry_days: number(v, "defaultExpiryDays")
                .map_or(d.default_expiry_days, |n| n as i64),
            show_closed_jobs: bool_or("showClosedJobs", d.show_closed_jobs),
            show_applicant_count: bool_or("showApplicantCount", d.show_applicant_count),
            require_phone: bool_or("requirePhone", d.require_phone),
            require_resume: bool_or("requireResume", d.require_resume),
            notify_hr: bool_or("notifyHr", d.notify_hr),
            confirm_applicants: bool_or("confirmApplicants", d.confirm_applicants),
        }
    }

    pub fn json(&self) -> Value {
        serde_json::json!({
            "hrEmail": self.hr_email, "hrName": self.hr_name, "hrPhone": self.hr_phone,
            "countryCode": self.country_code, "defaultExpiryDays": self.default_expiry_days,
            "showClosedJobs": self.show_closed_jobs, "showApplicantCount": self.show_applicant_count,
            "requirePhone": self.require_phone, "requireResume": self.require_resume, "notifyHr": self.notify_hr,
            "confirmApplicants": self.confirm_applicants,
        })
    }
}

/// The limits a job post keeps (longer text than a longtext field holds is refused by the engine anyway).
pub mod limits {
    pub const TITLE: usize = 160;
    pub const SLUG: usize = 180;
    pub const DEPARTMENT: usize = 80;
    pub const SUMMARY: usize = 500;
    pub const DESCRIPTION: usize = 10_000;
    pub const LOCATION: usize = 120;
    pub const EDUCATION: usize = 160;
    pub const EMAIL: usize = 254;
    pub const SEO_TITLE: usize = 70;
    pub const SEO_DESCRIPTION: usize = 170;
    pub const EXPERIENCE: f64 = 60.0;
    pub const OPENINGS: f64 = 10_000.0;
    pub const SALARY: f64 = 1_000_000_000.0;
    pub const LINES: usize = 30;
    pub const LINE_LENGTH: usize = 300;
    pub const HR_NAME: usize = 120;
    pub const EXPIRY_DAYS: f64 = 365.0;
}

/// The bullet lists a job page prints, one item per line.
pub const JOB_LISTS: [&str; 5] = [
    "responsibilities",
    "requirements",
    "niceToHave",
    "skills",
    "benefits",
];

pub fn lines_of(s: &str) -> Vec<String> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

fn too_long(errors: &mut Errors, values: &Map<String, Value>, key: &str, max: usize) {
    if text(values, key).is_some_and(|s| s.chars().count() > max) {
        errors
            .entry(key.into())
            .or_insert(format!("Use {max} characters or fewer"));
    }
}

fn required(errors: &mut Errors, values: &Map<String, Value>, key: &str, label: &str, max: usize) {
    if text(values, key).is_none() {
        errors.insert(key.into(), format!("{label} is required"));
    } else {
        too_long(errors, values, key, max);
    }
}

/// A whole number from 0 to `max`, or nothing.
fn whole(errors: &mut Errors, values: &Map<String, Value>, key: &str, max: f64) {
    match values.get(key) {
        None | Some(Value::Null) => {}
        Some(v) => match v.as_f64() {
            Some(n) if n.fract() == 0.0 && n >= 0.0 && n <= max => {}
            Some(n) if n.fract() == 0.0 && n > max => {
                errors.insert(key.into(), format!("Must be at most {max}"));
            }
            _ => {
                errors.insert(key.into(), "Enter a whole number".into());
            }
        },
    }
}

/// Both ends given in the right order, or one left open.
fn in_order(values: &Map<String, Value>, low: &str, high: &str) -> bool {
    match (number(values, low), number(values, high)) {
        (Some(l), Some(h)) => l <= h,
        _ => true,
    }
}

/// A job post's values as the careers editor sends them: every rule of the job post form. The errors are by field.
pub fn check_job(values: &Map<String, Value>) -> Result<(), Errors> {
    use limits as l;
    let mut e = Errors::new();
    required(&mut e, values, "title", "Job title", l::TITLE);
    too_long(&mut e, values, "slug", l::SLUG);
    required(&mut e, values, "department", "Department", l::DEPARTMENT);
    required(&mut e, values, "summary", "Summary", l::SUMMARY);
    required(&mut e, values, "description", "Description", l::DESCRIPTION);
    if text(values, "employmentType").is_none() {
        e.insert(
            "employmentType".into(),
            "Employment type is required".into(),
        );
    }
    if text(values, "workMode").is_none() {
        e.insert("workMode".into(), "Work mode is required".into());
    }
    required(&mut e, values, "location", "Location", l::LOCATION);
    whole(&mut e, values, "experienceMin", l::EXPERIENCE);
    whole(&mut e, values, "experienceMax", l::EXPERIENCE);
    too_long(&mut e, values, "education", l::EDUCATION);
    whole(&mut e, values, "openings", l::OPENINGS);
    whole(&mut e, values, "salaryMin", l::SALARY);
    whole(&mut e, values, "salaryMax", l::SALARY);
    whole(&mut e, values, "sortOrder", f64::from(u32::MAX));
    if let Some(c) = text(values, "salaryCurrency")
        && !(c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
    {
        e.insert(
            "salaryCurrency".into(),
            "Currency is a three-letter code".into(),
        );
    }
    for key in JOB_LISTS {
        let lines = text(values, key).map(|s| lines_of(&s)).unwrap_or_default();
        if lines.len() > l::LINES {
            e.insert(key.into(), format!("At most {} lines", l::LINES));
        } else if lines.iter().any(|x| x.chars().count() > l::LINE_LENGTH) {
            e.insert(
                key.into(),
                format!("Each line can have at most {} characters", l::LINE_LENGTH),
            );
        }
    }
    if let Some(email) = text(values, "hrEmail")
        && (email.len() > l::EMAIL || !is_email(&email))
    {
        e.insert("hrEmail".into(), "Enter a valid HR email".into());
    }
    if text(values, "hrPhone").is_some_and(|p| !is_plain_phone(&p)) {
        e.insert(
            "hrPhone".into(),
            "HR contact must be digits with optional + prefix".into(),
        );
    }
    too_long(&mut e, values, "seoTitle", l::SEO_TITLE);
    too_long(&mut e, values, "seoDescription", l::SEO_DESCRIPTION);
    if !in_order(values, "experienceMin", "experienceMax") {
        e.entry("experienceMax".into())
            .or_insert("Maximum experience cannot be below the minimum".into());
    }
    if !in_order(values, "salaryMin", "salaryMax") {
        e.entry("salaryMax".into())
            .or_insert("Maximum salary cannot be below the minimum".into());
    }
    if flag(values, "showSalary")
        && number(values, "salaryMin").is_none()
        && number(values, "salaryMax").is_none()
    {
        e.entry("salaryMin".into())
            .or_insert("Add a salary figure or hide the salary".into());
    }
    if e.is_empty() { Ok(()) } else { Err(e) }
}

/// The address a job is saved at: the one asked for, else the one it has (it has been shared and indexed), else
/// one made from the title. `None` when that is empty or reserved.
pub fn job_slug(asked: Option<&str>, current: Option<&str>, title: &str) -> Option<String> {
    let source = asked
        .filter(|s| !s.trim().is_empty())
        .or(current.filter(|s| !s.trim().is_empty()))
        .unwrap_or(title);
    let slug = slugify(source);
    (!slug.is_empty() && !RESERVED_JOB_SLUGS.contains(&slug.as_str())).then_some(slug)
}

/// Careers settings as the settings form sends them.
pub fn check_settings(values: &Map<String, Value>) -> Result<(), Errors> {
    let mut e = Errors::new();
    match text(values, "hrEmail") {
        None => {
            e.insert("hrEmail".into(), "HR email is required".into());
        }
        Some(m) if m.len() > limits::EMAIL || !is_email(&m) => {
            e.insert("hrEmail".into(), "Enter a valid HR email".into());
        }
        Some(_) => {}
    }
    too_long(&mut e, values, "hrName", limits::HR_NAME);
    if text(values, "hrPhone").is_some_and(|p| !is_plain_phone(&p)) {
        e.insert(
            "hrPhone".into(),
            "HR contact must be digits with optional + prefix".into(),
        );
    }
    if text(values, "countryCode")
        .is_some_and(|c| !(c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase())))
    {
        e.insert(
            "countryCode".into(),
            "Country code is two letters, like IN".into(),
        );
    }
    match values.get("defaultExpiryDays").and_then(Value::as_f64) {
        Some(n) if n.fract() != 0.0 || n < 0.0 => {
            e.insert("defaultExpiryDays".into(), "Enter a whole number".into());
        }
        Some(n) if n > limits::EXPIRY_DAYS => {
            e.insert("defaultExpiryDays".into(), "At most 365 days".into());
        }
        _ => {}
    }
    if e.is_empty() { Ok(()) } else { Err(e) }
}

/// What someone sends to apply.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ApplicationInput {
    pub name: String,
    pub email: String,
    pub phone: String,
    pub resume_url: String,
    pub portfolio_url: String,
    pub cover_note: String,
    /// In their own words: "4 years", "One month", "12 lakh a year".
    pub experience: String,
    pub notice_period: String,
    pub expected_pay: String,
    /// An upload's token (`uploads.rs`) instead of a link.
    pub resume_file: String,
}

impl ApplicationInput {
    /// Trimmed, the email lowercased.
    pub fn clean(&self) -> Self {
        Self {
            name: crate::settings::one_line(&self.name),
            email: self.email.trim().to_lowercase(),
            phone: self.phone.trim().to_owned(),
            resume_url: self.resume_url.trim().to_owned(),
            portfolio_url: self.portfolio_url.trim().to_owned(),
            cover_note: self.cover_note.trim().to_owned(),
            experience: crate::settings::one_line(&self.experience),
            notice_period: crate::settings::one_line(&self.notice_period),
            expected_pay: crate::settings::one_line(&self.expected_pay),
            resume_file: self.resume_file.trim().to_owned(),
        }
    }
}

/// The application form's own rules (on cleaned input).
pub fn check_application(a: &ApplicationInput) -> Result<(), Errors> {
    let mut e = Errors::new();
    if a.name.is_empty() {
        e.insert("name".into(), "Name is required".into());
    } else if a.name.chars().count() < 2 || a.name.chars().count() > 120 {
        e.insert("name".into(), "Name is 2 to 120 characters".into());
    }
    if a.email.is_empty() {
        e.insert("email".into(), "Email is required".into());
    } else if a.email.len() > 254 || !is_email(&a.email) {
        e.insert("email".into(), "Enter a valid email".into());
    }
    if !a.phone.is_empty() && !is_plain_phone(&a.phone) {
        e.insert(
            "phone".into(),
            "Phone must be digits with optional + prefix".into(),
        );
    }
    for (key, value) in [
        ("resumeUrl", &a.resume_url),
        ("portfolioUrl", &a.portfolio_url),
    ] {
        if !value.is_empty() && (value.len() > 1000 || !is_web_link(value)) {
            e.insert(key.into(), "Must be an http(s) link".into());
        }
    }
    for (key, value) in [
        ("experience", &a.experience),
        ("noticePeriod", &a.notice_period),
        ("expectedPay", &a.expected_pay),
    ] {
        if value.chars().count() > 120 {
            e.insert(key.into(), "Use 120 characters or fewer".into());
        }
    }
    if a.cover_note.chars().count() > 4000 {
        e.insert("coverNote".into(), "Use 4000 characters or fewer".into());
    }
    if e.is_empty() { Ok(()) } else { Err(e) }
}

/// May this job be applied for with this input? The job must be open; the settings may ask for a phone and a resume.
pub fn can_apply(
    status: JobStatus,
    settings: &CareerSettings,
    a: &ApplicationInput,
) -> Result<(), String> {
    if status != JobStatus::Open {
        return Err("Applications for this role are closed.".into());
    }
    if settings.require_phone && a.phone.is_empty() {
        return Err("A phone number is required for this role.".into());
    }
    if settings.require_resume && a.resume_url.is_empty() && a.resume_file.is_empty() {
        return Err("A resume is required for this role.".into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationCounts {
    pub applications: usize,
    pub applicants: usize,
    pub new_applications: usize,
}

/// Applications, distinct applicants (by email, any letter case) and unread ones, per job id.
pub fn application_counts<'a>(
    applications: impl IntoIterator<Item = &'a Map<String, Value>>,
) -> HashMap<String, ApplicationCounts> {
    let mut emails: HashMap<String, HashSet<String>> = HashMap::new();
    let mut out: HashMap<String, ApplicationCounts> = HashMap::new();
    for a in applications {
        let Some(job) = text(a, "job") else { continue };
        let c = out.entry(job.clone()).or_default();
        c.applications += 1;
        if text(a, "status").as_deref() == Some("new") {
            c.new_applications += 1;
        }
        if let Some(email) = text(a, "email") {
            emails.entry(job).or_default().insert(email.to_lowercase());
        }
    }
    for (job, set) in emails {
        if let Some(c) = out.get_mut(&job) {
            c.applicants = set.len();
        }
    }
    out
}

/// A job's values as the public site may read them: salary figures only when `showSalary` is on, the HR contact
/// falling back to the settings.
pub fn public_job(
    id: &str,
    values: &Map<String, Value>,
    settings: &CareerSettings,
    applicants: Option<usize>,
    now: i64,
) -> Value {
    let mut out = values.clone();
    if !flag(values, "showSalary") {
        out.remove("salaryMin");
        out.remove("salaryMax");
    }
    for key in JOB_LISTS {
        out.insert(
            key.into(),
            Value::from(text(values, key).map(|s| lines_of(&s)).unwrap_or_default()),
        );
    }
    out.insert(
        "hrEmail".into(),
        Value::from(text(values, "hrEmail").unwrap_or_else(|| settings.hr_email.clone())),
    );
    out.insert(
        "hrPhone".into(),
        Value::from(text(values, "hrPhone").unwrap_or_else(|| settings.hr_phone.clone())),
    );
    out.insert("hrName".into(), Value::from(settings.hr_name.clone()));
    out.insert("requirePhone".into(), Value::from(settings.require_phone));
    out.insert("requireResume".into(), Value::from(settings.require_resume));
    out.insert(
        "status".into(),
        Value::from(status_of(values, now).as_str()),
    );
    out.insert(
        "applicantCount".into(),
        applicants.map_or(Value::Null, Value::from),
    );
    out.insert("id".into(), Value::from(id));
    Value::Object(out)
}

// ---- Design and composing ----

/// One design token: a CSS custom property on `:root`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Token {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Font {
    pub family: String,
    /// `google` or `custom`.
    pub source: String,
    #[serde(default)]
    pub weights: Vec<u16>,
    #[serde(default)]
    pub italic: bool,
    /// `heading`, `body`, `accent` or `none`.
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub fallback: String,
    /// For custom fonts: the file's https address.
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Design {
    pub tokens: Vec<Token>,
    pub fonts: Vec<Font>,
    pub font_urls: Vec<String>,
    pub base_css: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SiteCode {
    pub head_html: String,
    pub body_end_html: String,
    pub css: String,
    pub js: String,
}

/// What is open in a stylesheet or a page's code and never closes, or closes what was not open, with its line.
/// One such slip turns off everything after it, on every page.
pub fn css_problem(css: &str) -> Option<String> {
    let mut open: Vec<usize> = Vec::new();
    let mut line = 1;
    let mut rest = css.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\n' => line += 1,
            '/' if rest.peek() == Some(&'*') => {
                rest.next();
                let (from, mut before, mut ended) = (line, ' ', false);
                for x in rest.by_ref() {
                    if x == '\n' {
                        line += 1;
                    }
                    if before == '*' && x == '/' {
                        ended = true;
                        break;
                    }
                    before = x;
                }
                if !ended {
                    return Some(format!("Line {from}: this comment never ends with */"));
                }
            }
            '\\' => {
                rest.next();
            }
            '"' | '\'' => {
                let mut ended = false;
                while let Some(x) = rest.next() {
                    match x {
                        '\\' => {
                            if rest.next() == Some('\n') {
                                line += 1;
                            }
                        }
                        '\n' => break,
                        x if x == c => {
                            ended = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if !ended {
                    return Some(format!("Line {line}: a quotation mark is never closed"));
                }
            }
            '{' => open.push(line),
            '}' if open.pop().is_none() => {
                return Some(format!("Line {line}: there is a }} without its {{"));
            }
            _ => {}
        }
    }
    open.last()
        .map(|l| format!("Line {l}: the {{ opened here is never closed"))
}

static CODE_TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"<!--|<(/?)(script|style|noscript)\b[^>]*(>?)").expect("code tag pattern")
});

/// The same for HTML put on every page: a comment, script or style that never ends swallows the page.
pub fn html_problem(html: &str) -> Option<String> {
    let line = |at: usize| html[..at].matches('\n').count() + 1;
    let low = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(c) = CODE_TAG.captures_at(&low, from) {
        let whole = c.get(0).expect("match");
        let at = line(whole.start());
        let name = c.get(2).map(|n| n.as_str());
        if c.get(1).is_some_and(|slash| slash.as_str() == "/") {
            return Some(format!("Line {at}: </{}> closes nothing", &c[2]));
        }
        if let Some(name) = name
            && c[3].is_empty()
        {
            return Some(format!("Line {at}: the tag <{name} never ends with >"));
        }
        // What is inside is not HTML: the first end there is counts, whatever stands before it.
        let end = name.map_or_else(|| "-->".to_owned(), |n| format!("</{n}"));
        let Some(found) = low[whole.end()..].find(&end) else {
            return Some(match name {
                Some(name) => format!("Line {at}: <{name}> is never closed"),
                None => format!("Line {at}: this comment never ends with -->"),
            });
        };
        let after = whole.end() + found + end.len();
        from = match name {
            Some(_) => after + low[after..].find('>').map_or(0, |i| i + 1),
            None => after,
        };
    }
    None
}

pub const MAX_CSS: usize = 1_000_000;
pub const MAX_CODE: usize = 200_000;
pub const MAX_HTML: usize = 2_000_000;
const WEIGHTS: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];

fn unsafe_css_value(s: &str) -> bool {
    s.contains([';', '{', '}', '<', '>'])
}

/// A site's design system: token names are CSS variables, values cannot break out of their declaration, fonts are
/// plain names in known weights, stylesheet links are https.
pub fn check_design(d: &Design) -> Result<(), Errors> {
    let mut e = Errors::new();
    if d.tokens.len() > 300 {
        e.insert("tokens".into(), "At most 300 tokens".into());
    }
    let mut seen = HashSet::new();
    for (i, t) in d.tokens.iter().enumerate() {
        if !TOKEN.is_match(&t.name) {
            e.insert(
                format!("tokens.{i}.name"),
                "A token is a CSS variable like --color-primary".into(),
            );
        } else if !seen.insert(t.name.as_str()) {
            e.insert(
                format!("tokens.{i}.name"),
                "This token is already defined".into(),
            );
        }
        if t.value.trim().is_empty() || t.value.len() > 400 {
            e.insert(format!("tokens.{i}.value"), "Give the token a value".into());
        } else if unsafe_css_value(&t.value) {
            e.insert(
                format!("tokens.{i}.value"),
                "A token value cannot contain ; { } < or >".into(),
            );
        }
    }
    if d.fonts.len() > 12 {
        e.insert("fonts".into(), "At most 12 fonts".into());
    }
    for (i, f) in d.fonts.iter().enumerate() {
        if !FONT_FAMILY.is_match(f.family.trim()) {
            e.insert(
                format!("fonts.{i}.family"),
                "A font name is letters, digits, spaces and hyphens".into(),
            );
        }
        if !matches!(f.source.as_str(), "google" | "custom") {
            e.insert(
                format!("fonts.{i}.source"),
                "Choose Google Fonts or your own file".into(),
            );
        }
        if f.weights.iter().any(|w| !WEIGHTS.contains(w)) {
            e.insert(
                format!("fonts.{i}.weights"),
                "A weight is 100, 200 … 900".into(),
            );
        }
        if unsafe_css_value(&f.fallback) {
            e.insert(
                format!("fonts.{i}.fallback"),
                "A fallback cannot contain ; { } < or >".into(),
            );
        }
        let loads = !f.url.is_empty() && !unsafe_css_value(&f.url) && !f.url.contains('"');
        let known = is_https_or_site_path(&f.url) || is_own_file(&f.url);
        if f.source == "custom" && !(loads && known) {
            e.insert(format!("fonts.{i}.url"), "Use an https link".into());
        }
    }
    if d.font_urls.len() > 10 {
        e.insert("fontUrls".into(), "At most 10 stylesheet links".into());
    }
    for (i, u) in d.font_urls.iter().enumerate() {
        if !is_https_or_site_path(u) {
            e.insert(format!("fontUrls.{i}"), "Use an https link".into());
        }
    }
    if d.base_css.len() > MAX_CSS {
        e.insert("baseCss".into(), "The stylesheet is too large".into());
    } else if let Some(p) = css_problem(&d.base_css) {
        e.insert("baseCss".into(), p);
    }
    if e.is_empty() { Ok(()) } else { Err(e) }
}

pub fn check_code(c: &SiteCode) -> Result<(), Errors> {
    let mut e = Errors::new();
    for (key, value, max) in [
        ("headHtml", &c.head_html, MAX_CODE),
        ("bodyEndHtml", &c.body_end_html, MAX_CODE),
        ("css", &c.css, MAX_CSS),
        ("js", &c.js, MAX_CODE),
    ] {
        if value.len() > max {
            e.insert(key.into(), "This is too large".into());
            continue;
        }
        let problem = match key {
            "css" => css_problem(value),
            "headHtml" | "bodyEndHtml" => html_problem(value),
            _ => None,
        };
        if let Some(p) = problem {
            e.insert(key.into(), p);
        }
    }
    if e.is_empty() { Ok(()) } else { Err(e) }
}

/// `:root{--color-primary:#4f46e5;}`; nothing for no tokens.
pub fn tokens_css(tokens: &[Token]) -> String {
    if tokens.is_empty() {
        return String::new();
    }
    let declarations: String = tokens
        .iter()
        .map(|t| format!("{}:{};", t.name, t.value))
        .collect();
    format!(":root{{{declarations}}}")
}

/// Custom font faces and the role variables (`--font-heading`, `--font-body`, `--font-accent`).
pub fn font_css(fonts: &[Font]) -> String {
    let mut out = String::new();
    for f in fonts
        .iter()
        .filter(|f| f.source == "custom" && !f.url.is_empty())
    {
        let weight = f.weights.first().copied().unwrap_or(400);
        out.push_str(&format!(
            "@font-face{{font-family:\"{}\";src:url(\"{}\");font-weight:{weight};font-style:normal;font-display:swap}}",
            f.family, f.url
        ));
    }
    let vars: String = fonts
        .iter()
        .filter_map(|f| {
            let var = match f.role.as_str() {
                "heading" => "--font-heading",
                "body" => "--font-body",
                "accent" => "--font-accent",
                _ => return None,
            };
            let fallback = if f.fallback.trim().is_empty() {
                "sans-serif"
            } else {
                f.fallback.trim()
            };
            Some(format!("{var}:\"{}\",{fallback};", f.family.trim()))
        })
        .collect();
    if !vars.is_empty() {
        out.push_str(&format!(":root{{{vars}}}"));
    }
    out
}

/// The Google Fonts stylesheet for every Google font: `family=Inter:ital,wght@0,400;0,700`.
pub fn google_fonts_href(fonts: &[Font]) -> Option<String> {
    let families: Vec<String> = fonts
        .iter()
        .filter(|f| f.source == "google")
        .map(|f| {
            let mut weights = if f.weights.is_empty() {
                vec![400]
            } else {
                f.weights.clone()
            };
            weights.sort_unstable();
            weights.dedup();
            let mut axes: Vec<String> = weights.iter().map(|w| format!("0,{w}")).collect();
            if f.italic {
                axes.extend(weights.iter().map(|w| format!("1,{w}")));
            }
            format!(
                "family={}:ital,wght@{}",
                f.family.trim().replace(' ', "+"),
                axes.join(";")
            )
        })
        .collect();
    (!families.is_empty()).then(|| {
        format!(
            "https://fonts.googleapis.com/css2?{}&display=swap",
            families.join("&")
        )
    })
}

/// A component's or page's published parts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    pub html: String,
    pub css: String,
    pub js: String,
}

/// A component may hold components, but only this deep: one that includes itself would never finish.
pub const MAX_FRAGMENT_DEPTH: usize = 3;

/// The element a component renders inside: what its CSS and JS select.
pub fn wrap_component(key: &str, html: &str) -> String {
    format!("<div data-cms-fragment=\"{key}\">{html}</div>")
}

/// Swaps every `<cms-fragment data-key="…">` for that component's html (wrapped) and gathers each used component's
/// css and js once. An unknown or unpublished component renders as nothing, never as a broken tag.
pub fn expand_fragments(html: &str, fragments: &HashMap<String, Part>) -> Part {
    let mut used = HashSet::new();
    expand(html, fragments, 0, &mut used)
}

fn expand(
    html: &str,
    fragments: &HashMap<String, Part>,
    depth: usize,
    used: &mut HashSet<String>,
) -> Part {
    let mut css = Vec::new();
    let mut js = Vec::new();
    let mut out = String::new();
    let mut last = 0;
    for caps in FRAGMENT_TAG.captures_iter(html) {
        let whole = caps.get(0).expect("match");
        out.push_str(&html[last..whole.start()]);
        last = whole.end();
        let key = &caps[1];
        let Some(f) = fragments.get(key).filter(|_| depth < MAX_FRAGMENT_DEPTH) else {
            continue;
        };
        let inner = expand(&f.html, fragments, depth + 1, used);
        if used.insert(key.to_owned()) {
            css.extend([f.css.clone(), inner.css]);
            js.extend([f.js.clone(), inner.js]);
        }
        out.push_str(&wrap_component(key, &inner.html));
    }
    out.push_str(&html[last..]);
    let join = |v: Vec<String>| {
        v.into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    };
    Part {
        html: out,
        css: join(css),
        js: join(js),
    }
}

/// A page as the live site serves it: header, the page, footer, with every component expanded, and the site's
/// design tokens, fonts and own stylesheet first.
pub fn compose_page(
    page: &Part,
    header: Option<&Part>,
    footer: Option<&Part>,
    fragments: &HashMap<String, Part>,
    design: &Design,
    code: &SiteCode,
) -> Part {
    let mut body = String::new();
    let mut css = vec![
        design.base_css.clone(),
        tokens_css(&design.tokens),
        font_css(&design.fonts),
        code.css.clone(),
    ];
    let mut js = vec![code.js.clone()];
    for (part, wrap) in [
        (header, Some("header")),
        (Some(page), None),
        (footer, Some("footer")),
    ] {
        let Some(p) = part else { continue };
        let expanded = expand_fragments(&p.html, fragments);
        match wrap {
            Some(tag) => body.push_str(&format!(
                "<{tag} data-cms-site=\"{tag}\">{}</{tag}>",
                expanded.html
            )),
            None => body.push_str(&format!("<main>{}</main>", expanded.html)),
        }
        css.extend([p.css.clone(), expanded.css]);
        js.extend([p.js.clone(), expanded.js]);
    }
    let join = |v: Vec<String>| {
        v.into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    };
    Part {
        html: body,
        css: join(css),
        js: join(js),
    }
}

#[cfg(test)]
mod unit {
    use super::*;
    use serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    const NOW: &str = "2026-06-01T00:00:00Z";

    fn now() -> i64 {
        instant(NOW).unwrap()
    }

    /// The minimum a job needs (the careers fixtures' `jobInput()`).
    fn job(extra: Value) -> Map<String, Value> {
        let mut v = obj(json!({
            "title": "QA Tester", "department": "Engineering", "summary": "Own quality.", "description": "Test things.",
            "employmentType": "full-time", "workMode": "remote", "location": "Bengaluru"
        }));
        v.extend(obj(extra));
        v
    }

    fn errors(v: &Map<String, Value>) -> Vec<String> {
        check_job(v)
            .err()
            .map(|e| e.into_values().collect())
            .unwrap_or_default()
    }

    #[test]
    fn job_status_ranks_draft_then_closed_then_expired() {
        let past = instant("2026-05-01T00:00:00Z");
        assert_eq!(job_status(false, true, None, now()), JobStatus::Draft);
        assert_eq!(job_status(true, true, past, now()), JobStatus::Closed);
        assert_eq!(job_status(true, false, past, now()), JobStatus::Expired);
        assert_eq!(
            job_status(true, false, Some(now()), now()),
            JobStatus::Expired
        );
        assert_eq!(job_status(true, false, None, now()), JobStatus::Open);
        assert_eq!(
            job_status(true, false, Some(now() + 1), now()),
            JobStatus::Open
        );
        let values = obj(json!({ "published": true, "applyBy": "2026-05-01T00:00:00Z" }));
        assert_eq!(status_of(&values, now()).as_str(), "expired");
    }

    #[test]
    fn a_job_with_the_minimum_passes() {
        assert!(check_job(&job(json!({}))).is_ok());
    }

    #[test]
    fn every_required_job_field_is_asked_for() {
        let e = errors(&Map::new());
        for label in [
            "Job title",
            "Department",
            "Summary",
            "Description",
            "Location",
        ] {
            assert!(
                e.contains(&format!("{label} is required")),
                "{label}: {e:?}"
            );
        }
        assert!(e.contains(&"Employment type is required".to_owned()));
        assert!(e.contains(&"Work mode is required".to_owned()));
    }

    #[test]
    fn ranges_must_run_forwards_and_a_shown_salary_needs_a_figure() {
        assert!(
            errors(&job(json!({ "experienceMin": 5, "experienceMax": 2 })))
                .contains(&"Maximum experience cannot be below the minimum".to_owned())
        );
        assert!(
            errors(&job(json!({ "salaryMin": 900, "salaryMax": 100 })))
                .contains(&"Maximum salary cannot be below the minimum".to_owned())
        );
        assert!(
            errors(&job(json!({ "showSalary": true })))
                .contains(&"Add a salary figure or hide the salary".to_owned())
        );
        assert!(errors(&job(json!({ "showSalary": true, "salaryMax": 100 }))).is_empty());
    }

    #[test]
    fn bad_currency_contact_email_count_and_long_lists_are_refused() {
        assert!(
            errors(&job(json!({ "salaryCurrency": "rupees" })))
                .contains(&"Currency is a three-letter code".to_owned())
        );
        assert!(
            errors(&job(json!({ "hrPhone": "call me" })))
                .contains(&"HR contact must be digits with optional + prefix".to_owned())
        );
        assert!(
            errors(&job(json!({ "hrEmail": "nope" })))
                .contains(&"Enter a valid HR email".to_owned())
        );
        assert!(
            errors(&job(json!({ "openings": 20_000 })))
                .contains(&"Must be at most 10000".to_owned())
        );
        assert!(
            errors(&job(json!({ "openings": 2.5 }))).contains(&"Enter a whole number".to_owned())
        );
        let many = vec!["x"; 31].join("\n");
        assert!(errors(&job(json!({ "skills": many }))).contains(&"At most 30 lines".to_owned()));
        let long_line = "y".repeat(301);
        assert!(
            errors(&job(json!({ "benefits": long_line })))
                .contains(&"Each line can have at most 300 characters".to_owned())
        );
        assert!(
            errors(&job(json!({ "seoTitle": "t".repeat(71) })))
                .contains(&"Use 70 characters or fewer".to_owned())
        );
    }

    #[test]
    fn settings_need_an_hr_email_and_cap_the_expiry_at_a_year() {
        let e = check_settings(&obj(
            json!({ "hrEmail": "a@b.co", "defaultExpiryDays": 400 }),
        ))
        .unwrap_err();
        assert_eq!(e["defaultExpiryDays"], "At most 365 days");
        let e = check_settings(&Map::new()).unwrap_err();
        assert_eq!(e["hrEmail"], "HR email is required");
        let e = check_settings(&obj(
            json!({ "hrEmail": "hr@x.co", "countryCode": "IND", "hrPhone": "12" }),
        ))
        .unwrap_err();
        assert_eq!(e["countryCode"], "Country code is two letters, like IN");
        assert_eq!(
            e["hrPhone"],
            "HR contact must be digits with optional + prefix"
        );
        assert!(
            check_settings(&obj(
                json!({ "hrEmail": "hr@x.co", "countryCode": "IN", "defaultExpiryDays": 0 })
            ))
            .is_ok()
        );
    }

    #[test]
    fn settings_fill_in_their_defaults() {
        let s = CareerSettings::from_values(None);
        assert_eq!(
            (s.country_code.as_str(), s.default_expiry_days, s.notify_hr),
            ("IN", 30, true)
        );
        let s = CareerSettings::from_values(Some(&obj(
            json!({ "hrEmail": "hr@x.co", "requirePhone": true }),
        )));
        assert_eq!(s.hr_email, "hr@x.co");
        assert!(s.require_phone && !s.require_resume && s.notify_hr);
    }

    #[test]
    fn slugs_come_from_the_title_and_skip_the_reserved_one() {
        assert_eq!(
            slugify("  Senior Engineer (Remote)! "),
            "senior-engineer-remote"
        );
        assert_eq!(slugify("---"), "");
        assert_eq!(slugify(&"a".repeat(200)).len(), 180);
        assert_eq!(
            job_slug(None, None, "QA Tester").as_deref(),
            Some("qa-tester")
        );
        assert_eq!(
            job_slug(Some(""), Some("old-address"), "New Title").as_deref(),
            Some("old-address")
        );
        assert_eq!(
            job_slug(Some("Fresh Address"), Some("old"), "T").as_deref(),
            Some("fresh-address")
        );
        assert_eq!(job_slug(Some("post"), None, "T"), None);
        assert_eq!(job_slug(None, None, "!!!"), None);
    }

    #[test]
    fn applying_needs_an_open_job_and_what_the_settings_ask_for() {
        let input = ApplicationInput {
            name: "Asha".into(),
            email: "asha@x.co".into(),
            ..Default::default()
        };
        let mut settings = CareerSettings::default();
        assert!(can_apply(JobStatus::Open, &settings, &input).is_ok());
        assert_eq!(
            can_apply(JobStatus::Expired, &settings, &input).unwrap_err(),
            "Applications for this role are closed."
        );
        assert_eq!(
            can_apply(JobStatus::Draft, &settings, &input).unwrap_err(),
            "Applications for this role are closed."
        );
        settings.require_phone = true;
        assert_eq!(
            can_apply(JobStatus::Open, &settings, &input).unwrap_err(),
            "A phone number is required for this role."
        );
        settings.require_phone = false;
        settings.require_resume = true;
        assert_eq!(
            can_apply(JobStatus::Open, &settings, &input).unwrap_err(),
            "A resume is required for this role."
        );
    }

    #[test]
    fn application_input_is_checked_and_cleaned() {
        let raw = ApplicationInput {
            name: " A ".into(),
            email: " ASHA@X.CO ".into(),
            phone: "98-76".into(),
            resume_url: "ftp://x".into(),
            ..Default::default()
        };
        let clean = raw.clean();
        assert_eq!(clean.email, "asha@x.co");
        let e = check_application(&clean).unwrap_err();
        assert_eq!(e["name"], "Name is 2 to 120 characters");
        assert_eq!(e["phone"], "Phone must be digits with optional + prefix");
        assert_eq!(e["resumeUrl"], "Must be an http(s) link");
        let e = check_application(&ApplicationInput::default()).unwrap_err();
        assert_eq!(
            (e["name"].as_str(), e["email"].as_str()),
            ("Name is required", "Email is required")
        );
    }

    #[test]
    fn counts_applications_distinct_applicants_and_new_ones_per_job() {
        let apps = [
            obj(json!({ "job": "j1", "email": "a@x.co", "status": "new" })),
            obj(json!({ "job": "j1", "email": "A@X.co", "status": "shortlisted" })),
            obj(json!({ "job": "j1", "email": "b@x.co", "status": "new" })),
            obj(json!({ "job": "j2", "email": "c@x.co", "status": "hired" })),
            obj(json!({ "email": "d@x.co", "status": "new" })),
        ];
        let counts = application_counts(apps.iter());
        assert_eq!(
            counts["j1"],
            ApplicationCounts {
                applications: 3,
                applicants: 2,
                new_applications: 2
            }
        );
        assert_eq!(
            counts["j2"],
            ApplicationCounts {
                applications: 1,
                applicants: 1,
                new_applications: 0
            }
        );
        assert!(!counts.contains_key(""));
    }

    #[test]
    fn the_public_job_hides_salary_unless_shown_and_falls_back_to_settings() {
        let settings = CareerSettings {
            hr_email: "hr@x.co".into(),
            hr_name: "Meera".into(),
            ..Default::default()
        };
        let v = obj(
            json!({ "title": "T", "published": true, "salaryMin": 10, "salaryMax": 20, "skills": "Rust\n\n SQL " }),
        );
        let p = public_job("j1", &v, &settings, None, now());
        assert!(p.get("salaryMin").is_none() && p.get("salaryMax").is_none());
        assert_eq!(p["skills"], json!(["Rust", "SQL"]));
        assert_eq!(
            (
                p["hrEmail"].as_str(),
                p["hrName"].as_str(),
                p["status"].as_str()
            ),
            (Some("hr@x.co"), Some("Meera"), Some("open"))
        );
        assert!(p["applicantCount"].is_null());
        let mut shown = v.clone();
        shown.insert("showSalary".into(), json!(true));
        shown.insert("hrEmail".into(), json!("own@x.co"));
        let p = public_job("j1", &shown, &settings, Some(4), now());
        assert_eq!(
            (
                p["salaryMin"].as_f64(),
                p["hrEmail"].as_str(),
                p["applicantCount"].as_u64()
            ),
            (Some(10.0), Some("own@x.co"), Some(4))
        );
    }

    #[test]
    fn addresses_follow_the_site_rules() {
        for ok in ["/", "/about", "/safety/tools", "/404"] {
            assert!(is_site_path(ok), "{ok}");
        }
        for bad in ["about", "/About", "/about/", "//x", "/a b"] {
            assert!(!is_site_path(bad), "{bad}");
        }
        assert_eq!(error_code_of("/404"), Some(404));
        assert_eq!(error_code_of("/503"), Some(503));
        assert_eq!(error_code_of("/401"), None);
        for ok in [
            "/",
            "/careers",
            "https://x.example/a",
            "mailto:hi@x.co",
            "tel:+911234",
        ] {
            assert!(is_nav_url(ok), "{ok}");
        }
        for bad in [
            "",
            "careers",
            "ftp://x",
            "javascript:alert(1)",
            "mailto:",
            "/a b",
        ] {
            assert!(!is_nav_url(bad), "{bad}");
        }
        assert!(
            is_https_or_site_path("")
                && is_https_or_site_path("/logo.svg")
                && is_https_or_site_path("https://x.co/a.png")
        );
        assert!(
            !is_https_or_site_path("//evil.example/x.js") && !is_https_or_site_path("http://x.co")
        );
        assert!(
            is_json_or_blank(" ")
                && is_json_or_blank("{\"@type\":\"Organization\"}")
                && !is_json_or_blank("{oops")
        );
    }

    #[test]
    fn design_tokens_and_fonts_become_css() {
        let tokens = vec![
            Token {
                name: "--color-primary".into(),
                value: "#4f46e5".into(),
                group: "color".into(),
            },
            Token {
                name: "--radius".into(),
                value: "8px".into(),
                group: "shape".into(),
            },
        ];
        assert_eq!(
            tokens_css(&tokens),
            ":root{--color-primary:#4f46e5;--radius:8px;}"
        );
        assert_eq!(tokens_css(&[]), "");
        let fonts = vec![
            Font {
                family: "Plus Jakarta Sans".into(),
                source: "google".into(),
                weights: vec![700, 400],
                italic: true,
                role: "heading".into(),
                fallback: String::new(),
                url: String::new(),
            },
            Font {
                family: "Brand".into(),
                source: "custom".into(),
                weights: vec![500],
                italic: false,
                role: "body".into(),
                fallback: "serif".into(),
                url: "https://cdn.example/brand.woff2".into(),
            },
        ];
        assert_eq!(
            google_fonts_href(&fonts).unwrap(),
            "https://fonts.googleapis.com/css2?family=Plus+Jakarta+Sans:ital,wght@0,400;0,700;1,400;1,700&display=swap"
        );
        let css = font_css(&fonts);
        assert!(css.starts_with("@font-face{font-family:\"Brand\";src:url(\"https://cdn.example/brand.woff2\");font-weight:500"));
        assert!(css.ends_with(
            ":root{--font-heading:\"Plus Jakarta Sans\",sans-serif;--font-body:\"Brand\",serif;}"
        ));
    }

    #[test]
    fn design_checks_refuse_what_would_break_the_stylesheet() {
        let bad = Design {
            tokens: vec![
                Token {
                    name: "color".into(),
                    value: "red".into(),
                    group: String::new(),
                },
                Token {
                    name: "--a".into(),
                    value: "red;} body{display:none".into(),
                    group: String::new(),
                },
                Token {
                    name: "--a".into(),
                    value: "blue".into(),
                    group: String::new(),
                },
            ],
            fonts: vec![Font {
                family: "Evil\";}".into(),
                source: "google".into(),
                weights: vec![450],
                italic: false,
                role: "none".into(),
                fallback: String::new(),
                url: String::new(),
            }],
            font_urls: vec!["http://fonts.example/x.css".into()],
            base_css: String::new(),
        };
        let e = check_design(&bad).unwrap_err();
        assert_eq!(
            e["tokens.0.name"],
            "A token is a CSS variable like --color-primary"
        );
        assert_eq!(
            e["tokens.1.value"],
            "A token value cannot contain ; { } < or >"
        );
        assert_eq!(e["tokens.2.name"], "This token is already defined");
        assert_eq!(
            e["fonts.0.family"],
            "A font name is letters, digits, spaces and hyphens"
        );
        assert_eq!(e["fonts.0.weights"], "A weight is 100, 200 … 900");
        assert_eq!(e["fontUrls.0"], "Use an https link");
        assert!(check_design(&Design::default()).is_ok());
    }

    fn part(html: &str, css: &str, js: &str) -> Part {
        Part {
            html: html.into(),
            css: css.into(),
            js: js.into(),
        }
    }

    fn placeholder(key: &str) -> String {
        format!("<cms-fragment data-key=\"{key}\"></cms-fragment>")
    }

    #[test]
    fn components_expand_inside_their_wrapper_once_each() {
        let one = HashMap::from([("hero".to_owned(), part("<h1>Hi</h1>", "", ""))]);
        assert_eq!(
            expand_fragments(&format!("<main>{}</main>", placeholder("hero")), &one).html,
            "<main><div data-cms-fragment=\"hero\"><h1>Hi</h1></div></main>"
        );
        let cta = HashMap::from([(
            "cta".to_owned(),
            part("<a>Go</a>", ".a{color:red}", "root.x = 1;"),
        )]);
        let out = expand_fragments(&(placeholder("cta") + &placeholder("cta")), &cta);
        assert_eq!(out.html.matches("data-cms-fragment=\"cta\"").count(), 2);
        assert_eq!(out.css.matches("color:red").count(), 1);
        assert_eq!(out.js.matches("root.x = 1;").count(), 1);
    }

    #[test]
    fn nested_unknown_and_looping_components() {
        let nested = HashMap::from([
            (
                "outer".to_owned(),
                part(
                    &format!("<section>{}</section>", placeholder("inner")),
                    ".o{color:blue}",
                    "",
                ),
            ),
            ("inner".to_owned(), part("<p>in</p>", ".i{color:green}", "")),
        ]);
        let out = expand_fragments(&placeholder("outer"), &nested);
        assert_eq!(
            out.html,
            "<div data-cms-fragment=\"outer\"><section><div data-cms-fragment=\"inner\"><p>in</p></div></section></div>"
        );
        assert!(out.css.contains(".o{color:blue}") && out.css.contains(".i{color:green}"));
        assert_eq!(
            expand_fragments(&format!("<p>a</p>{}", placeholder("gone")), &HashMap::new()).html,
            "<p>a</p>"
        );
        let looping = HashMap::from([(
            "loop".to_owned(),
            part(&format!("<i>x</i>{}", placeholder("loop")), "", ""),
        )]);
        assert!(
            expand_fragments(&placeholder("loop"), &looping)
                .html
                .matches("<i>x</i>")
                .count()
                <= MAX_FRAGMENT_DEPTH
        );
    }

    #[test]
    fn a_page_is_composed_with_header_footer_and_the_design() {
        let design = Design {
            tokens: vec![Token {
                name: "--c".into(),
                value: "red".into(),
                group: String::new(),
            }],
            base_css: "body{margin:0}".into(),
            ..Default::default()
        };
        let code = SiteCode {
            css: ".site{}".into(),
            js: "site();".into(),
            ..Default::default()
        };
        let out = compose_page(
            &part("<h1>Home</h1>", "h1{}", "page();"),
            Some(&part("<nav>N</nav>", "", "")),
            None,
            &HashMap::new(),
            &design,
            &code,
        );
        assert_eq!(
            out.html,
            "<header data-cms-site=\"header\"><nav>N</nav></header><main><h1>Home</h1></main>"
        );
        assert_eq!(out.css, "body{margin:0}\n:root{--c:red;}\n.site{}\nh1{}");
        assert_eq!(out.js, "site();\npage();");
    }

    #[test]
    fn domains_are_bare_hosts() {
        assert_eq!(
            clean_domain(" https://WWW.Example.com/about "),
            "www.example.com"
        );
        assert_eq!(clean_domain("http://a.co"), "a.co");
        for good in ["example.com", "a-b.example.co.in", "xn--bcher-kva.example"] {
            assert!(is_domain(good), "{good}");
        }
        for bad in [
            "",
            "example",
            "-a.com",
            "a..com",
            "exa mple.com",
            "a.com:80",
        ] {
            assert!(!is_domain(bad), "{bad}");
        }
    }

    #[test]
    fn collections_have_their_own_path() {
        let site = |v: Value| v.as_object().unwrap().clone();
        assert!(collection_paths(&site(json!({ "collections": ["blog", "careers"] }))).is_empty());
        let e = collection_paths(&site(
            json!({ "collections": ["blog", "careers", "newsroom"], "blogPath": "/", "careersPath": "/news", "newsroomPath": "/news" }),
        ));
        assert_eq!(e["blogPath"], "The home page is at /. Use a path.");
        assert_eq!(
            e["newsroomPath"],
            "Another collection already uses this path."
        );
        // A path of a collection that is off does not count.
        assert!(
            collection_paths(&site(
                json!({ "collections": ["blog"], "blogPath": "/news", "newsroomPath": "/news" })
            ))
            .is_empty()
        );
    }

    #[test]
    fn rich_text_holds_nothing_active() {
        for bad in [
            "<p>Hi</p><script>alert(1)</script>",
            "< iframe src=x>",
            "<img src=x onerror=alert(1)>",
            "<img/onerror=alert(1) src=x>",
            "<a title=\">\" onclick=\"x()\">x</a>",
            "<a href=\"JavaScript:alert(1)\">x</a>",
            "<a href=\"java&#115;cript:alert(1)\">x</a>",
            "<a href='data:text/html,x'>x</a>",
        ] {
            assert!(is_active_html(bad), "{bad}");
        }
        for good in [
            "<p>Turn it on = now, javascript: is a language</p>",
            "<a href=\"https://x.co/?one=1\" title=\"it is on = 1\">x</a>",
            "a < b and c > d",
            "<h2>Form a team</h2>",
        ] {
            assert!(!is_active_html(good), "{good}");
        }
    }

    #[test]
    fn plain_bodies_become_paragraphs() {
        assert_eq!(
            body_html("One & two\nline\r\n\r\nThree <3"),
            "<p>One &amp; two<br>line</p><p>Three &lt;3</p>"
        );
        assert_eq!(body_html("<p>Kept</p>"), "<p>Kept</p>");
        assert_eq!(body_html(""), "");
    }
}
