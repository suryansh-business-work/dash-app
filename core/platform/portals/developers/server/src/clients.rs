//! API clients: the apps and partners that call the API. A client is made together with its first key; suspending it
//! stops all its keys until it is active again, revoking it ends them for good.

use crate::catalogue::SCOPES;
use crate::common::{CLIENTS, known, live, text, today};
use crate::issue::{self, KeyBody};
use crate::keys::{check_expiry, check_scopes};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::{FieldErrors, is_email};
use serde::Deserialize;
use serde_json::{Map, Value, json};

const MAX_PER_MINUTE: i64 = 6000;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientBody {
    pub name: String,
    pub owner: String,
    pub contact_email: String,
    pub environment: String,
    pub scopes: Vec<String>,
    pub rate_limit: Option<i64>,
    pub notes: String,
    /// The last day of its first key.
    pub expires_on: Option<String>,
    pub version: Option<i64>,
}

/// The values of the form, or every field that is wrong.
fn checked(body: &ClientBody) -> Result<Map<String, Value>, FieldErrors> {
    let mut wrong = FieldErrors::new();
    let name = body.name.trim();
    if !(1..=80).contains(&name.chars().count()) {
        wrong.insert(
            "name".into(),
            "Name the client, in 1 to 80 characters.".into(),
        );
    }
    let email = body.contact_email.trim();
    if !email.is_empty() && !is_email(email) {
        wrong.insert(
            "contactEmail".into(),
            "Enter an email address like name@example.com.".into(),
        );
    }
    if !["sandbox", "production"].contains(&body.environment.as_str()) {
        wrong.insert("environment".into(), "Choose sandbox or production.".into());
    }
    let scopes = check_scopes(Some(&body.scopes)).unwrap_or_else(|e| {
        wrong.insert("scopes".into(), e);
        Vec::new()
    });
    let limit = body.rate_limit.unwrap_or(crate::api::PER_MINUTE);
    if !(1..=MAX_PER_MINUTE).contains(&limit) {
        wrong.insert(
            "rateLimit".into(),
            format!("Use 1 to {MAX_PER_MINUTE} requests per minute."),
        );
    }
    if let Err(e) = check_expiry(body.expires_on.as_deref(), &today()) {
        wrong.insert("expiresOn".into(), e);
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    let mut v = Map::new();
    v.insert("name".into(), json!(name));
    v.insert("owner".into(), json!(body.owner.trim()));
    v.insert("contactEmail".into(), json!(email));
    v.insert("environment".into(), json!(body.environment));
    v.insert("scopes".into(), json!(scopes));
    v.insert("rateLimit".into(), json!(limit));
    v.insert("notes".into(), json!(body.notes.trim()));
    Ok(v)
}

/// Makes a client and its first key. Answers the client, the key's record and the raw key (shown once).
pub async fn create(
    records: &Records,
    org: &str,
    body: &ClientBody,
    actor: &Actor,
) -> ApiResult<(RecordView, RecordView, String)> {
    let mut values = checked(body).map_err(ApiError::invalid)?;
    values.insert("status".into(), json!("active"));
    let client = records.create(org, CLIENTS, &values, None, actor).await?;
    let key = KeyBody {
        name: body.name.trim().chars().take(76).collect::<String>() + " key",
        client: Some(client.id.clone()),
        scopes: Some(crate::common::words(&client.values, "scopes")),
        expires_on: body.expires_on.clone(),
        notes: None,
        records: crate::records::Access::new(),
    };
    match issue::create(records, org, &key, actor).await {
        Ok((key, secret)) => Ok((client, key, secret)),
        Err(e) => {
            // A client without its key is half a job: take it away, so the same form can be sent again.
            let _ = records
                .set_deleted(org, CLIENTS, &client.id, true, None, actor)
                .await;
            Err(e)
        }
    }
}

fn gone() -> ApiError {
    ApiError::not_found("There is no API client like that.")
}

async fn save(
    records: &Records,
    org: &str,
    current: &RecordView,
    values: &Map<String, Value>,
    version: i64,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let values = known(records, CLIENTS, values)?;
    match records
        .update(org, CLIENTS, &current.id, &values, version, actor)
        .await?
    {
        Outcome::Done(r) => Ok(r),
        Outcome::NotFound => Err(gone()),
        Outcome::Conflict(now) => Err(ApiError::conflict(now.json())),
    }
}

/// Changes what a client is called and may do. Its keys follow at once.
pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    body: &ClientBody,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let current = live(records, org, CLIENTS, id).await?.ok_or_else(gone)?;
    let new = checked(body).map_err(ApiError::invalid)?;
    let mut values = current.values.clone();
    values.extend(new);
    let version = body.version.unwrap_or(current.version);
    save(records, org, &current, &values, version, actor).await
}

/// active, suspended or revoked. A revoked client stays revoked, and its keys end with it.
pub async fn set_status(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    if !["active", "suspended", "revoked"].contains(&status) {
        return Err(ApiError::bad_request(
            "Choose active, suspended or revoked.",
        ));
    }
    let current = live(records, org, CLIENTS, id).await?.ok_or_else(gone)?;
    if text(&current.values, "status") == "revoked" {
        return Err(ApiError::bad_request(
            "This client was revoked for good. Make a new one.",
        ));
    }
    let mut values = current.values.clone();
    values.insert("status".into(), json!(status));
    let saved = save(records, org, &current, &values, current.version, actor).await?;
    if status == "revoked" {
        issue::revoke_all_of(records, org, id, actor).await?;
    }
    Ok(saved)
}

/// A client as AI apps see it.
pub fn view(c: &RecordView) -> Value {
    let v = &c.values;
    json!({
        "id": c.id, "name": v.get("name"), "owner": v.get("owner"), "environment": v.get("environment"),
        "status": v.get("status"), "scopes": v.get("scopes"), "rateLimit": v.get("rateLimit"),
        "lastSuccessAt": v.get("lastSuccessAt"), "lastFailureAt": v.get("lastFailureAt"), "lastError": v.get("lastError"),
    })
}

/// Scopes of older records that open nothing any more.
pub fn old_scopes(values: &Map<String, Value>) -> Vec<String> {
    let mut all = crate::common::words(values, "scopes");
    all.retain(|s| !SCOPES.iter().any(|(id, ..)| id == s));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wrong_field_of_a_client_is_named() {
        let wrong = checked(&ClientBody {
            contact_email: "nope".into(),
            scopes: vec!["admin".into()],
            rate_limit: Some(0),
            expires_on: Some("2001-01-01".into()),
            ..ClientBody::default()
        })
        .unwrap_err();
        let mut names: Vec<&str> = wrong.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "contactEmail",
                "environment",
                "expiresOn",
                "name",
                "rateLimit",
                "scopes"
            ]
        );
    }

    #[test]
    fn scopes_that_open_nothing_are_found() {
        let v = json!({ "scopes": ["read", "admin"] });
        assert_eq!(old_scopes(v.as_object().unwrap()), ["admin"]);
    }
}
