//! What people write back. A WhatsApp message (`integrations.inbound-messages.created`), an email
//! (`integrations.inbound-emails.created`) or a direct message on a social network is a reply to the last campaign
//! that reached its writer, and ends the sequences they are in. STOP on WhatsApp, or an email that says no more than
//! "unsubscribe", is a no to marketing instead; START brings the person back.
//!
//! The words of a message are only looked at, never kept here.

use crate::common::s;
use crate::util::{email_key, instant, now_ms, parse_instant, text};
use crate::{api_outreach, api_preferences, campaign_engine, contacts, do_not_contact, social};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

const MESSAGE: &str = "integrations.inbound-messages.created";
const MAIL: &str = "integrations.inbound-emails.created";
/// A message that is one of these, and nothing else, asks for silence or takes it back.
const STOP: [&str; 6] = [
    "stop",
    "stop all",
    "stop promotions",
    "unsubscribe",
    "unsubscribe me",
    "opt out",
];
const START: [&str; 3] = ["start", "unstop", "subscribe"];
/// Who the changes are made as.
const BY: &str = "replies@dashapp.cloud";
/// A contact's last activity moves at most once in this time.
const HOUR: i64 = 3_600_000;

pub fn bindings() -> [String; 2] {
    [MESSAGE.into(), MAIL.into()]
}

pub use crate::winback::phone_key;

/// The field and what it holds, for whoever has this address, however the number is written.
fn whose(channel: &str, address: &str) -> Option<Document> {
    if channel == "email" {
        let key = Some(email_key(address)).filter(|e| !e.is_empty())?;
        return Some(doc! { "values.email": key });
    }
    let digits: Vec<String> = phone_key(address)?.chars().map(String::from).collect();
    let like = format!("{}[^0-9]*$", digits.join("[^0-9]*"));
    Some(doc! { "values.phone": { "$regex": like } })
}

/// The contacts with this email address or phone number.
pub async fn contacts_of(
    records: &Records,
    org: &str,
    channel: &str,
    address: &str,
) -> ApiResult<Vec<RecordView>> {
    let Some(mut f) = whose(channel, address) else {
        return Ok(Vec::new());
    };
    f.insert("orgId", org);
    f.insert("deletedAt", Bson::Null);
    let found = records.coll("contacts").find(f).limit(50).await?;
    let docs: Vec<Document> = found.try_collect().await?;
    Ok(docs.iter().map(RecordView::from_doc).collect())
}

/// Small letters and digits with single spaces: "STOP!" is "stop".
fn plain(words: &str) -> String {
    let keep = |c: char| if c.is_alphanumeric() { c } else { ' ' };
    let all: String = words.to_lowercase().chars().map(keep).collect();
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The person did something just now, and their sequences end.
async fn wrote(
    records: &Records,
    org: &str,
    contact: &RecordView,
    (status, what): (&str, &str),
    at: i64,
) -> ApiResult<()> {
    let last = text(&contact.values, "lastActivity").and_then(|t| parse_instant(&t));
    if last.is_none_or(|l| l + HOUR < at) {
        let mut set = Map::new();
        set.insert("lastActivity".into(), json!(instant(at)));
        social::keep(records, org, "contacts", &contact.id, &set, BY).await?;
    }
    api_outreach::stop_for(records, org, &contact.id, status, what, at).await
}

/// A direct message on a social network.
pub async fn direct(
    records: &Records,
    org: &str,
    contact: Option<String>,
    handle: &str,
    at: i64,
) -> ApiResult<()> {
    let who = match contact {
        Some(id) => records.get(org, "contacts", &id).await?,
        None => contacts::known(records, org, "", "", handle).await?,
    };
    match who.filter(|c| c.deleted_at.is_none()) {
        Some(c) => {
            let what = ("replied", "Replied in a direct message");
            wrote(records, org, &c, what, at).await
        }
        None => Ok(()),
    }
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    let v = &ev.data["values"];
    let (channel, words) = match ev.kind.as_str() {
        MESSAGE => ("whatsapp", s(&v["text"])),
        MAIL => ("email", first_line(v)),
        _ => return Ok(false),
    };
    let org = ev.org_id.as_str();
    let from = s(&v["from"]);
    if channel == "email" && v["automated"] == true {
        returned(records, org, &from, &s(&v["text"])).await?;
        return Ok(true);
    }
    let Some(address) = whose(channel, &from) else {
        return Ok(true);
    };
    let at = parse_instant(&s(&v["at"]))
        .or_else(|| parse_instant(&ev.occurred_at))
        .unwrap_or_else(now_ms);
    let said = plain(&words);
    let whatsapp = channel == "whatsapp";
    if whatsapp && START.contains(&said.as_str()) {
        do_not_contact::came_back(records, org, channel, &from, BY).await?;
        api_preferences::whatsapp(records, org, &from, true, "whatsapp", BY).await?;
        return Ok(true);
    }
    let stop = STOP.contains(&said.as_str());
    let (mark, how) = match (stop, whatsapp) {
        (true, true) => ("unsubscribedAt", ("opted-out", "Wrote STOP on WhatsApp")),
        (true, false) => ("unsubscribedAt", ("opted-out", "Asked by email to stop")),
        (false, true) => ("repliedAt", ("replied", "Replied on WhatsApp")),
        (false, false) => ("repliedAt", ("replied", "Replied by email")),
    };
    if stop && whatsapp {
        let why = ("unsubscribed", "whatsapp", "");
        do_not_contact::block(records, org, channel, &from, why, BY).await?;
        api_preferences::whatsapp(records, org, &from, false, "whatsapp", BY).await?;
    } else if stop {
        api_preferences::change(records, org, &from, "marketing", false, "reply", BY, None).await?;
    }
    campaign_engine::answered(records, org, channel, address, mark, at).await?;
    for c in contacts_of(records, org, channel, &from).await? {
        wrote(records, org, &c, how, at).await?;
    }
    Ok(true)
}

/// The first line somebody wrote; the subject when the email is empty.
fn first_line(v: &Value) -> String {
    let body = s(&v["text"]);
    let line = body.lines().map(str::trim).find(|l| !l.is_empty());
    line.map_or_else(|| s(&v["subject"]), str::to_owned)
}

/// A mail server says an email could not be delivered: an address that is a contact and is gone for good is not
/// written to again. Anybody can send such a mail, so only a contact's address counts, and it only ever stops mail.
async fn returned(records: &Records, org: &str, from: &str, words: &str) -> ApiResult<()> {
    let from = from.to_lowercase();
    let server = ["mailer-daemon@", "postmaster@"]
        .iter()
        .any(|p| from.starts_with(p));
    let Some(reason) = do_not_contact::verdict(words).filter(|_| server) else {
        return Ok(());
    };
    let ends = |c: char| c.is_whitespace() || "<>()[]\"';:,".contains(c);
    let mut seen: Vec<String> = Vec::new();
    for a in words.split(ends) {
        let a = email_key(a.trim_end_matches('.'));
        if seen.len() < 10 && portal_engine::values::is_email(&a) && !seen.contains(&a) {
            seen.push(a);
        }
    }
    // The first contact it names: further down it quotes the email, with other people's addresses.
    for a in seen {
        if !contacts_of(records, org, "email", &a).await?.is_empty() {
            let why = (reason, "report", "A mail server sent it back");
            do_not_contact::block(records, org, "email", &a, why, BY).await?;
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_alone_is_a_stop() {
        for (said, is) in [
            ("STOP!", true),
            (" Stop  all. ", true),
            ("Stop by tomorrow?", false),
            ("", false),
        ] {
            assert_eq!(STOP.contains(&plain(said).as_str()), is, "{said}");
        }
        assert_eq!(
            first_line(&json!({ "text": "\n  Unsubscribe \n> Hi", "subject": "x" })),
            "Unsubscribe"
        );
        assert_eq!(
            first_line(&json!({ "text": " ", "subject": "unsubscribe" })),
            "unsubscribe"
        );
    }
}
