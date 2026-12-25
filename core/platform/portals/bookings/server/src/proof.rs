//! Showing that an email address is yours, without an account: a code of six digits by email, then a proof the page
//! keeps for a while. Only hashes are stored, a code can be tried a few times, and an address gets a few codes an hour.

use crate::change;
use crate::cx::{Cx, HOUR, MINUTE, Tx, bad, code, now, taken};
use crate::notices::Letter;
use crate::setup::Setup;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::values::is_email;

pub const COLL: &str = "_proofs";
const TRIES: i32 = 5;
const PER_HOUR: u64 = 5;

fn digits() -> String {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let n = bytes[..6].iter().fold(0_u64, |n, b| n << 8 | u64::from(*b));
    format!("{:06}", n % 1_000_000)
}

/// A code on its way: the ticket the page keeps, and the digits only the message has.
pub struct Fresh {
    pub ticket: String,
    pub secret: String,
}

/// A new code for `whom`, unless they got enough of them in this hour.
pub async fn fresh(cx: Cx<'_>, whom: &str) -> ApiResult<Fresh> {
    let at = DateTime::from_millis(now() - HOUR);
    let recent = doc! { "orgId": cx.org, "email": whom, "at": { "$gt": at } };
    if cx.coll(COLL).count_documents(recent).await? >= PER_HOUR {
        let wait = "We sent some codes already. Look for the last one, or try again in an hour.";
        return Err(ApiError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            wait,
        ));
    }
    Ok(Fresh {
        ticket: code(28),
        secret: digits(),
    })
}

impl Fresh {
    /// Keeps the hash of it. One for the door opens nothing else.
    pub async fn keep(&self, tx: &mut Tx<'_>, whom: &str, door: bool) -> ApiResult<()> {
        let at = DateTime::from_millis;
        let row = doc! {
            "_id": token_hash(&self.ticket), "orgId": tx.cx.org, "email": whom, "code": token_hash(&format!("{}{}", self.ticket, self.secret)),
            "door": door, "tries": 0, "at": at(now()), "until": at(now() + 10 * MINUTE),
        };
        tx.add(COLL, row).await
    }
}

/// Sends a code to `email`. Answers the ticket it belongs to; whether anybody knows the address is not said.
pub async fn ask(cx: Cx<'_>, setup: &Setup, email: &str) -> ApiResult<String> {
    let email = email.trim().to_lowercase();
    if !is_email(&email) {
        return Err(bad(
            "email",
            "Enter an email address like name@example.com.",
        ));
    }
    let new = fresh(cx, &email).await?;
    let secret = &new.secret;
    change!(cx, |tx| {
        new.keep(tx, &email, false).await?;
        let letter = Letter {
            kind: "code",
            subject: format!("{secret} is your code for {}", setup.name),
            lines: vec![
                format!("Your code is {secret}. It works for 10 minutes."),
                "If you did not ask for it, you can ignore this message.".into(),
            ],
            secret: true,
            ..Letter::default()
        };
        letter.send(tx, setup, &email, "").await
    })?;
    Ok(new.ticket)
}

/// Compares what somebody typed with the code of `ticket`: the id of its row, and whom it was for.
async fn tried(cx: Cx<'_>, ticket: &str, given: &str, door: bool) -> ApiResult<(String, String)> {
    let id = token_hash(ticket);
    let door = if door {
        doc! { "$eq": true }
    } else {
        doc! { "$ne": true }
    };
    let fresh = doc! { "_id": &id, "orgId": cx.org, "until": { "$gt": DateTime::now() }, "tries": { "$lt": TRIES }, "code": { "$exists": true }, "door": door };
    // Counted before it is looked at, so many tries at once do not get more of them.
    let row = cx
        .coll(COLL)
        .find_one_and_update(fresh, doc! { "$inc": { "tries": 1 } })
        .await?;
    let Some(row) = row else {
        return Err(taken("This code has run out. Ask for a new one."));
    };
    let digits: String = given.chars().filter(char::is_ascii_digit).collect();
    if row.get_str("code") != Ok(token_hash(&format!("{ticket}{digits}")).as_str()) {
        return Err(bad("code", "This is not the code we sent."));
    }
    Ok((id, row.get_str("email").unwrap_or_default().to_owned()))
}

fn used() -> ApiError {
    taken("This code was used already. Ask for a new one.")
}

/// Trades the ticket and its code for a proof that works for two hours.
pub async fn verify(cx: Cx<'_>, ticket: &str, given: &str) -> ApiResult<String> {
    let (id, _) = tried(cx, ticket, given, false).await?;
    let proof = code(28);
    let until = DateTime::from_millis(now() + 2 * HOUR);
    let set =
        doc! { "$set": { "proof": token_hash(&proof), "until": until }, "$unset": { "code": "" } };
    let won = cx
        .coll(COLL)
        .update_one(doc! { "_id": id, "code": { "$exists": true } }, set)
        .await?;
    if won.matched_count == 0 {
        return Err(used());
    }
    Ok(proof)
}

/// Uses up a code for the door: whom it was for.
pub async fn spend(cx: Cx<'_>, ticket: &str, given: &str) -> ApiResult<String> {
    let (id, whom) = tried(cx, ticket, given, true).await?;
    let set = doc! { "$unset": { "code": "" } };
    let one = doc! { "_id": id, "code": { "$exists": true } };
    match cx.coll(COLL).update_one(one, set).await?.matched_count {
        0 => Err(used()),
        _ => Ok(whom),
    }
}

/// The address a proof stands for.
pub async fn email(cx: Cx<'_>, proof: &str) -> ApiResult<String> {
    let mine =
        doc! { "orgId": cx.org, "proof": token_hash(proof), "until": { "$gt": DateTime::now() } };
    let row = cx.coll(COLL).find_one(mine).await?;
    let email = row.and_then(|r| r.get_str("email").ok().map(str::to_owned));
    email.ok_or_else(|| bad("email", "Confirm your email address first."))
}
