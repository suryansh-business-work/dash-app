//! Showing that a phone number is yours, for an applicant and for a partner. Communications decides whether a code goes
//! out (`client.otp-requests.created`), Integrations sends it by SMS and checks it on a page of its own, so no code
//! passes through here. What counts is the answer (`communications.otp-logs.*`), and only for the organization and the
//! address of the person who asked: a colleague proves their own.

use super::{DAY, MINUTE, PHONES, coll, commit, now, rows};
use crate::mirror::SYSTEM;
use crate::store::field_error;
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::values::stamp;
use serde::Deserialize;
use serde_json::{Value, json};

pub const ASKED: &str = "client.otp-requests.created";
const SOURCE: &str = "client.otp-requests:";
/// Codes one person, or one number, gets in an hour.
const PER_HOUR: usize = 5;
/// Until somebody may ask for another code.
const PAUSE: i64 = MINUTE;
/// How long to wait for an answer of Communications, and for the code to be typed.
const PATIENCE: i64 = 2 * MINUTE;
const TYPING: i64 = 30 * MINUTE;

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Input {
    pub phone: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Proof {
    phone: String,
    /// asked, sent, verified, failed or expired.
    status: String,
    /// Where the code is typed.
    page: String,
    error: String,
    at: i64,
    done: Option<DateTime>,
}

impl Proof {
    /// How it stands at `now`: what nobody answered in time is over.
    fn state(&self, now: i64) -> &str {
        match self.status.as_str() {
            "asked" if self.at + PATIENCE < now => "failed",
            "sent" if self.at + TYPING < now => "expired",
            same => same,
        }
    }

    fn shown(&self) -> Value {
        let state = self.state(now());
        let why = match (state, self.error.as_str()) {
            ("failed", "") => "The code could not be sent. Try again later.",
            ("failed", why) => why,
            ("expired", _) => "This code has run out. Ask for a new one.",
            _ => "",
        };
        let page = if state == "sent" { &self.page } else { "" };
        json!({ "phone": self.phone, "status": state, "page": page, "problem": why, "at": self.done.map(stamp) })
    }
}

/// A phone number with its country code, written one way: `+442079460000`.
pub fn whole(raw: &str) -> ApiResult<String> {
    let raw = raw.trim();
    let odd = |c: char| !(c.is_ascii_digit() || c.is_whitespace() || "+-().".contains(c));
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let digits = match raw.strip_prefix('+') {
        Some(rest) if !rest.contains('+') => Some(digits.as_str()),
        Some(_) => None,
        None => digits.strip_prefix("00"),
    };
    digits
        .filter(|d| (8..=15).contains(&d.len()) && !raw.contains(odd))
        .map(|d| format!("+{d}"))
        .ok_or_else(|| {
            let m = "Enter the number with its country code, like +91 98765 43210.";
            field_error("phone", m)
        })
}

async fn all(records: &Records, of: Document) -> ApiResult<Vec<Proof>> {
    rows(records, PHONES, of, doc! { "at": -1 }).await
}

/// How the newest number of this person stands; null while there is none.
pub async fn shown(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let mine = all(records, doc! { "orgId": org, "email": email }).await?;
    Ok(mine.first().map_or(Value::Null, Proof::shown))
}

/// The number this person proved last, and when.
pub async fn proven(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<Option<(String, String)>> {
    let good = doc! { "orgId": org, "email": email, "status": "verified" };
    let newest = all(records, good).await?.into_iter().next();
    Ok(newest.and_then(|p| Some((p.phone, stamp(p.done?)))))
}

/// Has a code sent to the number, or answers how the one that is on its way or was typed stands.
pub async fn ask(
    records: &Records,
    org: &str,
    email: &str,
    raw: &str,
    ip: Option<&str>,
) -> ApiResult<Value> {
    let phone = whole(raw)?;
    let mine = all(records, doc! { "orgId": org, "email": email }).await?;
    let at = now();
    if let Some(newest) = mine.first().filter(|p| p.phone == phone) {
        let waits = ["asked", "sent"].contains(&newest.state(at)) && newest.at + PAUSE > at;
        if waits || newest.status == "verified" {
            return Ok(newest.shown());
        }
    }
    let lately = |p: &&Proof| p.at + 60 * MINUTE > at;
    let there = all(records, doc! { "orgId": org, "phone": &phone }).await?;
    if mine.iter().filter(lately).count() >= PER_HOUR
        || there.iter().filter(lately).count() >= PER_HOUR
    {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Some codes were sent already. Try again in an hour.",
        ));
    }
    if !records.events {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "Codes cannot be sent at the moment.",
        ));
    }
    let id = token(18);
    let row = doc! {
        "_id": &id, "orgId": org, "email": email, "phone": &phone, "status": "asked", "at": at,
        "until": DateTime::from_millis(at + DAY),
    };
    let data = json!({
        "id": id, "title": "Code", "source": null, "changed": [],
        "values": { "identifier": phone, "channel": "sms", "purpose": "Confirm your phone number", "userIp": ip },
    });
    let ev = Envelope::new(ASKED, "client", org, SYSTEM, 0, data);
    let mut tx = records.client.start_session().await?;
    tx.start_transaction().await?;
    let kept = coll(records, PHONES);
    kept.insert_one(row).session(&mut tx).await?;
    commit(records, tx, &ev).await?;
    let new = Proof {
        phone,
        status: "asked".into(),
        at,
        ..Proof::default()
    };
    Ok(new.shown())
}

/// What became of a code; those of other portals are not ours.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (source, said) = (ev.data["source"].as_str(), &ev.data["values"]);
    let word = |k: &str| said[k].as_str().unwrap_or_default();
    let status = word("status");
    let (Some(id), "communications") = (
        source.and_then(|s| s.strip_prefix(SOURCE)),
        ev.source.as_str(),
    ) else {
        return Ok(());
    };
    if !["sent", "verified", "failed", "expired"].contains(&status) {
        return Ok(());
    }
    let error: String = word("error").chars().take(300).collect();
    let mut set = doc! { "status": status, "error": error };
    let page = word("page");
    if page.starts_with("https://") || page.starts_with("http://localhost") {
        set.insert("page", page);
    }
    let mut change = doc! {};
    if status == "verified" {
        // A proven number is kept; the tries around it go within a day.
        set.insert("done", DateTime::now());
        change.insert("$unset", doc! { "until": "" });
    }
    change.insert("$set", set);
    // What is over stays as it is.
    let mine = doc! { "_id": id, "orgId": &ev.org_id, "status": { "$in": ["asked", "sent"] } };
    coll(records, PHONES).update_one(mine, change).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_needs_its_country_code() {
        for good in ["+44 20 7946 0000", "0044 (20) 7946-0000"] {
            assert_eq!(whole(good).unwrap(), "+442079460000");
        }
        for bad in [
            "",
            "020 7946 0000",
            "+12",
            "+44+2079460000",
            "+44 20 7946 abcd",
        ] {
            assert!(whole(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_code_nobody_answers_is_over_after_a_while() {
        let p = |status: &str| Proof {
            status: status.into(),
            ..Proof::default()
        };
        assert_eq!(p("asked").state(PATIENCE), "asked");
        assert_eq!(p("asked").state(PATIENCE + 1), "failed");
        assert_eq!(p("sent").state(TYPING + 1), "expired");
        assert_eq!(p("verified").state(i64::MAX), "verified");
    }
}
