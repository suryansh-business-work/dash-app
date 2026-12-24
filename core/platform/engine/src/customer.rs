//! An organization's own customers in its apps and public pages: the code sent to their phone, and who is signed in.
//!
//! The Customers portal signs people in for every app of the organization. The app keeps a random key; Customers says who
//! has it (`customers.sign-ins.*`, with only the key's fingerprint), and every portal whose extension wants customers
//! ([`crate::extension::Extension::customers`]) remembers it, so a portal answers its customers without asking another.

use crate::error::{ApiError, ApiResult};
use crate::events::Envelope;
use crate::http::AppState;
use crate::kit::{Get, Values, invalid, ms, now_ms, random_code, vals};
use crate::ratelimit::{Limit, client_ip};
use crate::records::Records;
use crate::tenancy::ORGS;
use axum::http::{HeaderMap, StatusCode};
use mongodb::bson::oid::ObjectId;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// The customers signed in, by the fingerprint of their key.
pub const SIGN_INS: &str = "_customer_sign_ins";
/// The header an app sends its key in.
pub const HEADER: &str = "x-customer-session";
pub const HEARD: [&str; 2] = ["customers.sign-ins.created", "customers.sign-ins.updated"];
const CODE_MS: i64 = 10 * 60_000;
const DAY_MS: i64 = 86_400_000;

pub(crate) async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let over = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let index = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(over)
        .build();
    db.collection::<Document>(SIGN_INS)
        .create_index(index)
        .await?;
    Ok(())
}

/// The organization, if it is open.
pub async fn open(st: &AppState, h: &HeaderMap, org: &str, limit: (&str, Limit)) -> ApiResult<()> {
    let ip = client_ip(h);
    st.limiter.check(limit.0, ip.as_deref(), org, limit.1)?;
    let active = doc! { "_id": org, "status": { "$nin": ["suspended", "deleted", "disabled"] } };
    let orgs = st.records.db.collection::<Document>(ORGS);
    match orgs.find_one(active).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::not_found("This business is not open.")),
    }
}

/// The SHA-256 of a text, in hex.
pub fn fingerprint(text: &str) -> String {
    let d = Sha256::digest(text.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A new key for an app to keep.
pub fn new_key() -> String {
    format!("{}{}", random_code(24), random_code(24))
}

/// Six random digits.
pub fn six_digits() -> String {
    let b = uuid::Uuid::new_v4().into_bytes();
    let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) % 1_000_000;
    format!("{n:06}")
}

/// A phone or email as it is kept: digits with a leading +, or lowercase.
pub fn contact(raw: &str) -> ApiResult<(&'static str, String)> {
    let t = raw.trim();
    let wrong = || invalid("contact", "Enter your phone number or email.");
    if t.contains('@') {
        let e = t.to_lowercase();
        return crate::values::is_email(&e)
            .then_some(("email", e))
            .ok_or_else(wrong);
    }
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    if !(10..=15).contains(&digits.len()) {
        return Err(wrong());
    }
    let plus = if t.starts_with('+') { "+" } else { "" };
    Ok(("phone", format!("{plus}{digits}")))
}

/// Makes a sign-in code for a phone or email, kept in `coll` as its fingerprint. At most five an hour for each.
pub async fn new_code(
    records: &Records,
    coll: &str,
    org: &str,
    contact: &str,
) -> ApiResult<String> {
    let codes = records.db.collection::<Document>(coll);
    let at = now_ms();
    let hour = doc! { "orgId": org, "contact": contact, "at": { "$gt": at - 3_600_000 } };
    if codes.count_documents(hour).await? >= 5 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many codes. Try again in an hour.",
        ));
    }
    let code = six_digits();
    codes
        .insert_one(doc! {
            "orgId": org, "contact": contact, "hash": fingerprint(&format!("{org}:{contact}:{code}")), "at": at,
            "tries": 0, "expireAt": DateTime::from_millis(at + DAY_MS),
        })
        .await?;
    Ok(code)
}

/// Checks a code against the newest one sent: good for ten minutes and five tries. It stays good until [`use_code`], so
/// that a new customer can be asked their name in between.
pub async fn check_code(
    records: &Records,
    coll: &str,
    org: &str,
    contact: &str,
    code: &str,
) -> ApiResult<ObjectId> {
    let codes = records.db.collection::<Document>(coll);
    let wrong = || invalid("code", "This code is wrong or too old. Ask for a new one.");
    let fresh = doc! { "orgId": org, "contact": contact, "at": { "$gt": now_ms() - CODE_MS }, "used": { "$ne": true } };
    let last = codes.find_one(fresh).sort(doc! { "at": -1 }).await?;
    let last = last.ok_or_else(wrong)?;
    let id = last.get_object_id("_id").map_err(|_| wrong())?;
    // Counted before it is compared, so that many guesses at once get no more than five.
    let try_it = doc! { "_id": id, "tries": { "$lt": 5 } };
    let tried = codes
        .update_one(try_it, doc! { "$inc": { "tries": 1 } })
        .await?;
    let meant = fingerprint(&format!("{org}:{contact}:{}", code.trim()));
    if tried.modified_count == 0 || last.get_str("hash") != Ok(meant.as_str()) {
        return Err(wrong());
    }
    Ok(id)
}

/// The code did its work. False when someone else used it first.
pub async fn use_code(records: &Records, coll: &str, id: ObjectId) -> ApiResult<bool> {
    let unused = doc! { "_id": id, "used": { "$ne": true } };
    let codes = records.db.collection::<Document>(coll);
    let used = codes
        .update_one(unused, doc! { "$set": { "used": true } })
        .await?;
    Ok(used.modified_count == 1)
}

/// A customer who is signed in to one of the organization's apps.
#[derive(Debug, Clone, PartialEq)]
pub struct Customer {
    /// Their id in the Customers portal.
    pub id: String,
    pub name: String,
    /// The phone they proved is theirs.
    pub phone: String,
    pub app: String,
}

/// Remembers (or ends) a sign-in, from the values of a `sign-ins` record.
pub async fn remember(records: &Records, org: &str, v: &Values) -> ApiResult<()> {
    let key = format!("{org}:{}", v.s("keyHash"));
    let coll = records.db.collection::<Document>(SIGN_INS);
    let until = ms(v.s("until")).unwrap_or(0);
    let row = doc! {
        "orgId": org, "customer": v.s("customer"), "name": v.s("name"), "phone": v.s("phone"), "app": v.s("app"),
        "until": until, "expireAt": DateTime::from_millis(until),
    };
    let mut change = doc! { "$set": row };
    // Once ended it stays ended, also when the events arrive the other way round.
    if v.s("status") == "ended" {
        change.insert("$max", doc! { "ended": true });
    }
    coll.update_one(doc! { "_id": key }, change)
        .upsert(true)
        .await?;
    Ok(())
}

pub(crate) async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    if !HEARD.contains(&ev.kind.as_str()) {
        return Ok(());
    }
    let v = vals(ev.data.get("values").cloned().unwrap_or_default());
    remember(records, &ev.org_id, &v)
        .await
        .map_err(|e| e.message)
}

/// The customer whose key came with the request.
pub async fn signed_in(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Customer> {
    let key = h.get(HEADER).and_then(|v| v.to_str().ok()).unwrap_or("");
    let gone = || ApiError::new(StatusCode::UNAUTHORIZED, "Sign in again.");
    if key.len() < 40 {
        return Err(gone());
    }
    let mine = doc! {
        "_id": format!("{org}:{}", fingerprint(key)), "orgId": org, "ended": { "$ne": true }, "until": { "$gt": now_ms() },
    };
    let coll = st.records.db.collection::<Document>(SIGN_INS);
    let row = coll.find_one(mine).await?.ok_or_else(gone)?;
    let text = |key: &str| row.get_str(key).unwrap_or_default().to_owned();
    Ok(Customer {
        id: text("customer"),
        name: text("name"),
        phone: text("phone"),
        app: text("app"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contacts_codes_and_keys() {
        assert_eq!(
            contact("+91 98765-43210").unwrap(),
            ("phone", "+919876543210".to_owned())
        );
        assert_eq!(
            contact("98765 43210").unwrap(),
            ("phone", "9876543210".to_owned())
        );
        assert_eq!(contact(" A@B.CO ").unwrap(), ("email", "a@b.co".to_owned()));
        assert!(contact("12345").is_err());
        assert!(contact("x@").is_err());
        assert_eq!(fingerprint("a").len(), 64);
        assert!(new_key().len() >= 48 && new_key() != new_key());
        assert!(six_digits().len() == 6 && six_digits().bytes().all(|b| b.is_ascii_digit()));
    }
}
