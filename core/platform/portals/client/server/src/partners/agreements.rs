//! Agreements somebody signs with their application. The organization marks them in Legal: a published policy whose type
//! is "Partner agreement" ([`TYPE`]). The page shows the wording, the person reads it to the end and types their name.
//!
//! What is signed is a wording, not a policy: it is named by its fingerprint, the same SHA-256 that Legal keeps of it.
//! The application keeps the name, the time and the fingerprint, and the text itself is kept here for as long.

use super::{READING, SIGNED, coll, rows, text};
use crate::fmt::instant;
use crate::store::field_error;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The type of a policy that partners sign, in any case.
pub const TYPE: &str = "partner agreement";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agreement {
    pub title: String,
    pub text: String,
    /// The label of the version, when the organization gave one.
    pub version: String,
    pub hash: String,
}

/// What the person sends: their typed name, and the fingerprints of what they read.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Signing {
    pub name: String,
    pub hashes: Vec<String>,
}

/// One signed wording, as the application keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signature {
    pub title: String,
    pub version: String,
    pub hash: String,
    pub name: String,
    pub at: String,
}

impl Signature {
    /// A line among the answers, where the review shows it.
    pub fn line(&self) -> Value {
        let version = match self.version.as_str() {
            "" => String::new(),
            v => format!(" Version: {v}."),
        };
        let value = format!(
            "{} on {}.{version} Fingerprint: {}",
            self.name,
            instant(&self.at),
            self.hash
        );
        json!({ "label": format!("Signed: {}", self.title), "value": value })
    }
}

/// What an applicant of `org` signs now.
pub async fn asked(records: &Records, org: &str) -> ApiResult<Vec<Agreement>> {
    let now = doc! { "orgId": org, "shown": true, "agreement": true, "text": { "$ne": "" } };
    rows(records, READING, now, doc! { "order": 1, "title": 1 }).await
}

/// Signs `asked`, all of it and exactly in the wording the person read.
pub async fn sign(
    records: &Records,
    org: &str,
    asked: &[Agreement],
    given: &Signing,
) -> ApiResult<Vec<Signature>> {
    if asked.is_empty() {
        return Ok(Vec::new());
    }
    let wanted: HashSet<&str> = asked.iter().map(|a| a.hash.as_str()).collect();
    let read: HashSet<&str> = given.hashes.iter().map(String::as_str).collect();
    if read.is_empty() {
        let m = "Read the agreement to its end and sign it.";
        return Err(field_error("agreement.name", m));
    }
    if read != wanted {
        let m = "The agreement has changed. Read it again before you sign.";
        return Err(field_error("agreement.hashes", m));
    }
    let need = Some("Type your full name to sign.");
    let name = text("agreement.name", &given.name, 120, need)?;
    let at = stamp(mongodb::bson::DateTime::now());
    let mut out = Vec::new();
    for a in asked {
        let one = doc! { "_id": format!("{org}:{}", a.hash) };
        let row = doc! { "orgId": org, "hash": &a.hash, "title": &a.title, "version": &a.version, "text": &a.text };
        let texts = coll(records, SIGNED);
        let kept = texts.update_one(one, doc! { "$setOnInsert": row });
        kept.upsert(true).await?;
        out.push(Signature {
            title: a.title.clone(),
            version: a.version.clone(),
            hash: a.hash.clone(),
            name: name.clone(),
            at: at.clone(),
        });
    }
    Ok(out)
}

/// The signatures an application keeps, each with the text that was signed.
pub async fn signed(records: &Records, org: &str, kept: &str) -> ApiResult<Vec<Value>> {
    let all: Vec<Signature> = serde_json::from_str(kept).unwrap_or_default();
    let hashes: Vec<&str> = all.iter().map(|s| s.hash.as_str()).collect();
    let of = doc! { "orgId": org, "hash": { "$in": hashes } };
    let texts: Vec<Agreement> = rows(records, SIGNED, of, doc! { "_id": 1 }).await?;
    let texts: HashMap<&str, &str> = texts
        .iter()
        .map(|a| (a.hash.as_str(), a.text.as_str()))
        .collect();
    let line = |s: &Signature| {
        let mut one = json!(s);
        one["text"] = json!(texts.get(s.hash.as_str()));
        one
    };
    Ok(all.iter().map(line).collect())
}
