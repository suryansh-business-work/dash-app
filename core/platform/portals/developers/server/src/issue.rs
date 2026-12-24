//! Making, rotating and revoking keys. The raw key is in the one answer that makes it; stored is its record (name,
//! scopes, first characters) and, in a table no route answers from, its hash.

use crate::common::{CLIENTS, HASHES, KEYS, known, live, now, text, today, words};
use crate::keys::{self, check_expiry, check_name, check_scopes};
use crate::records::{self, Access};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

fn hashes(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection::<Document>(HASHES)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyBody {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub expires_on: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Records of other portals it may use; none when left out.
    #[serde(default)]
    pub records: Access,
}

/// The record values of a new key from the form, or the field errors. `most`: the scopes its client may have.
pub fn key_values(body: &KeyBody, most: &[String], today: &str) -> ApiResult<Map<String, Value>> {
    let mut errors = FieldErrors::new();
    let name = check_name(&body.name)
        .map_err(|e| errors.insert("name".into(), e))
        .ok();
    let scopes = check_scopes(body.scopes.as_deref())
        .and_then(|picked| {
            let over: Vec<&str> = picked
                .iter()
                .filter(|s| !most.is_empty() && !most.contains(s))
                .map(String::as_str)
                .collect();
            if over.is_empty() {
                Ok(picked)
            } else {
                Err(format!("The API client may not use: {}", over.join(", ")))
            }
        })
        .map_err(|e| errors.insert("scopes".into(), e))
        .ok();
    let expires = check_expiry(body.expires_on.as_deref(), today)
        .map_err(|e| errors.insert("expiresOn".into(), e))
        .ok();
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let mut v = Map::new();
    v.insert("name".into(), json!(name));
    v.insert("scopes".into(), json!(scopes));
    v.insert("status".into(), json!("active"));
    if let Some(Some(d)) = expires {
        v.insert("expiresOn".into(), json!(d));
    }
    for (key, given) in [("client", &body.client), ("notes", &body.notes)] {
        let given = given.as_deref().map(str::trim).unwrap_or_default();
        if !given.is_empty() {
            v.insert(key.into(), json!(given));
        }
    }
    Ok(v)
}

/// Makes the key, its record and its stored hash. Answers the record and the raw key (shown once).
pub async fn issue(
    records: &Records,
    org: &str,
    mut values: Map<String, Value>,
    actor: &Actor,
) -> ApiResult<(RecordView, String)> {
    let raw = keys::generate();
    values.insert("keyPrefix".into(), json!(keys::prefix(&raw)));
    let record = records.create(org, KEYS, &values, None, actor).await?;
    let stored = hashes(records)
        .insert_one(
            doc! { "_id": keys::hash(&raw), "org": org, "key": &record.id, "at": DateTime::now() },
        )
        .await;
    if let Err(e) = stored {
        // No hash, no key: take the record away again rather than list a key that cannot work.
        let _ = records
            .set_deleted(org, KEYS, &record.id, true, None, actor)
            .await;
        return Err(ApiError::internal(&e));
    }
    Ok((record, raw))
}

/// Makes a key from the form.
pub async fn create(
    records: &Records,
    org: &str,
    body: &KeyBody,
    actor: &Actor,
) -> ApiResult<(RecordView, String)> {
    let id = body.client.as_deref().map(str::trim).unwrap_or_default();
    let client = match id {
        "" => None,
        id => live(records, org, CLIENTS, id).await?,
    };
    if let Some(c) = &client
        && let Some(why) = keys::client_refusal(Some(text(&c.values, "status")))
    {
        let wrong = FieldErrors::from([("client".into(), why.replace(" of this key", ""))]);
        return Err(ApiError::invalid(wrong));
    }
    let most = client
        .map(|c| words(&c.values, "scopes"))
        .unwrap_or_default();
    let mut values = key_values(body, &most, &today())?;
    if !body.records.is_empty() {
        records::give(records, org, &mut values, &body.records, &actor.email).await?;
    }
    issue(records, org, values, actor).await
}

fn no_key() -> ApiError {
    ApiError::not_found("API key not found or already revoked")
}

/// A live (not deleted), active key of the organization.
async fn active_key(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    live(records, org, KEYS, id)
        .await?
        .filter(|r| text(&r.values, "status") == "active")
        .ok_or_else(no_key)
}

fn changed_meanwhile() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "This key was changed a moment ago. Reload and try again.",
    )
}

/// Chooses anew which records a working key may use. From now on it works as `actor`.
pub async fn set_access(
    records: &Records,
    org: &str,
    id: &str,
    access: &Access,
    version: i64,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let current = active_key(records, org, id).await?;
    let mut values = known(records, KEYS, &current.values)?;
    records::give(records, org, &mut values, access, &actor.email).await?;
    match records
        .update(org, KEYS, id, &values, version, actor)
        .await?
    {
        Outcome::Done(r) => Ok(r),
        Outcome::NotFound => Err(no_key()),
        Outcome::Conflict(_) => Err(changed_meanwhile()),
    }
}

/// Marks the key revoked (now), optionally naming the key that replaced it, and forgets its hash.
async fn end(
    records: &Records,
    org: &str,
    current: &RecordView,
    replaced_by: Option<&str>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let mut values = known(records, KEYS, &current.values)?;
    values.insert("status".into(), json!("revoked"));
    values.insert("revokedAt".into(), json!(now()));
    if let Some(id) = replaced_by {
        values.insert("replacedBy".into(), json!(id));
    }
    let done = records
        .update(org, KEYS, &current.id, &values, current.version, actor)
        .await?;
    let updated = match done {
        Outcome::Done(r) => r,
        Outcome::NotFound => return Err(no_key()),
        Outcome::Conflict(_) => return Err(changed_meanwhile()),
    };
    hashes(records)
        .delete_many(doc! { "org": org, "key": &current.id })
        .await?;
    Ok(updated)
}

pub async fn revoke(
    records: &Records,
    org: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let current = active_key(records, org, id).await?;
    end(records, org, &current, None, actor).await
}

/// Revokes every working key of a client; how many.
pub async fn revoke_all_of(
    records: &Records,
    org: &str,
    client: &str,
    actor: &Actor,
) -> ApiResult<usize> {
    let matching = Map::from_iter([
        ("client".to_owned(), json!(client)),
        ("status".to_owned(), json!("active")),
    ]);
    let list = records.all(org, KEYS, &matching).await?;
    for key in &list {
        end(records, org, key, None, actor).await?;
    }
    Ok(list.len())
}

/// A new key with the same name, client, scopes, access to records and expiry; the old one is revoked and points at the new one.
/// Answers the new key, its raw text and the old key.
pub async fn rotate(
    records: &Records,
    org: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<(RecordView, String, RecordView)> {
    let current = active_key(records, org, id).await?;
    let mut values = Map::new();
    for k in ["name", "client", "scopes", "expiresOn"] {
        if let Some(v) = current.values.get(k).filter(|v| !v.is_null()) {
            values.insert(k.into(), v.clone());
        }
    }
    // Whoever rotates a key holds the new one, so it works as them.
    let access = records::of(&current.values);
    if !access.is_empty() {
        records::give(records, org, &mut values, &access, &actor.email).await?;
    }
    values.insert("status".into(), json!("active"));
    let old_prefix = text(&current.values, "keyPrefix");
    values.insert("notes".into(), json!(format!("Rotated from {old_prefix}…")));
    if text(&current.values, "expiresOn") < today().as_str() {
        // An expired key's replacement would be dead on arrival: it gets no expiry until someone sets one.
        values.remove("expiresOn");
    }
    let (fresh, secret) = issue(records, org, values, actor).await?;
    match end(records, org, &current, Some(&fresh.id), actor).await {
        Ok(previous) => Ok((fresh, secret, previous)),
        Err(e) => {
            // The old key still works: undo the new one so there are never two live keys from one rotation.
            hashes(records)
                .delete_many(doc! { "org": org, "key": &fresh.id })
                .await?;
            let _ = records
                .set_deleted(org, KEYS, &fresh.id, true, None, actor)
                .await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_becomes_record_values() {
        let body = KeyBody {
            name: " CI ".into(),
            client: Some("c1".into()),
            scopes: Some(vec!["write".into(), "read".into()]),
            expires_on: Some("2027-01-31".into()),
            notes: Some("  ".into()),
            records: Access::new(),
        };
        let v = key_values(&body, &[], "2026-12-12").unwrap();
        assert_eq!(v["name"], "CI");
        assert_eq!(v["scopes"], json!(["write", "read"]));
        assert_eq!(v["status"], "active");
        assert_eq!(v["expiresOn"], "2027-01-31");
        assert_eq!(v["client"], "c1");
        assert!(!v.contains_key("notes"));
        let e = key_values(&body, &["read".to_owned()], "2026-12-12").unwrap_err();
        assert_eq!(
            e.extra.unwrap().1["scopes"],
            "The API client may not use: write"
        );
    }

    #[test]
    fn every_bad_field_is_reported_at_once() {
        let body = KeyBody {
            name: String::new(),
            scopes: Some(vec!["root".into()]),
            expires_on: Some("2020-01-01".into()),
            ..KeyBody::default()
        };
        let err = key_values(&body, &[], "2026-12-12").unwrap_err();
        let fields = &err.extra.unwrap().1;
        assert_eq!(fields["name"], "Key name is required");
        assert_eq!(fields["scopes"], "Unknown scope: root");
        assert_eq!(fields["expiresOn"], "Pick today or a later day.");
    }
}
