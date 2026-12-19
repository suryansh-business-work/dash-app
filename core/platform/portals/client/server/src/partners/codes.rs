//! Showing that an email address is yours: six digits by email, traded for a key the page keeps for a day. Only hashes
//! are stored, a code can be tried five times, and an address gets five codes an hour. Whether anybody knows the
//! address is never said: the answer is the same.

use super::letters::{self, Letter};
use super::{DAY, MINUTE, coll, now, text};
use crate::store::{field_error, refuse};
use axum::http::{HeaderMap, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::values::is_email;
use sha2::{Digest, Sha256};

pub const CODES: &str = "_partner_codes";
pub const MINUTES: i64 = 15;
const TRIES: i32 = 5;
const PER_HOUR: u64 = 5;
/// The header a visitor's key travels in, so that no other site can send it along.
pub const KEY: &str = "x-apply-key";

/// Six digits from a random token.
fn digits() -> String {
    let hash = Sha256::digest(token(32).as_bytes());
    let n = hash[..6].iter().fold(0_u64, |n, b| n << 8 | u64::from(*b));
    format!("{:06}", n % 1_000_000)
}

/// Sends a code; answers the ticket it belongs to.
pub async fn send(records: &Records, org: &str, email: &str) -> ApiResult<String> {
    let email = text("email", email, 254, Some("Enter your email address."))?.to_lowercase();
    if !is_email(&email) {
        let m = "Enter an email address like name@example.com.";
        return Err(field_error("email", m));
    }
    let codes = coll(records, CODES);
    let at = DateTime::from_millis;
    let recent = doc! { "orgId": org, "email": &email, "at": { "$gt": at(now() - 60 * MINUTE) } };
    if codes.count_documents(recent).await? >= PER_HOUR {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "We sent you some codes already. Look in your inbox, or try again in an hour.",
        ));
    }
    let (ticket, secret) = (token(24), digits());
    codes
        .insert_one(doc! {
            "_id": token_hash(&ticket), "orgId": org, "email": &email, "code": token_hash(&format!("{ticket}{secret}")),
            "tries": 0, "at": at(now()), "works": at(now() + MINUTES * MINUTE), "until": at(now() + DAY),
        })
        .await?;
    let letter = Letter {
        kind: "code",
        subject: format!("{secret} is your code"),
        lines: vec![
            format!("Your code is {secret}. It works for {MINUTES} minutes."),
            "If you did not ask for it, you can ignore this message.".into(),
        ],
        link: None,
    };
    letters::send(records, org, &email, letter).await?;
    Ok(ticket)
}

/// Trades a ticket and its code for a key.
pub async fn trade(records: &Records, org: &str, ticket: &str, given: &str) -> ApiResult<String> {
    let codes = coll(records, CODES);
    let id = token_hash(ticket);
    let fresh = doc! { "_id": &id, "orgId": org, "works": { "$gt": DateTime::now() }, "tries": { "$lt": TRIES }, "code": { "$exists": true } };
    // Counted before it is looked at, so many tries at once do not get more of them.
    let row = codes.find_one_and_update(fresh, doc! { "$inc": { "tries": 1 } });
    let Some(row) = row.await? else {
        return Err(refuse("This code has run out. Ask for a new one."));
    };
    let typed: String = given.chars().filter(char::is_ascii_digit).collect();
    if row.get_str("code") != Ok(token_hash(&format!("{ticket}{typed}")).as_str()) {
        return Err(field_error("code", "This is not the code we sent."));
    }
    let key = token(32);
    let set = doc! { "$set": { "key": token_hash(&key), "until": DateTime::from_millis(now() + DAY) }, "$unset": { "code": "" } };
    let won = codes.update_one(doc! { "_id": id, "code": { "$exists": true } }, set);
    if won.await?.matched_count == 0 {
        return Err(refuse("This code was used already. Ask for a new one."));
    }
    Ok(key)
}

/// The address the key of this request stands for, in this organization.
pub async fn holder(records: &Records, org: &str, headers: &HeaderMap) -> ApiResult<String> {
    let key = headers.get(KEY).and_then(|k| k.to_str().ok());
    let mine = doc! { "orgId": org, "key": token_hash(key.unwrap_or_default()), "until": { "$gt": DateTime::now() } };
    let row = coll(records, CODES).find_one(mine).await?;
    row.and_then(|r| r.get_str("email").ok().map(str::to_owned))
        .ok_or_else(|| ApiError::forbidden("Confirm your email address first."))
}
