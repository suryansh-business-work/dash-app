//! One-time codes sent by email: six digits that prove an address. The database keeps neither the code nor the number
//! of the question it belongs to, only hashes, so a copy of it opens nothing. A code works once, for 15 minutes and
//! five tries; an address gets three an hour.

use crate::clock::{HOUR_MS, MINUTE_MS, now_ms};
use crate::monitors::kept_for;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::{seal, token_matches};
use rand::RngExt;
use serde_json::Value;

pub const CODES: &str = "tech_codes";
pub const MINUTES: i64 = 15;
const TRIES: i64 = 5;
const AN_HOUR: u64 = 3;

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(CODES)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let who = doc! { "orgId": 1, "purpose": 1, "who": 1, "at": -1 };
    let who = IndexModel::builder().keys(who).build();
    db.collection::<Document>(CODES)
        .create_indexes([kept_for(doc! { "at": 1 }, 1), who])
        .await?;
    Ok(())
}

/// The address in a form that can be compared but not read.
pub fn hidden(org: &str, email: &str) -> String {
    token_hash(&format!("{org}:{}", email.trim().to_lowercase()))
}

/// A question somebody has to answer with a code.
pub struct Asked {
    /// Its number: whoever answers sends it along.
    pub id: String,
    pub code: String,
}

/// How many codes an organization sent for a purpose in the last day.
pub async fn today(records: &Records, org: &str, purpose: &str) -> ApiResult<u64> {
    let which = doc! { "orgId": org, "purpose": purpose };
    Ok(table(records).count_documents(which).await?)
}

/// A new code for an address, or None when it had enough of them this hour.
pub async fn issue(
    records: &Records,
    org: &str,
    purpose: &str,
    email: &str,
    about: &Value,
) -> ApiResult<Option<Asked>> {
    let who = hidden(org, email);
    let hour = DateTime::from_millis(now_ms() - HOUR_MS);
    let had = doc! { "orgId": org, "purpose": purpose, "who": &who, "at": { "$gte": hour } };
    if table(records).count_documents(had).await? >= AN_HOUR {
        return Ok(None);
    }
    let id = seal::token(32);
    let code = format!("{:06}", rand::rng().random_range(0..1_000_000));
    let row = doc! {
        "_id": token_hash(&id), "orgId": org, "purpose": purpose, "who": who, "email": email,
        "hash": token_hash(&format!("{id}:{code}")), "about": about.to_string(), "tries": 0_i64, "used": false,
        "at": DateTime::now(), "until": DateTime::from_millis(now_ms() + MINUTES * MINUTE_MS),
    };
    table(records).insert_one(row).await?;
    Ok(Some(Asked { id, code }))
}

/// Whose address a right code proves, and what was asked with it. A code that is wrong, used, late or tried too often
/// is the same None.
pub async fn redeem(
    records: &Records,
    org: &str,
    purpose: &str,
    id: &str,
    code: &str,
) -> ApiResult<Option<(String, Value)>> {
    let key = token_hash(id);
    let open = doc! {
        "_id": &key, "orgId": org, "purpose": purpose, "used": false, "tries": { "$lt": TRIES },
        "until": { "$gt": DateTime::now() },
    };
    // The try counts before the code is compared, so many at once get no more than five.
    let Some(row) = table(records)
        .find_one_and_update(open, doc! { "$inc": { "tries": 1_i64 } })
        .return_document(ReturnDocument::After)
        .await?
    else {
        return Ok(None);
    };
    let typed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let proof = format!("Bearer {}", token_hash(&format!("{id}:{typed}")));
    if !token_matches(row.get_str("hash").unwrap_or("-"), Some(&proof)) {
        return Ok(None);
    }
    let used =
        doc! { "$set": { "used": true }, "$unset": { "email": "", "about": "", "hash": "" } };
    let mine = doc! { "_id": &key, "used": false };
    if table(records).update_one(mine, used).await?.modified_count == 0 {
        return Ok(None);
    }
    let about = row.get("about").and_then(Bson::as_str);
    let about = about.and_then(|a| serde_json::from_str(a).ok());
    let email = row.get_str("email").unwrap_or_default().to_owned();
    Ok(Some((email, about.unwrap_or_default())))
}
