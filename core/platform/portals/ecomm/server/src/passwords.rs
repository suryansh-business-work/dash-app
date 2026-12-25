//! A password beside the code from the email. It is set only with such a code, so the address is proven each time, and
//! setting it ends every session of the account. Only a slow hash is kept (scrypt, with a salt of its own). A wrong
//! password, an account without one and an address nobody knows take the same work and get the same answer.

use crate::accounts::email_of;
use crate::customers;
use crate::tx::{Stored, Tx};
use crate::util::{bad_field, from_now, secret};
use axum::http::StatusCode;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use scrypt::Params;
use tokio::sync::Semaphore;

pub const COLL: &str = "_shop_passwords";
/// Wrong passwords per address; a row goes by itself at `until`.
pub const TRIES: &str = "_shop_password_tries";
const LEAST: usize = 10;
const MOST: usize = 200;
/// Tries one address has in an hour. A code from the email works all the same.
const PER_HOUR: i64 = 10;
/// One hash takes 2^this kilobytes of memory. Kept with each hash, so that it can grow later.
const COST: u8 = if cfg!(test) { 4 } else { 16 };
const PARALLEL: u32 = 2;
/// No more hashes at the same time: each needs much memory.
static ROOM: Semaphore = Semaphore::const_new(2);
const WRONG: &str = "The email or the password is not right.";

/// Refuses a password that is too easy to guess, before a code is used up for it.
pub fn check(password: &str) -> ApiResult<()> {
    let n = password.chars().count();
    if n < LEAST {
        let why = format!("Use at least {LEAST} characters. A few words are easy to remember.");
        return Err(bad_field("password", why));
    }
    if n > MOST {
        return Err(bad_field(
            "password",
            format!("Use at most {MOST} characters."),
        ));
    }
    let first = password.chars().next();
    if password.chars().all(|c| Some(c) == first) {
        return Err(bad_field(
            "password",
            "Use more than one character over and over.",
        ));
    }
    Ok(())
}

/// The hash of a password as hex, worked out on a thread that may take its time.
async fn slow(password: &str, salt: &str, cost: u8) -> ApiResult<String> {
    let _room = ROOM.acquire().await.map_err(|e| ApiError::internal(&e))?;
    let (password, salt) = (password.to_owned(), salt.to_owned());
    let done = tokio::task::spawn_blocking(move || {
        let mut out = [0_u8; 32];
        let params = Params::new(cost, 8, PARALLEL, out.len()).map_err(|e| e.to_string())?;
        scrypt::scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut out)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(out.iter().map(|b| format!("{b:02x}")).collect())
    });
    done.await
        .map_err(|e| ApiError::internal(&e))?
        .map_err(|e| ApiError::internal(&e))
}

/// Whether two hashes are the same, in the same time wherever they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |n, (x, y)| n | (x ^ y)) == 0
}

/// What is kept of a new password. Made before the transaction, which should not wait for it.
pub async fn made(password: &str) -> ApiResult<Document> {
    let salt = secret();
    let hash = slow(password, &salt, COST).await?;
    Ok(doc! { "salt": salt, "hash": hash, "cost": i32::from(COST), "at": DateTime::now() })
}

fn id(org: &str, customer: &str) -> String {
    format!("{org}|{customer}")
}

/// Gives the customer this password, for the address that was just proven.
pub async fn set(tx: &mut Tx<'_>, c: &Stored, email: &str, made: &Document) -> ApiResult<()> {
    let id = id(tx.org, c.id());
    tx.remove(COLL, doc! { "_id": &id }).await?;
    let mut row = doc! { "_id": id, "orgId": tx.org, "customer": c.id(), "email": email };
    row.extend(made.clone());
    tx.insert(COLL, row).await
}

/// Forgets the password of a customer who is deleted.
pub async fn forget(tx: &mut Tx<'_>, customer: &str) -> ApiResult<()> {
    let id = id(tx.org, customer);
    tx.remove(COLL, doc! { "_id": id }).await
}

async fn kept(records: &Records, org: &str, c: &Stored) -> ApiResult<Option<Document>> {
    // It was set for an address: when the shop changes the address of the customer, it no longer counts.
    let theirs = doc! { "_id": id(org, c.id()), "orgId": org, "email": email_of(c) };
    let coll = records.db.collection::<Document>(COLL);
    Ok(coll.find_one(theirs).await?)
}

pub async fn has(records: &Records, org: &str, c: &Stored) -> ApiResult<bool> {
    Ok(kept(records, org, c).await?.is_some())
}

/// The customer whose address and password these are.
pub async fn owner(records: &Records, org: &str, email: &str, password: &str) -> ApiResult<Stored> {
    let email = email.trim().to_lowercase();
    if !is_email(&email) {
        return Err(bad_field("email", "Enter a full email address."));
    }
    let wrong = || bad_field("password", WRONG);
    if password.is_empty() || password.chars().count() > MOST {
        return Err(wrong());
    }
    // Counted before the work, so that many at once are not more tries.
    let tries = records.db.collection::<Document>(TRIES);
    let row = doc! { "_id": token_hash(&format!("{org}|{email}")) };
    // A row that is over may wait a minute to be deleted.
    let over = doc! { "_id": row.get_str("_id").unwrap_or_default(), "until": { "$lte": DateTime::now() } };
    tries.delete_one(over).await?;
    let one_more =
        doc! { "$inc": { "tries": 1_i64 }, "$setOnInsert": { "until": from_now(3_600_000) } };
    let now = tries
        .find_one_and_update(row.clone(), one_more)
        .upsert(true)
        .return_document(ReturnDocument::After)
        .await?;
    if now.is_some_and(|d| d.get_i64("tries").unwrap_or(0) > PER_HOUR) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many tries for this address. Sign in with a code from your email, or wait an hour.",
        ));
    }
    let theirs = doc! { "orgId": org, "deletedAt": Bson::Null, "values.email": &email };
    let found = records.coll(customers::MODULE).find_one(theirs).await?;
    let found = found.map(Stored::new);
    let mine = match &found {
        Some(c) => kept(records, org, c).await?,
        None => None,
    };
    // Nobody to compare with: the same work for an answer that is never right.
    let mine = mine.unwrap_or_else(|| doc! { "salt": secret(), "hash": "" });
    let cost = mine
        .get_i32("cost")
        .ok()
        .and_then(|n| u8::try_from(n).ok())
        .unwrap_or(COST);
    let hash = slow(password, mine.get_str("salt").unwrap_or_default(), cost).await?;
    match found {
        Some(c) if same(&hash, mine.get_str("hash").unwrap_or_default()) => {
            tries.delete_one(row).await?;
            Ok(c)
        }
        _ => Err(wrong()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easy_passwords_are_refused() {
        for bad in ["", "short", "aaaaaaaaaaaaaa", &"ab".repeat(101)] {
            assert_eq!(check(bad).unwrap_err().status, 422, "{bad}");
        }
        check("four plain words here").unwrap();
        assert!(same("ab", "ab") && !same("ab", "ac") && !same("ab", ""));
    }

    #[tokio::test]
    async fn a_hash_has_its_own_salt() {
        let (a, b) = (
            made("correct horse").await.unwrap(),
            made("correct horse").await.unwrap(),
        );
        assert_ne!(a.get_str("hash"), b.get_str("hash"));
        let again = slow("correct horse", a.get_str("salt").unwrap(), COST).await;
        assert_eq!(again.unwrap(), a.get_str("hash").unwrap());
    }
}
