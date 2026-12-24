//! Who asks, for which organization, and the small steps every part of the AI portal takes with records. A [`Desk`]
//! comes from a signed-in request (as an axum extractor) or from an MCP call, so a route and a tool run the same code
//! under the same rules.

use crate::limits::Settings;
use crate::stats;
use crate::util::{iso, now_ms, range_days, text};
use axum::extract::{FromRequestParts, Path};
use axum::http::StatusCode;
use axum::http::request::Parts;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::mcp::ToolCall;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value};
use std::collections::HashMap;

pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const ADMINS_ONLY: &str = "Only an owner or admin of this organization can do this.";

/// One person (or the operator over MCP) working in one organization.
#[derive(Clone)]
pub struct Desk {
    pub records: Records,
    pub org: String,
    pub email: String,
    /// A platform admin or the operator: may also change their own allowance.
    pub platform: bool,
    /// An owner or admin of the organization, or above.
    pub manages: bool,
    /// The `{id}` of the address, when it has one.
    pub id: String,
    /// The organization as people read it.
    pub org_name: String,
    /// The portals this person may open there; none for the operator.
    pub portals: Vec<String>,
}

/// Any member of the organization; a bare [`Desk`] in a handler is for owners and admins only.
pub struct Member(pub Desk);

impl FromRequestParts<AppState> for Member {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let Path(params) = Path::<HashMap<String, String>>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::not_found("Not found."))?;
        let slug = params.get("org").map_or("", String::as_str);
        let (user, access) = state.org(&parts.headers, slug).await?;
        Ok(Self(Desk {
            records: state.records.clone(),
            org: slug.to_owned(),
            manages: !limited(&user, &access),
            platform: user.admin,
            email: user.email.to_lowercase(),
            id: params.get("id").cloned().unwrap_or_default(),
            org_name: access.name,
            portals: access.portals,
        }))
    }
}

impl FromRequestParts<AppState> for Desk {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let Member(desk) = Member::from_request_parts(parts, state).await?;
        desk.managers_only()?;
        Ok(desk)
    }
}

/// The days a report covers.
pub struct Window {
    pub days: i64,
    pub since: i64,
    pub now: i64,
    pub settings: Settings,
}

impl Window {
    /// Every day of the window, oldest first, in the organization's time zone.
    pub fn daily(&self, calls: &[&stats::Call]) -> Vec<stats::Day> {
        let offset = self.settings.utc_offset_minutes;
        stats::daily(
            calls,
            &stats::day_keys(self.since, self.now, offset),
            offset,
        )
    }
}

impl Desk {
    /// The desk of an MCP call: the signed-in person with their role, or the operator.
    pub fn of(call: &ToolCall) -> Self {
        let person = call.person.as_deref();
        Self {
            records: call.state.records.clone(),
            org: call.org.clone(),
            email: person.map_or_else(|| call.actor.email.clone(), |p| p.user.email.to_lowercase()),
            platform: person.is_none_or(|p| p.user.admin),
            manages: person.is_none_or(|p| p.manages()),
            id: String::new(),
            org_name: person.map_or_else(|| call.org.clone(), |p| p.access.name.clone()),
            portals: person.map_or_else(Vec::new, |p| p.access.portals.clone()),
        }
    }

    /// The desk of work that goes on without a request, for somebody who started it: `[org, email, org name, id]`.
    pub fn background(records: &Records, [org, email, org_name, id]: [&str; 4]) -> Self {
        Self {
            records: records.clone(),
            org: org.to_owned(),
            email: email.to_owned(),
            platform: false,
            manages: true,
            id: id.to_owned(),
            org_name: org_name.to_owned(),
            portals: Vec::new(),
        }
    }

    /// The same desk with another record in hand.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn managers_only(&self) -> ApiResult<()> {
        if self.manages {
            Ok(())
        } else {
            Err(ApiError::forbidden(ADMINS_ONLY))
        }
    }

    pub fn actor(&self) -> Actor {
        Actor::person(&self.email)
    }

    pub async fn every(&self, module: &str) -> ApiResult<Vec<RecordView>> {
        self.records.all(&self.org, module, &Map::new()).await
    }

    /// The record of the address, if it is still there; `what` names it when it is not.
    pub async fn one(&self, module: &str, what: &str) -> ApiResult<RecordView> {
        self.records
            .get(&self.org, module, &self.id)
            .await?
            .filter(|r| r.deleted_at.is_none())
            .ok_or_else(|| ApiError::not_found(format!("That {what} no longer exists.")))
    }

    pub async fn create(&self, module: &str, values: &Map<String, Value>) -> ApiResult<RecordView> {
        self.records
            .create(&self.org, module, values, None, &self.actor())
            .await
    }

    /// Write `changes` over a record's current values (the engine replaces all values on update).
    pub async fn patch(
        &self,
        module: &str,
        current: &RecordView,
        changes: Map<String, Value>,
    ) -> ApiResult<RecordView> {
        let mut values = current.values.clone();
        values.extend(changes);
        let saved = self
            .records
            .update(
                &self.org,
                module,
                &current.id,
                &values,
                current.version,
                &self.actor(),
            )
            .await?;
        match saved {
            Outcome::Done(v) => Ok(v),
            Outcome::Conflict(_) => Err(clash(
                "This record was changed a moment ago. Reload it and try again.",
            )),
            Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
        }
    }

    pub async fn limit_settings(&self) -> ApiResult<Settings> {
        limit_settings(&self.records, &self.org).await
    }

    /// The last `days` days (1 to 90, else 30) up to now.
    pub async fn window(&self, days: Option<f64>) -> ApiResult<Window> {
        let days = range_days(days, 30, 90);
        let now = now_ms();
        Ok(Window {
            days,
            since: now - days * DAY_MS,
            now,
            settings: self.limit_settings().await?,
        })
    }
}

/// The organization's settings record: the one named "default", else the first.
pub async fn settings_record(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    let mut all = records.all(org, "limit-settings", &Map::new()).await?;
    let named = |r: &RecordView| text(&r.values, "name").as_deref() == Some("default");
    let at = all.iter().position(named).unwrap_or(0);
    Ok((at < all.len()).then(|| all.swap_remove(at)))
}

/// Its values; none when nobody saved settings yet.
pub async fn settings_values(records: &Records, org: &str) -> ApiResult<Map<String, Value>> {
    let rec = settings_record(records, org).await?;
    Ok(rec.map(|r| r.values).unwrap_or_default())
}

pub async fn limit_settings(records: &Records, org: &str) -> ApiResult<Settings> {
    Ok(Settings::from_values(Some(
        &settings_values(records, org).await?,
    )))
}

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub fn clash(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

pub fn invalid(errors: Map<String, Value>) -> ApiError {
    let fields: FieldErrors = errors
        .into_iter()
        .map(|(k, v)| (k, v.as_str().unwrap_or_default().to_owned()))
        .collect();
    ApiError::invalid(fields)
}

/// Refused because of one field.
pub fn bad_field(key: &str, why: impl Into<String>) -> ApiError {
    invalid(Map::from_iter([(
        key.to_owned(),
        Value::String(why.into()),
    )]))
}

/// The field errors as a refusal; nothing when there are none.
pub fn checked(errors: Map<String, Value>) -> ApiResult<()> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(invalid(errors))
    }
}

pub fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// `days` of a query string.
pub fn days_of(q: &HashMap<String, String>) -> Option<f64> {
    q.get("days").and_then(|d| d.parse().ok())
}

/// A query value, trimmed; None when absent or blank.
pub fn pick<'a>(q: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    q.get(key).map(|v| v.trim()).filter(|v| !v.is_empty())
}

/// The moment now, as records keep it.
pub fn now_iso() -> String {
    iso(now_ms())
}
