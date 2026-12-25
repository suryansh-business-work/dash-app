//! Plivo and Vobiz fetch call instructions from an answer URL. Integrations serves it, signed and short-lived, so it
//! connects only the call it was made for. Calls people make from their browser ask at a fixed address of their
//! connection instead (`live_calls.rs` checks who calls).

use crate::signatures::same;
use crate::store::Conn;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

struct Signer {
    origin: String,
    key: Vec<u8>,
}

static SIGNER: OnceLock<Signer> = OnceLock::new();
const LIFETIME: i64 = 15 * 60;
/// How long the customer's phone rings.
const RING_SECONDS: u32 = 45;
/// Longer than the longest sentence before a recorded call takes.
const NOTICE_SECONDS: u32 = 30;

pub fn init(origin: &str, secret: &[u8]) {
    let key = Sha256::new()
        .chain_update(b"dashapp-voice-answer")
        .chain_update(secret)
        .finalize()
        .to_vec();
    let _ = SIGNER.set(Signer {
        origin: origin.trim_end_matches('/').to_owned(),
        key,
    });
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn mac(key: &[u8], parts: &[&str]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    for p in parts {
        mac.update(p.as_bytes());
        mac.update(b"|");
    }
    hex::encode(mac.finalize().into_bytes())
}

/// The call one link connects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dial {
    /// The number the customer sees.
    pub from: String,
    pub to: String,
    /// The carrier records the talk with the customer.
    pub record: bool,
    /// Where the carrier fetches what the customer hears when they pick up ([`notice_url`]); empty when nothing is said.
    pub notice: String,
    /// Where the carrier says what became of the customer's leg; empty when nobody listens.
    pub report_to: String,
}

fn sign(key: &[u8], d: &Dial, exp: i64) -> String {
    let rec = if d.record { "1" } else { "0" };
    let exp = exp.to_string();
    mac(key, &[&d.from, &d.to, &exp, rec, &d.report_to, &d.notice])
}

/// The link a carrier fetches once the agent picked up.
pub fn answer_url(d: &Dial) -> Option<String> {
    let s = SIGNER.get()?;
    let exp = now() + LIFETIME;
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("from", &d.from)
        .append_pair("to", &d.to)
        .append_pair("exp", &exp.to_string())
        .append_pair("rec", if d.record { "1" } else { "0" })
        .append_pair("cb", &d.report_to)
        .append_pair("say", &d.notice)
        .append_pair("sig", &sign(&s.key, d, exp))
        .finish();
    Some(format!("{}/api/voice/answer?{q}", s.origin))
}

/// Is this link ours, whole and still good?
pub fn valid(d: &Dial, exp: i64, sig: &str) -> bool {
    SIGNER
        .get()
        .is_some_and(|s| same(&sign(&s.key, d, exp), sig) && exp >= now())
}

/// An address of ours that is good for one thing only: `id` with a key nobody else can make.
fn address(at: &str, what: &str, id: &str) -> Option<String> {
    let s = SIGNER.get()?;
    let key = mac(&s.key, &[what, id]);
    Some(format!("{}/api/{at}/{id}/{key}", s.origin))
}

fn ours(what: &str, id: &str, key: &str) -> bool {
    SIGNER
        .get()
        .is_some_and(|s| same(&mac(&s.key, &[what, id]), key))
}

/// The address the browser calls of one connection ask what to do. It stays the same, so it can be set at the
/// carrier once.
pub fn browser_url(connection: &str) -> Option<String> {
    address("voice/browser", "browser", connection)
}

pub fn browser_valid(connection: &str, key: &str) -> bool {
    ours("browser", connection, key)
}

/// Where the carrier asks whose phone rings next for an incoming call (`pickup.rs`).
pub fn ring_url(connection: &str) -> Option<String> {
    address("voice/ring", "ring", connection)
}

pub fn ring_valid(connection: &str, key: &str) -> bool {
    ours("ring", connection, key)
}

/// Where the recording of one call can be heard (`recordings.rs`).
pub fn recording_url(delivery: &str) -> Option<String> {
    address("voice/recording", "recording", delivery)
}

pub fn recording_valid(delivery: &str, key: &str) -> bool {
    ours("recording", delivery, key)
}

/// The longest sentence said before a recorded call.
const NOTICE_MAX: usize = 200;

/// Where the carrier fetches what the customer hears before a recorded call of this connection; empty when the
/// calls are not recorded or nothing is to be said.
pub fn notice_url(conn: &Conn) -> String {
    if conn.cfg("record_calls") != "yes" || conn.cfg("record_notice").trim().is_empty() {
        return String::new();
    }
    address("voice/notice", "notice", &conn.id).unwrap_or_default()
}

pub fn notice_valid(connection: &str, key: &str) -> bool {
    ours("notice", connection, key)
}

/// The sentence as call XML. Only Twilio speaks Hindi.
pub fn notice_xml(conn: &Conn) -> String {
    let said: String = conn
        .cfg("record_notice")
        .trim()
        .chars()
        .take(NOTICE_MAX)
        .collect();
    let hindi = said.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c));
    let said = crate::messaging::xml_escape(&said);
    let spoken = match (conn.provider.id.as_str(), hindi) {
        ("twilio-voice", true) => format!("<Say language=\"hi-IN\">{said}</Say>"),
        ("twilio-voice", false) => format!("<Say>{said}</Say>"),
        _ => format!("<Speak>{said}</Speak>"),
    };
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response>{spoken}</Response>")
}

/// Where Truecaller tells who said yes (`truecaller.rs`).
pub fn truecaller_url(connection: &str) -> Option<String> {
    address("truecaller", "truecaller", connection)
}

pub fn truecaller_valid(connection: &str, key: &str) -> bool {
    ours("truecaller", connection, key)
}

/// The call XML that rings the customer. `reference` is the carrier's id of the agent's leg.
///
/// The carrier would fetch the answer link once more after the talk, and dial again, unless the dial has an `action`
/// that it does not follow.
pub fn xml(d: &Dial, reference: &str) -> String {
    let digits = |s: &str| -> String { s.chars().filter(char::is_ascii_digit).collect() };
    let record = if d.record {
        "<Record recordSession=\"true\" startOnDialAnswer=\"true\" redirect=\"false\" maxLength=\"3600\"/>"
    } else {
        ""
    };
    let told = |leg: &str| {
        let q = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("leg", leg)
            .append_pair("ref", reference)
            .finish();
        crate::messaging::xml_escape(&format!("{}?{q}", d.report_to))
    };
    let (action, events) = if d.report_to.is_empty() {
        let origin = SIGNER.get().map_or("", |s| s.origin.as_str());
        (format!("{origin}/api/voice/done"), String::new())
    } else {
        (
            told("dial"),
            format!(
                " callbackUrl=\"{}\" callbackMethod=\"POST\"",
                told("customer")
            ),
        )
    };
    // Without a key to press the call goes on by itself once the sentence is said.
    let notice = if d.notice.is_empty() {
        String::new()
    } else {
        let at = crate::messaging::xml_escape(&d.notice);
        format!(" confirmSound=\"{at}\" confirmTimeout=\"{NOTICE_SECONDS}\"")
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response>{record}<Dial callerId=\"{}\" timeout=\"{RING_SECONDS}\" action=\"{action}\" method=\"POST\" redirect=\"false\"{events}{notice}><Number>{}</Number></Dial></Response>",
        digits(&d.from),
        digits(&d.to)
    )
}

/// What a carrier is told when there is nothing (more) to do.
pub const NOTHING: &str =
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response><Hangup/></Response>";

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn query(url: &str) -> HashMap<String, String> {
        url::Url::parse(url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect()
    }

    #[test]
    fn signed_and_expiring() {
        init("https://integrations.dashapp.cloud/", b"k");
        let d = Dial {
            from: "911234567890".into(),
            to: "+919876543210".into(),
            ..Dial::default()
        };
        let url = answer_url(&d).unwrap();
        assert!(url.starts_with("https://integrations.dashapp.cloud/api/voice/answer?from=911234567890&to=%2B919876543210&exp="));
        let q = query(&url);
        let exp: i64 = q["exp"].parse().unwrap();
        assert!(valid(&d, exp, &q["sig"]));
        for other in [
            Dial {
                record: true,
                ..d.clone()
            },
            Dial {
                to: "+919999999999".into(),
                ..d.clone()
            },
            Dial {
                report_to: "https://x.example".into(),
                ..d.clone()
            },
            Dial {
                notice: "https://x.example".into(),
                ..d.clone()
            },
        ] {
            assert!(!valid(&other, exp, &q["sig"]), "{other:?}");
        }
        assert!(!valid(&d, exp + 1, &q["sig"]), "changed expiry");
        let old = now() - 1;
        let key = &SIGNER.get().unwrap().key;
        assert!(!valid(&d, old, &sign(key, &d, old)), "expired");
    }

    #[test]
    fn the_customer_is_dialled_once_and_both_ends_are_told() {
        init("https://integrations.dashapp.cloud/", b"k");
        let mut d = Dial {
            from: "+911234567890".into(),
            to: "+919876543210".into(),
            ..Dial::default()
        };
        let x = xml(&d, "");
        assert!(x.contains("<Dial callerId=\"911234567890\" timeout=\"45\" action=\"https://integrations.dashapp.cloud/api/voice/done\" method=\"POST\" redirect=\"false\"><Number>919876543210</Number></Dial>"), "{x}");
        assert!(!x.contains("<Record"));
        assert!(!x.contains("confirmSound"));
        d.record = true;
        d.notice = "https://i.example/api/voice/notice/c/k".into();
        d.report_to = "https://i.example/api/inbound/c/t".into();
        let x = xml(&d, "r&1");
        assert!(x.contains("<Record recordSession"));
        assert!(x.contains(
            " confirmSound=\"https://i.example/api/voice/notice/c/k\" confirmTimeout=\"30\"><Number>"
        ));
        assert!(
            x.contains("action=\"https://i.example/api/inbound/c/t?leg=dial&amp;ref=r%261\""),
            "{x}"
        );
        assert!(x.contains("callbackUrl=\"https://i.example/api/inbound/c/t?leg=customer&amp;ref=r%261\" callbackMethod=\"POST\""));
    }

    #[test]
    fn the_browser_address_belongs_to_one_connection() {
        init("https://integrations.dashapp.cloud/", b"k");
        let url = browser_url("c1").unwrap();
        let key = url.rsplit('/').next().unwrap();
        assert!(browser_valid("c1", key));
        assert!(!browser_valid("c2", key));
    }
}
