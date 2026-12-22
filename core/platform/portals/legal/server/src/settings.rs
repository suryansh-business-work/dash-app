//! How the organization runs Legal: which ways of signing it takes, how long people have, when reminders and
//! renewal warnings go out, who is alerted, and which public pages are open. One record; nothing saved means the
//! defaults below.

use crate::routes::{find_one, manager, save, viewer};
use crate::rules::{SIGNATURE_METHODS, is_grievance_email, text};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const MODULE: &str = "legal-settings";
/// Settings that are lists, kept one on each line.
const LISTS: [&str; 4] = [
    "alertEmails",
    "detailsReasons",
    "blockedWords",
    "allowedDomains",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Settings {
    pub allow_draw: bool,
    pub allow_type: bool,
    pub allow_upload: bool,
    /// Days people have to sign or accept what they were sent (1 to 365).
    pub expiry_days: i64,
    /// Remind people who have not signed every so many days; 0 never reminds.
    pub reminder_days: i64,
    /// Days before a contract's end its owner is told (1 to 365).
    pub renewal_days: i64,
    /// Email addresses told about new grievances, appeals and requests.
    pub alert_emails: Vec<String>,
    /// Email people what they accepted.
    pub receipts: bool,
    /// Publish the published policies and the grievance officer for anyone to read.
    pub public_pages: bool,
    pub public_grievances: bool,
    pub public_appeals: bool,
    pub public_requests: bool,
    pub public_reports: bool,
    /// Reasons to report content that must come with details, besides `other` (values of the list `report-reasons`).
    pub details_reasons: Vec<String>,
    /// Words and phrases a listing may not hold, besides the ones every check knows.
    pub blocked_words: Vec<String>,
    /// Sites a listing may link to, with everything under them (`shop.example.com`).
    pub allowed_domains: Vec<String>,
    /// Let the AI read the text of a listing as well, for what the rules cannot see.
    pub check_with_ai: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_draw: true,
            allow_type: true,
            allow_upload: true,
            expiry_days: 30,
            reminder_days: 3,
            renewal_days: 30,
            alert_emails: Vec::new(),
            receipts: true,
            public_pages: false,
            public_grievances: false,
            public_appeals: false,
            public_requests: false,
            public_reports: false,
            details_reasons: Vec::new(),
            blocked_words: Vec::new(),
            allowed_domains: Vec::new(),
            check_with_ai: false,
        }
    }
}

impl Settings {
    /// What is saved, with the default of everything that is not.
    fn of(record: Option<&RecordView>) -> Self {
        let mut v = record.map(|r| r.values.clone()).unwrap_or_default();
        v.retain(|_, x| !x.is_null());
        for key in LISTS {
            let lines = text(&v, key).unwrap_or_default();
            v.insert(key.into(), lines.lines().collect());
        }
        for key in ["expiryDays", "reminderDays", "renewalDays"] {
            if let Some(n) = v.get(key).and_then(Value::as_f64) {
                v.insert(key.into(), json!(n.round() as i64));
            }
        }
        serde_json::from_value(Value::Object(v)).unwrap_or_default()
    }

    /// The ways of signing people may choose from.
    pub fn methods(&self) -> Vec<&'static str> {
        SIGNATURE_METHODS
            .iter()
            .zip([self.allow_draw, self.allow_type, self.allow_upload])
            .filter_map(|(m, on)| on.then_some(*m))
            .collect()
    }

    /// Whether any page is open to people who are not signed in.
    pub fn any_public(&self) -> bool {
        self.public_pages
            || self.public_grievances
            || self.public_appeals
            || self.public_requests
            || self.public_reports
    }

    fn check(mut self) -> Result<Self, FieldErrors> {
        let mut e = FieldErrors::new();
        if self.methods().is_empty() {
            e.insert(
                "allowDraw".into(),
                "Allow at least one way of signing".into(),
            );
        }
        for (key, n, least) in [
            ("expiryDays", self.expiry_days, 1),
            ("reminderDays", self.reminder_days, 0),
            ("renewalDays", self.renewal_days, 1),
        ] {
            if !(least..=365).contains(&n) {
                e.insert(key.into(), format!("Enter {least} to 365 days"));
            }
        }
        let mut emails: Vec<String> = Vec::new();
        for raw in &self.alert_emails {
            let email = raw.trim().to_lowercase();
            if email.is_empty() || emails.contains(&email) {
                continue;
            }
            if !is_grievance_email(&email) {
                let message = format!("{email} is not an email address");
                e.insert("alertEmails".into(), message);
            }
            emails.push(email);
        }
        if emails.len() > 20 {
            e.insert("alertEmails".into(), "List at most 20 addresses".into());
        }
        self.alert_emails = emails;
        for (key, list, most) in [
            ("blockedWords", &mut self.blocked_words, 200),
            ("allowedDomains", &mut self.allowed_domains, 100),
        ] {
            list.iter_mut().for_each(|w| *w = w.trim().to_lowercase());
            list.retain(|w| !w.is_empty());
            list.dedup();
            if list.len() > most {
                e.insert(key.into(), format!("List at most {most}"));
            }
            if list.iter().any(|w| w.chars().count() > 80) {
                e.insert(key.into(), "Keep each to 80 characters".into());
            }
        }
        self.details_reasons.retain(|r| !r.trim().is_empty());
        if self.details_reasons.len() > 100 {
            e.insert("detailsReasons".into(), "Choose at most 100".into());
        }
        if e.is_empty() { Ok(self) } else { Err(e) }
    }

    fn values(&self) -> Map<String, Value> {
        let mut v = match json!(self) {
            Value::Object(v) => v,
            _ => Map::new(),
        };
        v.insert("name".into(), json!("Legal settings"));
        for (key, lines) in LISTS.iter().zip([
            &self.alert_emails,
            &self.details_reasons,
            &self.blocked_words,
            &self.allowed_domains,
        ]) {
            v.insert((*key).into(), json!(lines.join("\n")));
        }
        v
    }
}

pub async fn read(records: &Records, org: &str) -> ApiResult<Settings> {
    Ok(Settings::of(find_one(records, org, MODULE).await?.as_ref()))
}

/// Where the organization's public legal pages are.
pub fn public_url(org: &str) -> String {
    format!("{}/p/{org}", portal_engine::config::portal_url("legal"))
}

fn answer(record: Option<&RecordView>, org: &str) -> Value {
    json!({
        "settings": Settings::of(record),
        "version": record.map(|r| r.version),
        "publicUrl": public_url(org),
    })
}

pub async fn show(records: &Records, org: &str) -> ApiResult<Value> {
    Ok(answer(find_one(records, org, MODULE).await?.as_ref(), org))
}

pub async fn store(
    records: &Records,
    org: &str,
    by: &str,
    settings: Settings,
    version: Option<i64>,
) -> ApiResult<Value> {
    let values = settings.check().map_err(ApiError::invalid)?.values();
    let saved = match find_one(records, org, MODULE).await? {
        Some(now) => save(records, org, MODULE, &now, values, version, by).await?,
        None => {
            let actor = Actor::person(by);
            records.create(org, MODULE, &values, None, &actor).await?
        }
    };
    Ok(answer(Some(&saved), org))
}

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(show(&state.records, &org).await?))
}

#[derive(Deserialize)]
pub struct Body {
    settings: Settings,
    version: Option<i64>,
}

pub async fn put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Body>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let saved = store(&state.records, &org, &by, body.settings, body.version).await?;
    Ok(Json(saved))
}
