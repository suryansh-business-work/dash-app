//! Gigs: short pieces of work for freelancers. The team posts them, and partners ask for theirs through the Client
//! portal (`partner.rs`). Freelancers keep a profile by a private link in an email (`people.rs`) and say "I'm
//! interested" with one tap on the public board (`board.rs`).
//!
//! Phone numbers and emails never travel with a list, a gig, an event or a public page. Someone who may opens one with
//! a reason, and that is written down first (`reveal.rs`).

mod board;
mod desk;
pub mod partner;
mod people;
pub mod posts;
mod reveal;
pub mod setup;
mod tools;

pub use board::routes as public_routes;
pub use desk::routes;
pub use tools::tools;

use crate::rules::Errors;
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use regex::Regex;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::sync::LazyLock;
use std::time::Duration;

const NO_CONTACT: &str = "Leave phone numbers, emails and links out. Contacts are shown only to people who may see them.";

static CONTACT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[^\s@]+@[^\s@]+\.[a-z]{2,}|\+?\d(?:[ ().-]*\d){9,}|https?://|www\.")
        .expect("contact pattern")
});

/// An email, a phone number or a link in a text others read.
fn has_contact(text: &str) -> bool {
    CONTACT.is_match(text)
}

/// The words of a list: trimmed, none twice, no blank ones.
fn words(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in list.iter().map(|w| w.trim()).filter(|w| !w.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(w)) {
            out.push(w.to_owned());
        }
    }
    out
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

/// Values as a struct: nothing (null) is the same as left out.
pub fn read<T: DeserializeOwned>(values: &Map<String, Value>) -> ApiResult<T> {
    let mut values = values.clone();
    values.retain(|_, v| !v.is_null());
    serde_json::from_value(Value::Object(values))
        .map_err(|_| refuse("This cannot be read. Check the fields and send it again."))
}

/// A text others read: not longer than the field takes, and no contact in it.
fn check_text(e: &mut Errors, key: &str, text: &str, max: usize) {
    if text.chars().count() > max {
        e.insert(key.into(), format!("Use {max} characters or fewer"));
    } else if has_contact(text) {
        e.insert(key.into(), NO_CONTACT.into());
    }
}

/// The setup of an organization that shows its gigs outside; 404 while its board is closed.
async fn open_board(records: &Records, org: &str) -> ApiResult<setup::Setup> {
    crate::public::open_org(records, org).await?;
    let s = setup::load(records, org).await?;
    if s.open {
        Ok(s)
    } else {
        Err(ApiError::not_found("There is no gig board here."))
    }
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let gone = || {
        let now = Duration::from_secs(0);
        IndexOptions::builder().expire_after(now).build()
    };
    let one = IndexOptions::builder().unique(true).build();
    let plain = IndexOptions::default;
    for (table, keys, options) in [
        (people::PEOPLE, doc! { "org": 1, "email": 1 }, one),
        (people::PEOPLE, doc! { "expireAt": 1 }, gone()),
        (people::LINKS, doc! { "expireAt": 1 }, gone()),
        (people::LINKS, doc! { "person": 1 }, plain()),
        (people::INTERESTS, doc! { "org": 1, "gig": 1 }, plain()),
        (people::INTERESTS, doc! { "org": 1, "person": 1 }, plain()),
        (reveal::LOG, doc! { "expireAt": 1 }, gone()),
        (reveal::LOG, doc! { "org": 1, "at": -1 }, plain()),
    ] {
        let index = IndexModel::builder().keys(keys).options(options).build();
        db.collection::<Document>(table).create_index(index).await?;
    }
    Ok(())
}
