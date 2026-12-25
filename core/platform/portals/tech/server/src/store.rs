//! What the tech portal keeps outside its modules: each organization's settings, and each person's table API token.
//! A token is stored only as its SHA-256 digest, so it is shown once, when it is made, and never again.

use crate::clock::now_ms;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use rand::RngExt;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub const SETTINGS: &str = "tech_settings";
pub const TOKENS: &str = "tech_table_tokens";
pub const TOKEN_PREFIX: &str = "tt_";

pub async fn ensure_indexes(db: &Database) -> Result<(), String> {
    db.collection::<Document>(TOKENS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "email": 1 })
                .options(IndexOptions::builder().unique(true).build())
                .build(),
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn to_json(d: &Document) -> Map<String, Value> {
    match Bson::Document(d.clone()).into_relaxed_extjson() {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// The stored sections of an organization (without the defaults).
pub async fn settings(db: &Database, org: &str) -> ApiResult<Option<Map<String, Value>>> {
    let d = db
        .collection::<Document>(SETTINGS)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(d.map(|d| {
        let mut m = to_json(d.get_document("sections").unwrap_or(&Document::new()));
        m.retain(|k, _| crate::settings::SECTIONS.contains(&k.as_str()));
        m
    }))
}

/// Every section an organization's page shows, with the defaults; the ones of the server come from their own place.
pub async fn shown(db: &Database, org: &str) -> ApiResult<Map<String, Value>> {
    use crate::settings::{SERVER, SERVER_PLACE, merged};
    let mut all = merged(settings(db, org).await?.as_ref());
    let mut server = merged(settings(db, SERVER_PLACE).await?.as_ref());
    for section in SERVER {
        all.insert(
            section.into(),
            server.remove(section).unwrap_or(Value::Null),
        );
    }
    Ok(all)
}

pub async fn save_section(
    db: &Database,
    org: &str,
    section: &str,
    value: &Value,
    email: &str,
) -> ApiResult<()> {
    let bson = mongodb::bson::to_bson(value).map_err(|e| ApiError::internal(&e))?;
    db.collection::<Document>(SETTINGS)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { format!("sections.{section}"): bson, "updatedAt": DateTime::now(), "updatedBy": email } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

pub fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn new_token() -> String {
    let mut bytes = [0u8; 24];
    rand::rng().fill(&mut bytes[..]);
    format!("{TOKEN_PREFIX}{}", hex::encode(bytes))
}

fn iso(d: Option<&Bson>) -> Option<String> {
    match d {
        Some(Bson::DateTime(d)) => d.try_to_rfc3339_string().ok(),
        _ => None,
    }
}

/// The person's token, as when it was made and last used (never the token itself).
pub async fn token_info(db: &Database, org: &str, email: &str) -> ApiResult<Value> {
    let d = db
        .collection::<Document>(TOKENS)
        .find_one(doc! { "orgId": org, "email": email.to_lowercase() })
        .await?;
    Ok(serde_json::json!({
        "hasToken": d.is_some(),
        "createdAt": d.as_ref().and_then(|d| iso(d.get("createdAt"))),
        "lastUsedAt": d.as_ref().and_then(|d| iso(d.get("lastUsedAt"))),
    }))
}

/// A new token for the person; the old one, if any, stops working.
pub async fn rotate(db: &Database, org: &str, email: &str) -> ApiResult<String> {
    let token = new_token();
    db.collection::<Document>(TOKENS)
        .replace_one(
            doc! { "orgId": org, "email": email.to_lowercase() },
            doc! { "orgId": org, "email": email.to_lowercase(), "hash": digest(&token), "createdAt": DateTime::now(), "lastUsedAt": Bson::Null },
        )
        .upsert(true)
        .await?;
    Ok(token)
}

pub async fn revoke(db: &Database, org: &str, email: &str) -> ApiResult<()> {
    db.collection::<Document>(TOKENS)
        .delete_one(doc! { "orgId": org, "email": email.to_lowercase() })
        .await?;
    Ok(())
}

/// The owner of a token in an organization, marking it used.
pub async fn token_owner(db: &Database, org: &str, token: &str) -> ApiResult<Option<String>> {
    if !token.starts_with(TOKEN_PREFIX) {
        return Ok(None);
    }
    let d = db
        .collection::<Document>(TOKENS)
        .find_one_and_update(
            doc! { "orgId": org, "hash": digest(token) },
            doc! { "$set": { "lastUsedAt": DateTime::from_millis(now_ms()) } },
        )
        .await?;
    Ok(d.and_then(|d| d.get_str("email").ok().map(str::to_owned)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_prefixed_and_digested() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert!(a.starts_with(TOKEN_PREFIX));
        assert_eq!(a.len(), TOKEN_PREFIX.len() + 48);
        assert_eq!(
            digest("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
