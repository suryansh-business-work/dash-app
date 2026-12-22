//! Small helpers every part of the portal uses: reading values, who may do what, and changing a record safely.

use axum::http::{HeaderMap, StatusCode};
use mongodb::bson::{Bson, DateTime};
use mongodb::error::{Error, ErrorKind, WriteFailure};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value};

pub type Values = Map<String, Value>;

pub fn text<'a>(v: &'a Values, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn float(v: &Values, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

#[allow(clippy::cast_possible_truncation)]
pub fn int(v: &Values, key: &str) -> i64 {
    float(v, key).unwrap_or(0.0) as i64
}

pub fn list(v: &Values, key: &str) -> Vec<String> {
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

pub fn now() -> String {
    iso(DateTime::now())
}

pub fn iso(at: DateTime) -> String {
    at.try_to_rfc3339_string().unwrap_or_default()
}

pub fn days_ago(days: i64) -> DateTime {
    DateTime::from_millis(DateTime::now().timestamp_millis() - days * 86_400_000)
}

/// A number MongoDB stored in any of its kinds.
pub fn number(v: Option<&Bson>) -> i64 {
    match v {
        Some(Bson::Int32(n)) => i64::from(*n),
        Some(Bson::Int64(n)) => *n,
        #[allow(clippy::cast_possible_truncation)]
        Some(Bson::Double(n)) => *n as i64,
        _ => 0,
    }
}

/// An error on one field, as a form shows it.
pub fn field(name: &str, message: impl Into<String>) -> ApiError {
    let message = message.into();
    let mut out = ApiError::invalid(FieldErrors::from([(name.to_owned(), message.clone())]));
    // A CI log shows only the message, so it says what is wrong too.
    out.message = message;
    out
}

pub fn busy(message: &str) -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, message)
}

pub fn is_duplicate(e: &Error) -> bool {
    matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
}

/// Who asks: an email, whether they manage the organization (its owners and admins, and the platform team), and
/// whether they are of the platform team itself (the end to end and stress tests are for them alone).
#[derive(Debug, Clone)]
pub struct Who {
    pub email: String,
    pub manages: bool,
    pub platform: bool,
}

impl Who {
    /// An operator's AI client works for the platform team.
    pub fn operator(email: &str) -> Self {
        Self {
            email: email.to_owned(),
            manages: true,
            platform: true,
        }
    }

    pub fn actor(&self) -> Actor {
        Actor::person(&self.email)
    }

    pub fn must_manage(&self, what: &str) -> ApiResult<()> {
        if self.manages {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "Only an owner or admin can {what}."
            )))
        }
    }

    pub fn must_be_platform(&self, what: &str) -> ApiResult<()> {
        if self.platform {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "Only the platform team can {what}."
            )))
        }
    }

    /// The person who made `record`, or an owner or admin.
    pub fn must_own(&self, record: &RecordView, what: &str) -> ApiResult<()> {
        if self.manages || record.created_by == self.email {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "Only the person who started it, an owner or an admin can {what}."
            )))
        }
    }
}

pub async fn who(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    let (user, access) = s.org(headers, org).await?;
    Ok(Who {
        manages: user.admin || matches!(access.role.as_str(), "owner" | "admin"),
        platform: user.admin,
        email: user.email,
    })
}

/// A record that is there and not deleted.
pub async fn live(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| {
            let name = records.module(module).map_or("record", |m| &m.singular);
            ApiError::not_found(format!("{name} not found."))
        })
}

/// Refuses an assignee who cannot open this portal. Empty is nobody.
pub async fn must_be_staff(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    if email.is_empty() || records.staff().is_staff(org, email).await? {
        Ok(())
    } else {
        Err(field(
            "assignee",
            "Choose someone who can open Tests in this organization.",
        ))
    }
}

/// Changes a record through `edit`, again when someone else changed it meanwhile. For the portal's own figures, where
/// the newest values win field by field; a person's edit carries the version they saw instead.
pub async fn change(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    actor: &Actor,
    edit: impl Fn(&mut Values),
) -> ApiResult<RecordView> {
    for _ in 0..10 {
        let current = live(records, org, module, id).await?;
        let mut values = current.values.clone();
        edit(&mut values);
        if values == current.values {
            return Ok(current);
        }
        match records
            .update(org, module, id, &values, current.version, actor)
            .await?
        {
            Outcome::Done(r) => return Ok(r),
            Outcome::Conflict(_) => {}
            Outcome::NotFound => break,
        }
    }
    live(records, org, module, id).await?;
    Err(busy("Many people are changing this now. Try again."))
}

/// The answer of a person's edit that carries the version they saw.
pub fn done(outcome: Outcome) -> ApiResult<RecordView> {
    match outcome {
        Outcome::Done(r) => Ok(r),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
        Outcome::NotFound => Err(ApiError::not_found("It was deleted meanwhile.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_are_read_without_surprises() {
        let v = json!({ "t": "x", "n": 2.9, "l": ["a", 1, "b"] });
        let v = v.as_object().unwrap();
        assert_eq!((text(v, "t"), text(v, "n")), ("x", ""));
        assert_eq!((int(v, "n"), int(v, "t")), (2, 0));
        assert_eq!(list(v, "l"), ["a", "b"]);
        assert!(list(v, "none").is_empty());
        assert_eq!(number(Some(&Bson::Int32(1))), 1);
        assert_eq!(number(Some(&Bson::Int64(2))), 2);
        assert_eq!(number(Some(&Bson::Double(3.2))), 3);
        assert_eq!(number(None), 0);
        let e = field("run", "Say which.");
        assert_eq!(e.message, "Say which.");
        assert_eq!(e.extra.unwrap().1, json!({ "run": "Say which." }));
    }
}
