//! The Legal portal's rules, free of storage: reference numbers, wording fingerprints, slugs, the signing rules
//! documents and contracts share, the checks on documents, contracts, policies, grievances, the grievance officer
//! and appeals, and the version history of a policy. Every message is the one a person reads.

use portal_engine::calendar::add_days;
use portal_engine::mcp::schemars;
use portal_engine::values::{FieldErrors, is_date};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many earlier wordings one document or policy keeps, so its history never grows unbounded.
pub const MAX_VERSIONS: usize = 50;
/// The longest note Legal writes to someone who appealed.
pub const NOTE_MAX: usize = 1000;
/// The longest appeal message.
pub const MESSAGE_MAX: usize = 1000;
/// The longest grievance resolution note kept.
pub const RESOLUTION_MAX: usize = 5000;
/// How many other acceptances of the same person the acceptance detail shows.
pub const PERSON_ACCEPTANCES: usize = 50;

/// `(value, label)` choices of a field, as the organization has them (`Records::choices`).
pub type Choices = [(String, String)];

fn has(choices: &Choices, value: &str) -> bool {
    choices.iter().any(|(v, _)| v == value)
}

/// The category sent when the organization has it, else "other".
fn category_of(value: Option<&String>, categories: &Choices) -> String {
    value
        .map(|v| v.trim())
        .filter(|v| has(categories, v))
        .unwrap_or("other")
        .to_owned()
}

pub const POLICY_STATUSES: &[&str] = &["draft", "in-review", "published", "retired"];
pub const CONTRACT_STATUSES: &[&str] = &[
    "draft",
    "in-review",
    "sent-for-signature",
    "active",
    "expired",
    "terminated",
    "archived",
];
pub const GRIEVANCE_STATUSES: &[&str] = &["received", "in-review", "resolved", "rejected"];
pub const GRIEVANCE_CHANNELS: &[&str] = &["app", "website", "portal", "email"];
pub const ACCEPTANCE_METHODS: &[&str] =
    &["signup", "social-signup", "account", "consent", "manual"];
pub const SURFACES: &[&str] = &["mobile-web", "app", "portal", "website", "unknown"];
pub const SIGNATURE_METHODS: &[&str] = &["draw", "type", "upload"];
pub const APPEAL_REASONS: &[&str] = &["wont-happen-again", "incorrect", "other"];
pub const APPEAL_ACTIONS: &[&str] = &[
    "deduction",
    "penalty",
    "suspension",
    "removal",
    "refusal",
    "other",
];
pub const ACCOUNT_TYPES: &[&str] = &["customer", "partner", "vendor", "employee", "other"];

const SECONDS_A_DAY: u64 = 86_400;

fn since_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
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

fn trimmed(v: Option<&String>) -> String {
    v.map(|s| s.trim().to_owned()).unwrap_or_default()
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

// ---- Reference numbers ----

/// The number in `DOC-000042` for prefix `DOC`, if `s` is one.
pub fn number_of(prefix: &str, s: &str) -> Option<u64> {
    let digits = s.strip_prefix(prefix)?.strip_prefix('-')?;
    (digits.len() >= 6 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// The reference after the highest one handed out (`last`), never reusing one: `DOC-000001` first.
pub fn next_number(prefix: &str, last: Option<&str>) -> String {
    let n = last.and_then(|l| number_of(prefix, l)).unwrap_or(0) + 1;
    format!("{prefix}-{n:06}")
}

// ---- Wording ----

/// The identity of a wording: sha256 of the content, as lowercase hex. What every acceptance records.
pub fn content_hash(content: &str) -> String {
    hex::encode(Sha256::digest(content.as_bytes()))
}

/// `"Privacy Policy!"` → `"privacy-policy"`.
pub fn normalise_slug(input: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in input.trim().to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out
}

pub const SLUG_MESSAGE: &str =
    "Slug must be lowercase letters, numbers and dashes only (e.g. \"privacy-policy\")";

/// A slug as stored: lowercase letters and digits in dash-separated runs.
pub fn slug_ok(slug: &str) -> bool {
    !slug.is_empty()
        && slug.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

// ---- Email and phone, as the grievance desk checks them ----

const MAX_EMAIL_LENGTH: usize = 254;

/// `^[^\s@]+@[^\s@]+\.[^\s@]{2,}$`, at most 254 characters.
pub fn is_grievance_email(value: &str) -> bool {
    if value.len() > MAX_EMAIL_LENGTH || value.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.contains('@') {
        return false;
    }
    let Some(dot) = domain.rfind('.') else {
        return false;
    };
    dot > 0 && domain[dot + 1..].chars().count() >= 2
}

/// Digits with the punctuation people type: `^[\d\s+()-]+$`.
pub fn phone_chars_ok(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_whitespace() || "+()-".contains(c))
}

/// A phone the grievance form takes: allowed characters and 7 to 15 digits.
pub fn grievance_phone_ok(value: &str) -> bool {
    let digits = value.chars().filter(char::is_ascii_digit).count();
    phone_chars_ok(value) && (7..=15).contains(&digits)
}

fn one_of(value: Option<&String>, options: &[&str]) -> Option<String> {
    let v = trimmed(value);
    options.contains(&v.as_str()).then_some(v)
}

// ---- Documents ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
pub struct DocumentInput {
    pub title: Option<String>,
    pub category: Option<String>,
    pub document_type: Option<String>,
    pub description: Option<String>,
    pub content: Option<String>,
    pub version: Option<i64>,
}

pub const DESCRIPTION_MAX: usize = 1000;

/// A new document's values: a name and a type are required; an unknown category files it under "other".
pub fn check_new_document(
    input: &DocumentInput,
    categories: &Choices,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let title = trimmed(input.title.as_ref());
    let kind = trimmed(input.document_type.as_ref());
    if title.is_empty() {
        e.insert("title".into(), "Document name is required".into());
    } else if chars(&title) > 200 {
        e.insert("title".into(), "Document name is too long".into());
    }
    if kind.is_empty() {
        e.insert("documentType".into(), "Document type is required".into());
    }
    let description = trimmed(input.description.as_ref());
    if chars(&description) > DESCRIPTION_MAX {
        e.insert("description".into(), "Description is too long".into());
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(Map::from_iter([
        ("title".into(), json!(title)),
        ("documentType".into(), json!(kind)),
        (
            "category".into(),
            json!(category_of(input.category.as_ref(), categories)),
        ),
        ("description".into(), json!(description)),
        (
            "content".into(),
            json!(input.content.clone().unwrap_or_default()),
        ),
    ]))
}

/// An edit's changes: only the fields sent; a blank name is refused before anything is written.
pub fn check_document_edit(
    input: &DocumentInput,
    categories: &Choices,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let mut out = Map::new();
    if let Some(t) = &input.title {
        let t = t.trim();
        if t.is_empty() {
            e.insert("title".into(), "Title is required".into());
        } else if chars(t) > 200 {
            e.insert("title".into(), "Document name is too long".into());
        }
        out.insert("title".into(), json!(t));
    }
    if let Some(k) = &input.document_type {
        if k.trim().is_empty() {
            e.insert("documentType".into(), "Document type is required".into());
        }
        out.insert("documentType".into(), json!(k.trim()));
    }
    if input.category.is_some() {
        out.insert(
            "category".into(),
            json!(category_of(input.category.as_ref(), categories)),
        );
    }
    if let Some(d) = &input.description {
        if chars(d.trim()) > DESCRIPTION_MAX {
            e.insert("description".into(), "Description is too long".into());
        }
        out.insert("description".into(), json!(d.trim()));
    }
    if let Some(c) = &input.content {
        out.insert("content".into(), json!(c));
    }
    if e.is_empty() { Ok(out) } else { Err(e) }
}

/// The values a document version keeps of the wording it froze.
pub fn document_snapshot(values: &Map<String, Value>) -> Map<String, Value> {
    [
        "title",
        "category",
        "documentType",
        "description",
        "content",
    ]
    .into_iter()
    .filter_map(|k| values.get(k).map(|v| (k.to_owned(), v.clone())))
    .collect()
}

/// A clone's values: "Copy of …", the same type, description and content, unsigned and active.
pub fn clone_values(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = document_snapshot(values);
    let title = text(values, "title").unwrap_or_default();
    let mut copy = format!("Copy of {title}");
    if chars(&copy) > 200 {
        copy = copy.chars().take(200).collect();
    }
    out.insert("title".into(), json!(copy));
    out
}

// ---- Contracts ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
pub struct ContractInput {
    pub title: Option<String>,
    pub counterparty: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub status: Option<String>,
    pub value: Option<f64>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub auto_renews: Option<bool>,
    pub owner: Option<String>,
    pub description: Option<String>,
    pub content: Option<String>,
    pub document_url: Option<String>,
    /// Who is emailed before the contract ends.
    pub owner_email: Option<String>,
    pub version: Option<i64>,
}

/// A contract's values from the form. `creating` fills the defaults (draft, other) a new one starts with.
pub fn check_contract(
    input: &ContractInput,
    creating: bool,
    types: &Choices,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let mut out = Map::new();
    match &input.title {
        Some(t) if !t.trim().is_empty() => {
            if chars(t.trim()) > 200 {
                e.insert("title".into(), "Title is too long".into());
            }
            out.insert("title".into(), json!(t.trim()));
        }
        Some(_) => {
            e.insert("title".into(), "Title is required".into());
        }
        None if creating => {
            e.insert("title".into(), "Title is required".into());
        }
        None => {}
    }
    if let Some(c) = &input.counterparty {
        if chars(c.trim()) > 200 {
            e.insert("counterparty".into(), "Counterparty is too long".into());
        }
        out.insert("counterparty".into(), json!(c.trim()));
    }
    match &input.status {
        Some(s) if !CONTRACT_STATUSES.contains(&s.as_str()) => {
            e.insert("status".into(), "Unknown contract status".into());
        }
        Some(s) => {
            out.insert("status".into(), json!(s));
        }
        None if creating => {
            out.insert("status".into(), json!("draft"));
        }
        None => {}
    }
    match &input.kind {
        Some(k) if !has(types, k) => {
            e.insert("type".into(), "Unknown contract type".into());
        }
        Some(k) => {
            out.insert("type".into(), json!(k));
        }
        None if creating => {
            out.insert("type".into(), json!("other"));
        }
        None => {}
    }
    for (key, value) in [
        ("startDate", &input.start_date),
        ("endDate", &input.end_date),
    ] {
        if let Some(d) = value {
            let d = d.trim();
            if !d.is_empty() && !is_date(d) {
                e.insert(key.into(), "Invalid date".into());
            }
            out.insert(
                key.into(),
                if d.is_empty() { Value::Null } else { json!(d) },
            );
        }
    }
    if let Some(v) = input.value {
        if v < 0.0 || !v.is_finite() {
            e.insert("value".into(), "Value cannot be negative".into());
        }
        out.insert("value".into(), json!(v));
    }
    if let Some(d) = &input.description {
        if chars(d.trim()) > 2000 {
            e.insert("description".into(), "Description is too long".into());
        }
        out.insert("description".into(), json!(d.trim()));
    }
    for (key, value) in [
        ("owner", &input.owner),
        ("documentUrl", &input.document_url),
    ] {
        if let Some(v) = value {
            out.insert(key.into(), json!(v.trim()));
        }
    }
    if let Some(v) = &input.owner_email {
        let v = v.trim().to_lowercase();
        if !v.is_empty() && !is_grievance_email(&v) {
            e.insert("ownerEmail".into(), "Enter a valid email address".into());
        }
        out.insert("ownerEmail".into(), json!(v));
    }
    if let Some(c) = &input.content {
        out.insert("content".into(), json!(c));
    }
    if let Some(a) = input.auto_renews {
        out.insert("autoRenews".into(), json!(a));
    }
    if e.is_empty() { Ok(out) } else { Err(e) }
}

/// A contract still being agreed on.
pub fn is_pending(status: &str) -> bool {
    matches!(status, "draft" | "in-review" | "sent-for-signature")
}

/// A signed contract is in force, so it stops being a draft; an archived or expired one keeps its status.
pub fn status_after_signing(status: &str) -> &str {
    if is_pending(status) { "active" } else { status }
}

// ---- Signing (documents and contracts alike) ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureInput {
    pub full_name: Option<String>,
    pub designation: Option<String>,
    pub initials: Option<String>,
    pub method: Option<String>,
    /// The uploaded signature image (`{ id }`), whichever way it was made.
    pub signature: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CleanSignature {
    pub full_name: String,
    pub designation: String,
    pub initials: String,
    pub method: String,
    pub file_id: String,
}

/// One person who must sign, and their signature once they have. No `signedAt` means still owed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Signatory {
    pub full_name: String,
    pub designation: String,
    pub initials: String,
    pub email: String,
    pub method: Option<String>,
    pub signature: Option<String>,
    pub signed_at: Option<String>,
}

/// Every field is required: a signature without a name, a role and a mark is not evidence of anything. The date
/// is never among them; the server stamps it.
pub fn check_signature(input: &SignatureInput) -> Result<CleanSignature, FieldErrors> {
    let mut e = FieldErrors::new();
    let full_name = trimmed(input.full_name.as_ref());
    let designation = trimmed(input.designation.as_ref());
    let initials = trimmed(input.initials.as_ref());
    let method = trimmed(input.method.as_ref()).to_lowercase();
    let file_id = input
        .signature
        .as_ref()
        .and_then(|v| v.get("id").and_then(Value::as_str).or_else(|| v.as_str()))
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    if full_name.is_empty() {
        e.insert("fullName".into(), "Full name is required".into());
    } else if chars(&full_name) > 160 {
        e.insert("fullName".into(), "Full name is too long".into());
    }
    if designation.is_empty() {
        e.insert("designation".into(), "Designation is required".into());
    } else if chars(&designation) > 160 {
        e.insert("designation".into(), "Designation is too long".into());
    }
    if initials.is_empty() {
        e.insert("initials".into(), "Initials are required".into());
    } else if chars(&initials) > 12 {
        e.insert(
            "initials".into(),
            "Initials are at most 12 characters".into(),
        );
    }
    if file_id.is_empty() {
        e.insert("signature".into(), "A signature is required".into());
    }
    if !SIGNATURE_METHODS.contains(&method.as_str()) {
        e.insert("method".into(), "Unknown signature method".into());
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(CleanSignature {
        full_name,
        designation,
        initials,
        method,
        file_id,
    })
}

/// The signatory list stored on a record (JSON text); an empty list when absent or broken.
pub fn signatories_of(values: &Map<String, Value>) -> Vec<Signatory> {
    text(values, "signatories")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Records one person's signature, filling their row (by email) or adding one, and answers whether nobody is left
/// unsigned: the moment the record locks.
pub fn apply_signature(
    list: &mut Vec<Signatory>,
    email: &str,
    clean: &CleanSignature,
    now: &str,
) -> bool {
    let filled = Signatory {
        full_name: clean.full_name.clone(),
        designation: clean.designation.clone(),
        initials: clean.initials.clone(),
        email: email.trim().to_lowercase(),
        method: Some(clean.method.clone()),
        // A name typed in the Employee portal comes without a picture.
        signature: Some(clean.file_id.clone()).filter(|f| !f.is_empty()),
        signed_at: Some(now.to_owned()),
    };
    match list.iter_mut().find(|s| same_email(&s.email, email)) {
        Some(mine) => *mine = filled,
        None => list.push(filled),
    }
    !list.iter().any(|s| s.signed_at.is_none())
}

// ---- Policies ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
pub struct PolicyInput {
    pub title: Option<String>,
    pub slug: Option<String>,
    pub category: Option<String>,
    pub policy_type: Option<String>,
    pub revision: Option<String>,
    pub status: Option<String>,
    pub requires_acceptance: Option<bool>,
    /// Who can see it once published: public (everyone), staff or hr.
    pub audience: Option<String>,
    /// How carefully the text is handled: public, internal or confidential.
    pub classification: Option<String>,
    pub sort_order: Option<f64>,
    pub effective_date: Option<String>,
    pub next_review: Option<String>,
    pub owner: Option<String>,
    /// Someone of the organization, told before and after the next review.
    pub owner_email: Option<String>,
    pub url: Option<String>,
    pub content: Option<String>,
    /// Edits of a published wording only: a small correction. Whoever accepted the wording before it is not asked
    /// again. Owners and admins choose it.
    pub small_fix: Option<bool>,
    /// Edits only: email everyone who accepted it, when the wording changed.
    pub notify: Option<bool>,
    pub notify_summary: Option<String>,
    pub version: Option<i64>,
}

/// Who a policy is for: customers and the public, the people who work here, or HR alone.
pub const EVERYONE: &str = "public";
pub const STAFF: &str = "staff";
const POLICY_AUDIENCES: [&str; 3] = [EVERYONE, STAFF, "hr"];
const CONFIDENTIAL: &str = "confidential";
const POLICY_CLASSES: [&str; 3] = ["public", "internal", CONFIDENTIAL];

/// Who can see a policy; one from before the choice was there is for everyone.
pub fn audience(values: &Map<String, Value>) -> &str {
    match values.get("audience").and_then(Value::as_str) {
        Some(a) if !a.is_empty() => a,
        _ => EVERYONE,
    }
}

/// The class a new policy has when nobody chose one: it follows who can see it.
fn class_for(audience: &str) -> &'static str {
    match audience {
        EVERYONE => "public",
        STAFF => "internal",
        _ => CONFIDENTIAL,
    }
}

/// A confidential policy is not one everyone may read.
pub fn check_class(values: &Map<String, Value>) -> FieldErrors {
    let mut e = FieldErrors::new();
    let class = text(values, "classification").unwrap_or_default();
    if class == CONFIDENTIAL && audience(values) == EVERYONE {
        let message = "A policy for everyone cannot be confidential";
        e.insert("classification".into(), message.into());
    }
    e
}

/// How many replaced wordings still count: far more than anybody corrects.
const STILL_MAX: usize = 50;

/// The wordings before small corrections: who accepted one of them has accepted the current one.
fn still_accepted(values: &Map<String, Value>) -> Vec<String> {
    let all = text(values, "stillAccepted").unwrap_or_default();
    all.lines().map(str::to_owned).collect()
}

/// [`still_accepted`] once the wording of `before` is replaced by a small correction.
pub fn after_small_fix(before: &Map<String, Value>) -> String {
    let mut all = still_accepted(before);
    let content = before.get("content").and_then(Value::as_str);
    let hash = content_hash(content.unwrap_or_default());
    if !all.contains(&hash) {
        all.push(hash);
    }
    let extra = all.len().saturating_sub(STILL_MAX);
    all.split_off(extra).join("\n")
}

/// Every wording whose acceptance counts for the policy as it is now.
pub fn good_hashes(values: &Map<String, Value>) -> Vec<String> {
    let mut all = still_accepted(values);
    let content = values.get("content").and_then(Value::as_str);
    all.push(content_hash(content.unwrap_or_default()));
    all
}

/// A policy's values from the form. A slug is made from the title when none is given; `creating` fills the
/// defaults a new policy starts with (a draft that must be accepted).
pub fn check_policy(
    input: &PolicyInput,
    creating: bool,
    categories: &Choices,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let mut out = Map::new();
    match &input.title {
        Some(t) if !t.trim().is_empty() => {
            out.insert("title".into(), json!(t.trim()));
        }
        Some(_) => {
            e.insert("title".into(), "Title is required".into());
        }
        None if creating => {
            e.insert("title".into(), "Title is required".into());
        }
        None => {}
    }
    let slug_source = match (&input.slug, &input.title) {
        (Some(s), _) if !s.trim().is_empty() => Some(s.clone()),
        (_, Some(t)) if creating => Some(t.clone()),
        (Some(s), _) => Some(s.clone()),
        _ => None,
    };
    if let Some(raw) = slug_source {
        let slug = normalise_slug(&raw);
        if slug_ok(&slug) {
            out.insert("slug".into(), json!(slug));
        } else {
            e.insert("slug".into(), SLUG_MESSAGE.into());
        }
    } else if creating {
        e.insert("slug".into(), SLUG_MESSAGE.into());
    }
    match &input.category {
        Some(c) if has(categories, c) => {
            out.insert("category".into(), json!(c));
        }
        Some(_) => {
            e.insert("category".into(), "Pick a category".into());
        }
        None if creating => {
            out.insert("category".into(), json!("other"));
        }
        None => {}
    }
    match &input.status {
        Some(s) if POLICY_STATUSES.contains(&s.as_str()) => {
            out.insert("status".into(), json!(s));
        }
        Some(_) => {
            e.insert("status".into(), "Unknown policy status".into());
        }
        None if creating => {
            out.insert("status".into(), json!("draft"));
        }
        None => {}
    }
    match &input.audience {
        Some(a) if POLICY_AUDIENCES.contains(&a.as_str()) => {
            out.insert("audience".into(), json!(a));
        }
        Some(_) => {
            e.insert("audience".into(), "Choose who can see it".into());
        }
        None if creating => {
            out.insert("audience".into(), json!(EVERYONE));
        }
        None => {}
    }
    match input.classification.as_deref().map(str::trim) {
        Some(c) if POLICY_CLASSES.contains(&c) => {
            out.insert("classification".into(), json!(c));
        }
        Some("") | None if creating => {
            let class = class_for(audience(&out));
            out.insert("classification".into(), json!(class));
        }
        Some("") | None => {}
        Some(_) => {
            e.insert("classification".into(), "Choose a class".into());
        }
    }
    for (key, value) in [
        ("effectiveDate", &input.effective_date),
        ("nextReview", &input.next_review),
    ] {
        if let Some(d) = value {
            let d = d.trim();
            if !d.is_empty() && !is_date(d) {
                e.insert(key.into(), "Invalid date".into());
            }
            out.insert(
                key.into(),
                if d.is_empty() { Value::Null } else { json!(d) },
            );
        }
    }
    for (key, value) in [
        ("policyType", &input.policy_type),
        ("revision", &input.revision),
        ("owner", &input.owner),
        ("url", &input.url),
    ] {
        if let Some(v) = value {
            out.insert(key.into(), json!(v.trim()));
        }
    }
    if let Some(v) = &input.owner_email {
        out.insert("ownerEmail".into(), json!(v.trim().to_lowercase()));
    }
    if let Some(r) = input.requires_acceptance {
        out.insert("requiresAcceptance".into(), json!(r));
    }
    if let Some(n) = input.sort_order {
        // Anything that is not a number sorts as 0.
        out.insert(
            "sortOrder".into(),
            json!(if n.is_finite() { n.trunc() } else { 0.0 }),
        );
    }
    if let Some(c) = &input.content {
        out.insert("content".into(), json!(c));
        out.insert("contentHash".into(), json!(content_hash(c)));
    } else if creating {
        out.insert("content".into(), json!(""));
        out.insert("contentHash".into(), json!(content_hash("")));
    }
    if e.is_empty() { Ok(out) } else { Err(e) }
}

/// The values a policy version keeps of the wording it froze. `editedBy` is the policy's own: whoever wrote THAT
/// wording, never the person replacing it.
pub fn policy_snapshot(values: &Map<String, Value>) -> Map<String, Value> {
    let content = values
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut out: Map<String, Value> = [
        "title",
        "slug",
        "category",
        "editedBy",
        "approvedBy",
        "approvedAt",
    ]
    .into_iter()
    .filter_map(|k| values.get(k).map(|v| (k.to_owned(), v.clone())))
    .collect();
    out.insert("contentHash".into(), json!(content_hash(&content)));
    out.insert("content".into(), json!(content));
    out
}

/// One wording of a policy in its history.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wording {
    pub id: String,
    pub version_no: usize,
    pub title: String,
    pub slug: String,
    pub content: String,
    pub content_hash: String,
    pub edited_by: String,
    /// Who published it; blank when nobody did.
    pub approved_by: String,
    pub created_at: String,
    pub is_current: bool,
}

/// Every wording a policy has had, oldest first, numbered from 1: the stored (superseded) ones by date, then the
/// live one as the newest. A stored wording without a fingerprint gets one from its content.
pub fn policy_history(mut stored: Vec<Wording>, mut current: Wording) -> Vec<Wording> {
    stored.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    for (i, w) in stored.iter_mut().enumerate() {
        w.version_no = i + 1;
        w.is_current = false;
        if w.content_hash.is_empty() {
            w.content_hash = content_hash(&w.content);
        }
    }
    current.version_no = stored.len() + 1;
    current.is_current = true;
    current.content_hash = content_hash(&current.content);
    stored.push(current);
    stored
}

/// Who a change notice reaches: each distinct address once (any letter case), blanks skipped, first name kept.
pub fn recipients(rows: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (email, name) in rows {
        let email = email.trim().to_lowercase();
        if email.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(e, _)| *e == email) {
            Some((_, n)) if n.is_empty() => n.clone_from(name),
            Some(_) => {}
            None => out.push((email, name.trim().to_owned())),
        }
    }
    out
}

// ---- Acceptances ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceInput {
    pub email: Option<String>,
    pub name: Option<String>,
    pub policy_ids: Option<Vec<String>>,
    pub method: Option<String>,
    pub surface: Option<String>,
    pub signed_name: Option<String>,
    pub organization: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct CleanAcceptance {
    pub email: String,
    pub name: String,
    pub policy_ids: Vec<String>,
    pub method: String,
    pub surface: String,
    pub signed_name: String,
    pub organization: String,
}

/// Who accepted, what, how and where. A consent needs the name it was signed with.
pub fn check_acceptance(input: &AcceptanceInput) -> Result<CleanAcceptance, FieldErrors> {
    let mut e = FieldErrors::new();
    let email = trimmed(input.email.as_ref()).to_lowercase();
    if email.is_empty() {
        e.insert("email".into(), "Email is required".into());
    } else if !is_grievance_email(&email) {
        e.insert("email".into(), "Enter a valid email address".into());
    }
    let mut ids: Vec<String> = Vec::new();
    for id in input.policy_ids.iter().flatten() {
        let id = id.trim();
        if !id.is_empty() && !ids.iter().any(|x| x == id) {
            ids.push(id.to_owned());
        }
    }
    if ids.is_empty() {
        e.insert(
            "policyIds".into(),
            "Select at least one policy to accept".into(),
        );
    }
    let method =
        one_of(input.method.as_ref(), ACCEPTANCE_METHODS).unwrap_or_else(|| "manual".into());
    let surface = one_of(input.surface.as_ref(), SURFACES).unwrap_or_else(|| "unknown".into());
    let signed_name = trimmed(input.signed_name.as_ref());
    if method == "consent" && signed_name.is_empty() {
        e.insert(
            "signedName".into(),
            "Type the name the consent is signed with".into(),
        );
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(CleanAcceptance {
        email,
        name: trimmed(input.name.as_ref()),
        policy_ids: ids,
        method,
        surface,
        signed_name,
        organization: trimmed(input.organization.as_ref()),
    })
}

/// "Has this person already agreed to this text?": the key an acceptance answers it with.
pub fn acceptance_key(policy: &str, hash: &str) -> String {
    format!("{policy}:{hash}")
}

// ---- Consent forms ----

pub const CONSENT_TITLE_MAX: usize = 160;
/// Judged on the text a signer reads.
pub const CONSENT_CONTENT_MIN: usize = 20;

/// A consent form's wording: a title of at most 160 characters and at least 20 characters of text.
pub fn check_consent(title: &str, content: &str) -> FieldErrors {
    let mut e = FieldErrors::new();
    let title = title.trim();
    if title.is_empty() {
        e.insert("title".into(), "Title is required".into());
    } else if chars(title) > CONSENT_TITLE_MAX {
        e.insert(
            "title".into(),
            "Title must be 160 characters or fewer".into(),
        );
    }
    let length = chars(crate::html::plain(content).trim());
    if length == 0 {
        e.insert("content".into(), "Consent text is required".into());
    } else if length < CONSENT_CONTENT_MIN {
        e.insert(
            "content".into(),
            "Consent text must be at least 20 characters".into(),
        );
    }
    e
}

// ---- Grievances ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
pub struct GrievanceInput {
    pub name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub support_ticket_ref: Option<String>,
    pub subject: Option<String>,
    pub description: Option<String>,
    pub raised_via: Option<String>,
}

/// What someone raised, checked the way the public grievance form checks it. A grievance that arrived by email
/// never had a phone field, so only then may the phone be blank. The support ticket is never required here: the
/// officer rejects a grievance without one, the intake does not drop it.
pub fn check_grievance(input: &GrievanceInput) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let name = trimmed(input.name.as_ref());
    let email = trimmed(input.email.as_ref()).to_lowercase();
    let phone = trimmed(input.phone.as_ref());
    let address = trimmed(input.address.as_ref());
    let reference = trimmed(input.support_ticket_ref.as_ref());
    let subject = trimmed(input.subject.as_ref());
    let description = trimmed(input.description.as_ref());
    let via =
        one_of(input.raised_via.as_ref(), GRIEVANCE_CHANNELS).unwrap_or_else(|| "portal".into());

    if name.is_empty() {
        e.insert("name".into(), "Name is required".into());
    } else if chars(&name) > 120 {
        e.insert("name".into(), "Name is too long".into());
    }
    if email.is_empty() {
        e.insert("email".into(), "Email is required".into());
    } else if !is_grievance_email(&email) {
        e.insert("email".into(), "Enter a valid email address".into());
    }
    if phone.is_empty() {
        if via != "email" {
            e.insert("phone".into(), "Phone is required".into());
        }
    } else if !grievance_phone_ok(&phone) {
        e.insert("phone".into(), "Enter a valid phone number".into());
    }
    if chars(&address) > 500 {
        e.insert("address".into(), "Address is too long".into());
    }
    if chars(&reference) > 60 {
        e.insert(
            "supportTicketRef".into(),
            "Support ticket reference is too long".into(),
        );
    }
    if subject.is_empty() {
        e.insert("subject".into(), "Subject is required".into());
    } else if chars(&subject) > 200 {
        e.insert("subject".into(), "Subject is too long".into());
    }
    if description.is_empty() {
        e.insert(
            "description".into(),
            "Please describe your grievance".into(),
        );
    } else if chars(&description) > 5000 {
        e.insert("description".into(), "Description is too long".into());
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(Map::from_iter([
        ("name".into(), json!(name)),
        ("email".into(), json!(email)),
        ("phone".into(), json!(phone)),
        ("address".into(), json!(address)),
        ("supportTicketRef".into(), json!(reference)),
        ("subject".into(), json!(subject)),
        ("description".into(), json!(description)),
        ("raisedVia".into(), json!(via)),
        ("status".into(), json!("received")),
    ]))
}

pub fn is_closed(status: &str) -> bool {
    matches!(status, "resolved" | "rejected")
}

/// When the grievance closed: stamped the first time it reaches resolved or rejected, kept while it stays closed,
/// cleared when it is reopened.
pub fn closed_at(status: &str, before: Option<&str>, now: &str) -> Option<String> {
    is_closed(status).then(|| before.filter(|b| !b.is_empty()).unwrap_or(now).to_owned())
}

/// The resolution note as kept: at most 5000 characters.
pub fn clip_resolution(note: &str) -> String {
    note.chars().take(RESOLUTION_MAX).collect()
}

// ---- Grievance officer ----

#[derive(Debug, Default, Deserialize)]
pub struct OfficerInput {
    pub name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
}

/// Name, email and phone are what gets published, so all three are required: a half-filled officer looks answered.
pub fn check_officer(input: &OfficerInput) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let name = trimmed(input.name.as_ref());
    let email = trimmed(input.email.as_ref()).to_lowercase();
    let phone = trimmed(input.phone.as_ref());
    let address = trimmed(input.address.as_ref());
    if name.is_empty() {
        e.insert("name".into(), "Name is required".into());
    } else if chars(&name) > 120 {
        e.insert("name".into(), "Name is too long".into());
    }
    if email.is_empty() {
        e.insert("email".into(), "Email is required".into());
    } else if chars(&email) > 200 {
        e.insert("email".into(), "Email is too long".into());
    } else if !is_grievance_email(&email) {
        e.insert("email".into(), "Enter a valid email address".into());
    }
    if phone.is_empty() {
        e.insert("phone".into(), "Phone is required".into());
    } else if chars(&phone) > 30 {
        e.insert("phone".into(), "Phone is too long".into());
    } else if !grievance_phone_ok(&phone) {
        e.insert("phone".into(), "Enter a valid phone number".into());
    }
    if chars(&address) > 500 {
        e.insert("address".into(), "Address is too long".into());
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(Map::from_iter([
        ("name".into(), json!(name)),
        ("email".into(), json!(email)),
        ("phone".into(), json!(phone)),
        ("address".into(), json!(address)),
    ]))
}

// ---- Appeals ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
pub struct AppealInput {
    pub subject: Option<String>,
    pub account: Option<String>,
    pub account_type: Option<String>,
    pub appellant_name: Option<String>,
    pub appellant_email: Option<String>,
    pub action: Option<String>,
    pub points: Option<f64>,
    pub remark: Option<String>,
    pub action_date: Option<String>,
    /// The MCP tool calls it `appealReason`: `reason` is the engine's own argument.
    #[schemars(skip)]
    pub reason: Option<String>,
    pub message: Option<String>,
}

/// An appeal as it is filed: what was decided, by whom it is appealed, a reason and a message. A points deduction
/// must be a deduction: a bonus cannot be appealed.
pub fn check_appeal(input: &AppealInput) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let subject = trimmed(input.subject.as_ref());
    let email = trimmed(input.appellant_email.as_ref()).to_lowercase();
    let message = trimmed(input.message.as_ref());
    let action = one_of(input.action.as_ref(), APPEAL_ACTIONS).unwrap_or_else(|| "other".into());
    let reason = one_of(input.reason.as_ref(), APPEAL_REASONS);
    if subject.is_empty() {
        e.insert("subject".into(), "Say what is being appealed".into());
    } else if chars(&subject) > 200 {
        e.insert("subject".into(), "Keep it under 200 characters".into());
    }
    if email.is_empty() {
        e.insert("appellantEmail".into(), "Email is required".into());
    } else if !is_grievance_email(&email) {
        e.insert(
            "appellantEmail".into(),
            "Enter a valid email address".into(),
        );
    }
    if reason.is_none() {
        e.insert("reason".into(), "Pick a reason for the appeal".into());
    }
    if message.is_empty() {
        e.insert("message".into(), "Tell us why in a few words".into());
    } else if chars(&message) > MESSAGE_MAX {
        e.insert(
            "message".into(),
            "Please keep it under 1000 characters".into(),
        );
    }
    if action == "deduction" && input.points.is_some_and(|p| p >= 0.0) {
        e.insert("points".into(), "Only a deduction can be appealed".into());
    }
    let date = trimmed(input.action_date.as_ref());
    if !date.is_empty() && !is_date(&date) {
        e.insert("actionDate".into(), "Invalid date".into());
    }
    if !e.is_empty() {
        return Err(e);
    }
    let mut out = Map::from_iter([
        ("subject".into(), json!(subject)),
        ("appellantEmail".into(), json!(email)),
        (
            "appellantName".into(),
            json!(trimmed(input.appellant_name.as_ref())),
        ),
        ("account".into(), json!(trimmed(input.account.as_ref()))),
        (
            "accountType".into(),
            json!(
                one_of(input.account_type.as_ref(), ACCOUNT_TYPES)
                    .unwrap_or_else(|| "customer".into())
            ),
        ),
        ("action".into(), json!(action)),
        ("remark".into(), json!(trimmed(input.remark.as_ref()))),
        ("reason".into(), json!(reason)),
        ("message".into(), json!(message)),
        ("status".into(), json!("pending")),
    ]);
    out.insert(
        "points".into(),
        input.points.map_or(Value::Null, |p| json!(p)),
    );
    out.insert(
        "actionDate".into(),
        if date.is_empty() {
            Value::Null
        } else {
            json!(date)
        },
    );
    Ok(out)
}

/// Accept or deny, with the note the person will read. Denying needs the reason; neither note may pass 1000
/// characters. Answers the status to store and the note.
pub fn check_decision(
    decision: &str,
    note: Option<&str>,
) -> Result<(&'static str, String), String> {
    let note = note.unwrap_or_default().trim().to_owned();
    if chars(&note) > NOTE_MAX {
        return Err("Please keep the note under 1000 characters".into());
    }
    match decision {
        "accept" => Ok(("accepted", note)),
        "deny" if note.is_empty() => Err("Say why the appeal is denied".into()),
        "deny" => Ok(("denied", note)),
        _ => Err("Choose to accept or deny the appeal".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(values: &[&str]) -> Vec<(String, String)> {
        values
            .iter()
            .map(|v| ((*v).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn wording(id: &str, created: &str, content: &str) -> Wording {
        Wording {
            id: id.into(),
            version_no: 0,
            title: "Terms".into(),
            slug: "terms".into(),
            content: content.into(),
            content_hash: String::new(),
            edited_by: String::new(),
            approved_by: String::new(),
            created_at: created.into(),
            is_current: false,
        }
    }

    #[test]
    fn numbers_count_up_and_are_never_reused() {
        assert_eq!(next_number("DOC", None), "DOC-000001");
        assert_eq!(next_number("DOC", Some("DOC-000041")), "DOC-000042");
        assert_eq!(next_number("CTR", Some("CTR-999999")), "CTR-1000000");
        // Something that is not a number of this kind starts the count.
        assert_eq!(next_number("GRV", Some("DOC-000007")), "GRV-000001");
        assert_eq!(number_of("APL", "APL-000123"), Some(123));
        assert_eq!(number_of("APL", "APL-12"), None);
        assert_eq!(number_of("APL", "APL-00012a"), None);
    }

    #[test]
    fn content_hash_is_sha256_hex() {
        assert_eq!(
            content_hash(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            content_hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn slugs_are_normalised_and_checked() {
        assert_eq!(normalise_slug("  Privacy Policy! "), "privacy-policy");
        assert_eq!(normalise_slug("--Terms & Conditions--"), "terms-conditions");
        assert_eq!(normalise_slug("!!!"), "");
        assert!(slug_ok("privacy-policy"));
        assert!(slug_ok("v2"));
        assert!(!slug_ok(""));
        assert!(!slug_ok("a--b"));
        assert!(!slug_ok("-a"));
        assert!(!slug_ok("Privacy"));
    }

    #[test]
    fn grievance_email_and_phone_shapes() {
        assert!(is_grievance_email("asha@acme.com"));
        assert!(!is_grievance_email("asha@acme.c"));
        assert!(!is_grievance_email("asha acme@acme.com"));
        assert!(!is_grievance_email("asha@acme"));
        assert!(!is_grievance_email(&format!(
            "{}@acme.com",
            "a".repeat(260)
        )));
        assert!(grievance_phone_ok("+91 98765 43210"));
        assert!(grievance_phone_ok("9876543210"));
        assert!(!grievance_phone_ok("12345"));
        assert!(!grievance_phone_ok("98765abc43"));
        assert!(!grievance_phone_ok("1234567890123456"));
    }

    #[test]
    fn a_document_needs_a_name_and_a_type() {
        let e = check_new_document(
            &DocumentInput {
                title: Some("  ".into()),
                ..Default::default()
            },
            &list(&["website", "other"]),
        )
        .unwrap_err();
        assert_eq!(e["title"], "Document name is required");
        let e = check_new_document(
            &DocumentInput {
                title: Some("NDA".into()),
                document_type: Some(String::new()),
                ..Default::default()
            },
            &list(&["website", "other"]),
        )
        .unwrap_err();
        assert_eq!(e["documentType"], "Document type is required");
        let ok = check_new_document(
            &DocumentInput {
                title: Some(" Mutual NDA ".into()),
                document_type: Some("Non-Disclosure Agreement (NDA)".into()),
                category: Some("nope".into()),
                ..Default::default()
            },
            &list(&["website", "other"]),
        )
        .unwrap();
        assert_eq!(ok["title"], "Mutual NDA");
        assert_eq!(ok["category"], "other");
        let e = check_document_edit(
            &DocumentInput {
                title: Some(" ".into()),
                ..Default::default()
            },
            &list(&["website", "other"]),
        )
        .unwrap_err();
        assert_eq!(e["title"], "Title is required");
        let edit = check_document_edit(
            &DocumentInput {
                content: Some("New words".into()),
                ..Default::default()
            },
            &list(&["website", "other"]),
        )
        .unwrap();
        assert_eq!(edit.len(), 1);
    }

    #[test]
    fn a_clone_is_a_copy_of_the_wording() {
        let values = Map::from_iter([
            ("title".into(), json!("Vendor Agreement")),
            ("documentType".into(), json!("Vendor Agreement")),
            ("content".into(), json!("Terms")),
            ("documentNo".into(), json!("DOC-000003")),
            ("signingStatus".into(), json!("signed")),
        ]);
        let copy = clone_values(&values);
        assert_eq!(copy["title"], "Copy of Vendor Agreement");
        assert_eq!(copy["content"], "Terms");
        assert!(!copy.contains_key("documentNo"));
        assert!(!copy.contains_key("signingStatus"));
    }

    #[test]
    fn contracts_check_their_status_and_dates() {
        let e = check_contract(
            &ContractInput::default(),
            true,
            &list(&["nda", "vendor", "customer", "other"]),
        )
        .unwrap_err();
        assert_eq!(e["title"], "Title is required");
        let e = check_contract(
            &ContractInput {
                title: Some("MSA".into()),
                status: Some("signed".into()),
                start_date: Some("2026-02-30".into()),
                ..Default::default()
            },
            true,
            &list(&["nda", "vendor", "customer", "other"]),
        )
        .unwrap_err();
        assert_eq!(e["status"], "Unknown contract status");
        assert_eq!(e["startDate"], "Invalid date");
        let ok = check_contract(
            &ContractInput {
                title: Some("MSA".into()),
                ..Default::default()
            },
            true,
            &list(&["nda", "vendor", "customer", "other"]),
        )
        .unwrap();
        assert_eq!(ok["status"], "draft");
        assert_eq!(ok["type"], "other");
        let edit = check_contract(
            &ContractInput {
                end_date: Some(String::new()),
                ..Default::default()
            },
            false,
            &list(&["nda", "vendor", "customer", "other"]),
        )
        .unwrap();
        assert_eq!(edit["endDate"], Value::Null);
        assert_eq!(status_after_signing("draft"), "active");
        assert_eq!(status_after_signing("sent-for-signature"), "active");
        assert_eq!(status_after_signing("archived"), "archived");
        assert_eq!(status_after_signing("expired"), "expired");
    }

    #[test]
    fn a_signature_needs_every_field() {
        let e = check_signature(&SignatureInput::default()).unwrap_err();
        assert_eq!(e["fullName"], "Full name is required");
        assert_eq!(e["designation"], "Designation is required");
        assert_eq!(e["initials"], "Initials are required");
        assert_eq!(e["signature"], "A signature is required");
        assert_eq!(e["method"], "Unknown signature method");
        let e = check_signature(&SignatureInput {
            full_name: Some("Asha Rao".into()),
            designation: Some("Director".into()),
            initials: Some("ABCDEFGHIJKLM".into()),
            method: Some("DRAW".into()),
            signature: Some(json!({ "id": "f1" })),
        })
        .unwrap_err();
        assert_eq!(e.len(), 1);
        assert_eq!(e["initials"], "Initials are at most 12 characters");
        let ok = check_signature(&SignatureInput {
            full_name: Some(" Asha Rao ".into()),
            designation: Some("Director".into()),
            initials: Some("AR".into()),
            method: Some("Type".into()),
            signature: Some(json!({ "id": "f1" })),
        })
        .unwrap();
        assert_eq!(ok.full_name, "Asha Rao");
        assert_eq!(ok.method, "type");
        assert_eq!(ok.file_id, "f1");
    }

    #[test]
    fn the_last_signature_locks_the_record() {
        let clean = CleanSignature {
            full_name: "Asha Rao".into(),
            designation: "Director".into(),
            initials: "AR".into(),
            method: "draw".into(),
            file_id: "f1".into(),
        };
        // Nobody asked yet: the signer adds their own row and that is everyone.
        let mut list = Vec::new();
        assert!(apply_signature(
            &mut list,
            "Asha@Acme.com",
            &clean,
            "2026-12-12T10:00:00Z"
        ));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].email, "asha@acme.com");
        // A counter-party still owed keeps it open; their own signature closes it.
        let mut list = vec![
            Signatory {
                email: "asha@acme.com".into(),
                ..Default::default()
            },
            Signatory {
                email: "ravi@vendor.in".into(),
                ..Default::default()
            },
        ];
        assert!(!apply_signature(
            &mut list,
            "asha@acme.com",
            &clean,
            "2026-12-12T10:00:00Z"
        ));
        assert_eq!(list.len(), 2);
        assert!(apply_signature(
            &mut list,
            "RAVI@vendor.in",
            &clean,
            "2026-12-12T11:00:00Z"
        ));
        assert_eq!(list[1].signed_at.as_deref(), Some("2026-12-12T11:00:00Z"));
        let values = Map::from_iter([(
            "signatories".into(),
            json!(serde_json::to_string(&list).unwrap()),
        )]);
        assert_eq!(signatories_of(&values), list);
        assert!(signatories_of(&Map::new()).is_empty());
    }

    #[test]
    fn policies_need_a_title_and_a_slug() {
        let e = check_policy(
            &PolicyInput {
                slug: Some("terms".into()),
                ..Default::default()
            },
            true,
            &list(&["privacy", "other"]),
        )
        .unwrap_err();
        assert_eq!(e["title"], "Title is required");
        let e = check_policy(
            &PolicyInput {
                title: Some("Terms".into()),
                slug: Some("!!!".into()),
                ..Default::default()
            },
            true,
            &list(&["privacy", "other"]),
        )
        .unwrap_err();
        assert_eq!(e["slug"], SLUG_MESSAGE);
        let ok = check_policy(
            &PolicyInput {
                title: Some("Privacy Policy".into()),
                content: Some("abc".into()),
                ..Default::default()
            },
            true,
            &list(&["privacy", "other"]),
        )
        .unwrap();
        assert_eq!(ok["slug"], "privacy-policy");
        assert_eq!(ok["status"], "draft");
        assert_eq!(audience(&ok), EVERYONE);
        assert_eq!(audience(&Map::new()), EVERYONE);
        assert_eq!(ok["contentHash"], content_hash("abc"));
        let edit = check_policy(
            &PolicyInput {
                sort_order: Some(f64::NAN),
                ..Default::default()
            },
            false,
            &list(&["privacy", "other"]),
        )
        .unwrap();
        assert_eq!(edit["sortOrder"], 0.0);
        assert!(!edit.contains_key("contentHash"));
    }

    #[test]
    fn a_policy_snapshot_keeps_its_own_author_and_fingerprint() {
        let values = Map::from_iter([
            ("title".into(), json!("Terms")),
            ("slug".into(), json!("terms")),
            ("content".into(), json!("v1 words")),
            ("editedBy".into(), json!("meera@acme.com")),
            ("status".into(), json!("published")),
        ]);
        let snap = policy_snapshot(&values);
        assert_eq!(snap["editedBy"], "meera@acme.com");
        assert_eq!(snap["contentHash"], content_hash("v1 words"));
        assert!(!snap.contains_key("status"));
    }

    #[test]
    fn the_history_ends_with_the_live_wording() {
        let history = policy_history(
            vec![
                wording("b", "2026-02-01T00:00:00Z", "v2"),
                wording("a", "2026-01-01T00:00:00Z", "v1"),
            ],
            wording("live", "2026-03-01T00:00:00Z", "v3"),
        );
        let numbers: Vec<(String, usize, bool)> = history
            .iter()
            .map(|w| (w.id.clone(), w.version_no, w.is_current))
            .collect();
        assert_eq!(
            numbers,
            vec![
                ("a".into(), 1, false),
                ("b".into(), 2, false),
                ("live".into(), 3, true)
            ]
        );
        assert_eq!(history[0].content_hash, content_hash("v1"));
        assert_eq!(history[2].content_hash, content_hash("v3"));
        // A policy nobody has edited has one version: itself.
        let one = policy_history(Vec::new(), wording("live", "2026-03-01T00:00:00Z", ""));
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].version_no, 1);
    }

    #[test]
    fn a_notice_reaches_each_person_once() {
        let rows = vec![
            ("Asha@acme.com".to_owned(), String::new()),
            ("asha@acme.com".to_owned(), "Asha Rao".to_owned()),
            (" ".to_owned(), "Nobody".to_owned()),
            ("ravi@acme.com".to_owned(), "Ravi".to_owned()),
        ];
        assert_eq!(
            recipients(&rows),
            vec![
                ("asha@acme.com".to_owned(), "Asha Rao".to_owned()),
                ("ravi@acme.com".to_owned(), "Ravi".to_owned())
            ]
        );
    }

    #[test]
    fn acceptances_need_someone_and_something() {
        let e = check_acceptance(&AcceptanceInput::default()).unwrap_err();
        assert_eq!(e["email"], "Email is required");
        assert_eq!(e["policyIds"], "Select at least one policy to accept");
        let e = check_acceptance(&AcceptanceInput {
            email: Some("asha@acme.com".into()),
            policy_ids: Some(vec!["p1".into()]),
            method: Some("consent".into()),
            ..Default::default()
        })
        .unwrap_err();
        assert_eq!(e["signedName"], "Type the name the consent is signed with");
        let ok = check_acceptance(&AcceptanceInput {
            email: Some(" Asha@Acme.com ".into()),
            policy_ids: Some(vec!["p1".into(), "p1".into(), " ".into(), "p2".into()]),
            method: Some("nope".into()),
            surface: Some("app".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(ok.email, "asha@acme.com");
        assert_eq!(ok.policy_ids, vec!["p1".to_owned(), "p2".to_owned()]);
        assert_eq!(ok.method, "manual");
        assert_eq!(ok.surface, "app");
    }

    #[test]
    fn consent_wording_rules() {
        let e = check_consent("", "");
        assert_eq!(e["title"], "Title is required");
        assert_eq!(e["content"], "Consent text is required");
        let e = check_consent(&"x".repeat(161), "too short");
        assert_eq!(e["title"], "Title must be 160 characters or fewer");
        assert_eq!(e["content"], "Consent text must be at least 20 characters");
        assert!(
            check_consent(
                "Partner consent",
                "The partner agrees to the listing rules."
            )
            .is_empty()
        );
    }

    #[test]
    fn grievances_are_checked_like_the_public_form() {
        let e = check_grievance(&GrievanceInput::default()).unwrap_err();
        assert_eq!(e["name"], "Name is required");
        assert_eq!(e["email"], "Email is required");
        assert_eq!(e["phone"], "Phone is required");
        assert_eq!(e["subject"], "Subject is required");
        assert_eq!(e["description"], "Please describe your grievance");
        let base = GrievanceInput {
            name: Some("Asha".into()),
            email: Some("asha@acme".into()),
            phone: Some("12345".into()),
            subject: Some("Refund".into()),
            description: Some("Not refunded".into()),
            support_ticket_ref: Some("x".repeat(61)),
            ..Default::default()
        };
        let e = check_grievance(&base).unwrap_err();
        assert_eq!(e["email"], "Enter a valid email address");
        assert_eq!(e["phone"], "Enter a valid phone number");
        assert_eq!(
            e["supportTicketRef"],
            "Support ticket reference is too long"
        );
        // By email there was never a phone to give.
        let ok = check_grievance(&GrievanceInput {
            email: Some("Asha@Acme.com".into()),
            phone: Some(String::new()),
            support_ticket_ref: None,
            raised_via: Some("email".into()),
            ..base
        })
        .unwrap();
        assert_eq!(ok["email"], "asha@acme.com");
        assert_eq!(ok["status"], "received");
        assert_eq!(ok["raisedVia"], "email");
    }

    #[test]
    fn a_grievance_closes_once_and_reopens_cleanly() {
        let now = "2026-12-12T10:00:00Z";
        assert_eq!(closed_at("resolved", None, now).as_deref(), Some(now));
        assert_eq!(
            closed_at("rejected", Some("2026-12-01T09:00:00Z"), now).as_deref(),
            Some("2026-12-01T09:00:00Z")
        );
        assert_eq!(
            closed_at("in-review", Some("2026-12-01T09:00:00Z"), now),
            None
        );
        assert_eq!(clip_resolution(&"a".repeat(6000)).len(), RESOLUTION_MAX);
    }

    #[test]
    fn the_officer_needs_what_is_published() {
        let e = check_officer(&OfficerInput::default()).unwrap_err();
        assert_eq!(e["name"], "Name is required");
        assert_eq!(e["email"], "Email is required");
        assert_eq!(e["phone"], "Phone is required");
        let e = check_officer(&OfficerInput {
            name: Some("Priya Sharma".into()),
            email: Some("priya@".into()),
            phone: Some("call me".into()),
            address: Some("x".repeat(501)),
        })
        .unwrap_err();
        assert_eq!(e["email"], "Enter a valid email address");
        assert_eq!(e["phone"], "Enter a valid phone number");
        assert_eq!(e["address"], "Address is too long");
        let ok = check_officer(&OfficerInput {
            name: Some("Priya Sharma".into()),
            email: Some("Grievance@Acme.com".into()),
            phone: Some("+91 98765 43210".into()),
            address: None,
        })
        .unwrap();
        assert_eq!(ok["email"], "grievance@acme.com");
        assert_eq!(ok["address"], "");
    }

    #[test]
    fn appeals_need_a_reason_and_a_message() {
        let e = check_appeal(&AppealInput::default()).unwrap_err();
        assert_eq!(e["subject"], "Say what is being appealed");
        assert_eq!(e["reason"], "Pick a reason for the appeal");
        assert_eq!(e["message"], "Tell us why in a few words");
        let e = check_appeal(&AppealInput {
            subject: Some("Late cancellation".into()),
            appellant_email: Some("asha@acme.com".into()),
            reason: Some("incorrect".into()),
            message: Some("x".repeat(1001)),
            action: Some("deduction".into()),
            points: Some(5.0),
            ..Default::default()
        })
        .unwrap_err();
        assert_eq!(e["message"], "Please keep it under 1000 characters");
        assert_eq!(e["points"], "Only a deduction can be appealed");
        let ok = check_appeal(&AppealInput {
            subject: Some("Late cancellation".into()),
            appellant_email: Some("asha@acme.com".into()),
            reason: Some("wont-happen-again".into()),
            message: Some("I was ill".into()),
            action: Some("deduction".into()),
            points: Some(-20.0),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(ok["status"], "pending");
        assert_eq!(ok["points"], -20.0);
    }

    #[test]
    fn a_denial_needs_its_reason() {
        assert_eq!(
            check_decision("accept", None),
            Ok(("accepted", String::new()))
        );
        assert_eq!(
            check_decision("deny", Some("  ")),
            Err("Say why the appeal is denied".into())
        );
        assert_eq!(
            check_decision("deny", Some(" Repeated ")),
            Ok(("denied", "Repeated".into()))
        );
        assert_eq!(
            check_decision("accept", Some(&"x".repeat(1001))),
            Err("Please keep the note under 1000 characters".into())
        );
        assert!(check_decision("maybe", None).is_err());
    }
}
