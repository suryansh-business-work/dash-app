//! Emails to one person: Admin writes them, Communications sends them by the organization's own mail settings
//! (`admin.mails.created`) and says how it went (`communications.messages.*`, whose `source` is `admin.mails:<id>`).
//! They are marked secret, so no other portal and no log gets their text.

use crate::onboarding::say;
use crate::routes::invalid;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mail::escape;
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::values::FieldErrors;
use serde_json::{Value, json};

const ASKED: &str = "admin.mails.created";
const SOURCE: &str = "admin.mails:";

pub struct Letter<'a> {
    pub to: &'a str,
    /// transactional (always sent) or marketing (not to somebody who unsubscribed, and with a link to do so).
    pub category: &'a str,
    pub subject: &'a str,
    /// HTML.
    pub body: String,
}

pub fn paragraph(text: &str) -> String {
    let lines = escape(text.trim()).replace('\n', "<br>");
    format!("<p style=\"margin:0 0 12px\">{lines}</p>")
}

/// The subject and the text of a letter to many, trimmed; one of the wrong length is refused.
pub fn words<'a>(subject: &'a str, text: &'a str) -> ApiResult<(&'a str, &'a str)> {
    let (subject, text) = (subject.trim(), text.trim());
    let mut wrong = FieldErrors::new();
    if subject.is_empty() || subject.chars().count() > 150 {
        wrong.insert("subject".into(), "Use from 1 to 150 characters.".into());
    }
    if text.is_empty() || text.chars().count() > 4000 {
        wrong.insert("text".into(), "Use from 1 to 4000 characters.".into());
    }
    if wrong.is_empty() {
        Ok((subject, text))
    } else {
        Err(invalid(wrong))
    }
}

/// Refused when this server sends no emails now.
pub fn can_send(records: &Records) -> ApiResult<()> {
    if records.events {
        return Ok(());
    }
    let m = "Emails cannot be sent from this server now.";
    Err(ApiError::new(
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        m,
    ))
}

/// An id for a letter, to find it again when its result comes.
pub fn new_id() -> String {
    token(12)
}

pub fn envelope(org: &str, by: &str, id: &str, l: &Letter<'_>) -> Envelope {
    let values = json!({ "status": "queued", "channel": "email", "category": l.category, "email": l.to, "subject": l.subject,
        "body": l.body, "secret": true });
    let data =
        json!({ "id": id, "title": "Email", "source": null, "changed": [], "values": values });
    Envelope::new(ASKED, "admin", org, by, 0, data)
}

pub async fn send(records: &Records, org: &str, by: &str, l: Letter<'_>) -> ApiResult<()> {
    say(records, vec![envelope(org, by, &new_id(), &l)]).await
}

/// What became of one of these letters: its id, `sent`, `skipped` (they unsubscribed) or `failed`, and why.
pub fn result(ev: &Envelope) -> Option<(&str, &'static str, &str)> {
    let id = ev.data["source"].as_str()?.strip_prefix(SOURCE)?;
    let values: &Value = &ev.data["values"];
    let status = match values["status"].as_str()? {
        "sent" | "delivered" | "read" => "sent",
        "skipped" => "skipped",
        "failed" | "cancelled" => "failed",
        _ => return None,
    };
    Some((id, status, values["error"].as_str().unwrap_or_default()))
}
