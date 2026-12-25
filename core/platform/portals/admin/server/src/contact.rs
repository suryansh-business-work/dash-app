//! Proving that a phone number is somebody's. Admin asks Communications for a one-time code (`admin.otp-requests.created`);
//! Communications has it sent by the organization's own connection (WhatsApp or SMS) and Integrations checks the code on a
//! page of its own, so a code never passes through here. Admin only hears how it stands (`communications.otp-logs.*`, whose
//! `source` is `admin.otp-requests:<id>`). A proof is kept for a day, in `_contact_proofs`.
//!
//! Two things use it: a member who wants their sign-in codes on WhatsApp or SMS (`code_channels`), and a person who is
//! about to sign up (`signup`). The second gets one token, once, which the sign-in portal can check against the hash it
//! hears in `admin.contact-proofs.created`.

use crate::onboarding::say;
use crate::people;
use crate::routes::one;
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp_access::hash;
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde_json::{Value, json};
use std::time::Duration;

const ROWS: &str = "_contact_proofs";
const ASKED: &str = "admin.otp-requests.created";
const SOURCE: &str = "admin.otp-requests:";
/// What this portal listens to of Communications.
pub const RESULTS: &str = "communications.otp-logs.*";
const KEPT: Duration = Duration::from_secs(86_400);
/// A token for an account is good this long.
pub const TOKEN_MINUTES: i64 = 15;
/// Two codes to one number within this many seconds are one too many.
const SPACING_MS: i64 = 60_000;

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(ROWS)
}

pub async fn ensure(records: &Records) -> ApiResult<()> {
    let ttl = IndexOptions::builder().expire_after(KEPT).build();
    let old = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(ttl)
        .build();
    let person = IndexModel::builder()
        .keys(doc! { "orgId": 1, "who": 1, "purpose": 1, "at": -1 })
        .build();
    rows(records).create_indexes([old, person]).await?;
    Ok(())
}

/// A phone number as people type it, written one way (`+` and digits), or why it is not one.
pub fn number(raw: &str) -> Result<String, &'static str> {
    const NO: &str = "Enter a phone number with its country code, like +91 98765 43210.";
    let raw = raw.trim();
    let odd = |c: char| !(c.is_ascii_digit() || c.is_whitespace() || "+-().".contains(c));
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if raw.contains(odd) || !(8..=15).contains(&digits.len()) || raw[1..].contains('+') {
        return Err(NO);
    }
    let plus = if raw.starts_with('+') { "+" } else { "" };
    Ok(format!("{plus}{digits}"))
}

/// What a code is asked for, and by whom.
pub struct Ask<'a> {
    /// `channel` (a member proves their own number) or `signup`.
    pub purpose: &'a str,
    /// The member's email; empty for a sign-up.
    pub who: &'a str,
    /// whatsapp or sms.
    pub channel: &'a str,
    /// The number, as [`number`] wrote it.
    pub identifier: &'a str,
    /// The hash of the secret the person holds (a sign-up only).
    pub secret: &'a str,
    pub ip: &'a str,
}

/// Asks Communications for a code. The answer is the id of the proof; how it goes is told in `look`.
pub async fn ask(records: &Records, org: &str, a: &Ask<'_>) -> ApiResult<String> {
    if !records.events {
        return Err(ApiError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "Codes cannot be sent from this server now.",
        ));
    }
    let id = token(12);
    let at = DateTime::now();
    let row = doc! {
        "_id": &id, "orgId": org, "purpose": a.purpose, "who": a.who, "channel": a.channel, "identifier": a.identifier,
        "secret": a.secret, "status": "asked", "at": at,
    };
    rows(records).insert_one(row).await?;
    let words = if a.purpose == "signup" {
        "Confirm your phone number"
    } else {
        "Confirm the number for your sign-in codes"
    };
    let values = json!({ "identifier": a.identifier, "channel": a.channel, "purpose": words, "userIp": a.ip });
    let data =
        json!({ "id": id, "title": "Code", "values": values, "source": null, "changed": [] });
    let ev = Envelope::new(ASKED, "admin", org, "admin@events", 0, data);
    say(records, vec![ev]).await?;
    Ok(id)
}

/// A code asked for this number a moment ago, which has not ended.
pub async fn just_asked(
    records: &Records,
    org: &str,
    purpose: &str,
    identifier: &str,
) -> ApiResult<bool> {
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - SPACING_MS);
    let found = rows(records)
        .find_one(doc! { "orgId": org, "purpose": purpose, "identifier": identifier, "at": { "$gte": since },
            "status": { "$in": ["asked", "sent"] } })
        .await?;
    Ok(found.is_some())
}

/// The proof with this id.
pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<Option<Document>> {
    Ok(rows(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?)
}

/// The latest proof of a member.
pub async fn latest(records: &Records, org: &str, who: &str) -> ApiResult<Option<Document>> {
    Ok(rows(records)
        .find_one(doc! { "orgId": org, "purpose": "channel", "who": who })
        .sort(doc! { "at": -1 })
        .await?)
}

/// How a proof stands, for the person who waits: `{ status, page?, error? }`. `page` is where the code is typed.
pub fn standing(row: &Document) -> Value {
    let status = row.get_str("status").unwrap_or("asked");
    let mut out =
        json!({ "status": status, "channel": row.get_str("channel").unwrap_or_default() });
    if status == "sent" && !row.get_str("page").unwrap_or_default().is_empty() {
        out["page"] = json!(row.get_str("page").unwrap_or_default());
    }
    if status == "failed" || status == "expired" {
        let why = row.get_str("error").unwrap_or_default();
        out["error"] = json!(if why.is_empty() {
            "The code did not work. Ask for a new one."
        } else {
            why
        });
    }
    out
}

/// Whether an event is one of Communications' about a code, and noted if it is about one of ours.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    if !ev.kind.starts_with("communications.otp-logs.") {
        return Ok(false);
    }
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix(SOURCE))
    else {
        return Ok(true);
    };
    let said = &ev.data["values"];
    let status = match said["status"].as_str() {
        Some(s @ ("sent" | "verified" | "failed" | "expired")) => s,
        _ => return Ok(true),
    };
    let mine = doc! { "_id": id, "orgId": &ev.org_id, "status": { "$ne": "verified" } };
    let text = |k: &str| {
        said[k]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect::<String>()
    };
    let mut set = doc! { "status": status, "error": text("error") };
    if !text("page").is_empty() {
        set.insert("page", text("page"));
    }
    if status == "verified" {
        set.insert("verifiedAt", DateTime::now());
    }
    let Some(row) = rows(records)
        .find_one_and_update(mine, doc! { "$set": set })
        .await?
    else {
        return Ok(true);
    };
    if status == "verified" && row.get_str("purpose").ok() == Some("channel") {
        let (who, channel) = (
            row.get_str("who").unwrap_or_default(),
            row.get_str("channel").unwrap_or_default(),
        );
        let number = row.get_str("identifier").unwrap_or_default();
        crate::code_channels::proved(records, &ev.org_id, who, channel, number).await?;
    }
    Ok(true)
}

/// Marks a proof of a sign-up as confirmed by something other than a code (Truecaller): the number, and the name and email
/// Truecaller holds for it (only a suggestion for the form).
pub async fn confirm(
    records: &Records,
    org: &str,
    id: &str,
    identifier: &str,
    hints: (&str, &str),
) -> ApiResult<()> {
    let set = doc! { "status": "verified", "identifier": identifier, "name": hints.0, "email": hints.1,
    "verifiedAt": DateTime::now() };
    rows(records)
        .update_one(doc! { "_id": id, "orgId": org }, doc! { "$set": set })
        .await?;
    Ok(())
}

/// A proof row for a sign-up that has no code (Truecaller): the person holds `secret`, the row its hash.
pub async fn open_signup(
    records: &Records,
    org: &str,
    channel: &str,
    secret: &str,
) -> ApiResult<String> {
    let id = token(12);
    let row = doc! { "_id": &id, "orgId": org, "purpose": "signup", "who": "", "channel": channel, "identifier": "",
    "secret": hash(secret), "status": "asked", "at": DateTime::now() };
    rows(records).insert_one(row).await?;
    Ok(id)
}

/// A signed profile is spent once: false when it was spent before.
pub async fn spend(records: &Records, org: &str, proof: &str) -> ApiResult<bool> {
    let row = doc! { "_id": format!("spent:{}", hash(proof)), "orgId": org, "purpose": "spent", "at": DateTime::now() };
    match rows(records).insert_one(row).await {
        Ok(_) => Ok(true),
        Err(e) if is_duplicate(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub fn is_duplicate(e: &mongodb::error::Error) -> bool {
    matches!(&*e.kind, mongodb::error::ErrorKind::Write(mongodb::error::WriteFailure::WriteError(w)) if w.code == 11000)
}

/// What a person who signs up gets once their number is proven: a token, once. The sign-in portal hears its hash.
pub async fn claim(
    records: &Records,
    org: &str,
    id: &str,
    secret: &str,
) -> ApiResult<Option<Value>> {
    let gone = || ApiError::not_found("This request is not known or has ended. Start again.");
    let found = get(records, org, id).await?.ok_or_else(gone)?;
    let right = found.get_str("secret").ok() == Some(hash(secret).as_str());
    if found.get_str("purpose").ok() != Some("signup") || !right {
        return Err(gone());
    }
    if found.get_str("status").ok() != Some("verified") {
        return Ok(None);
    }
    let fresh = token(32);
    let until = DateTime::from_millis(DateTime::now().timestamp_millis() + TOKEN_MINUTES * 60_000);
    let took = rows(records)
        .update_one(
            doc! { "_id": id, "orgId": org, "claimedAt": { "$exists": false } },
            doc! { "$set": { "claimedAt": DateTime::now(), "tokenHash": hash(&fresh), "tokenUntil": until } },
        )
        .await?;
    if took.modified_count == 0 {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "This number was already used to start an account. Start again.",
        ));
    }
    let number = found.get_str("identifier").unwrap_or_default();
    let via = found.get_str("channel").unwrap_or_default();
    let (name, email) = (
        found.get_str("name").unwrap_or_default(),
        found.get_str("email").unwrap_or_default(),
    );
    let values = json!({ "org": org, "phone": number, "via": via, "tokenHash": hash(&fresh),
        "expiresAt": crate::routes::now_rfc3339_in(TOKEN_MINUTES * 60) });
    let data = json!({ "id": id, "title": "Proof of a phone number", "values": values, "source": null, "changed": [] });
    // Without an organization on the event, so that the number stays out of audit logs.
    let ev = Envelope::new("admin.contact-proofs.created", "admin", "", "", 0, data);
    say(records, vec![ev]).await?;
    Ok(Some(
        json!({ "token": fresh, "phone": number, "via": via, "name": name, "email": email,
        "minutes": TOKEN_MINUTES }),
    ))
}

/// The refusal for a number somebody already has.
pub fn taken() -> ApiError {
    one(
        "phone",
        "This number already has an account. Sign in instead.",
    )
}

/// Whether this number is in use by a member's profile: its last ten digits are compared.
pub async fn number_taken(records: &Records, org: &str, phone: &str) -> ApiResult<bool> {
    let Some(key) = people::phone_key(phone) else {
        return Ok(false);
    };
    let all = records
        .all(org, people::PROFILES, &serde_json::Map::new())
        .await?;
    let same = |v: &serde_json::Map<String, Value>, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .and_then(people::phone_key)
            .as_deref()
            == Some(key.as_str())
    };
    Ok(all
        .iter()
        .any(|p| same(&p.values, "phone") || same(&p.values, "whatsapp")))
}
