//! Calls people make to an organization's number. A calling provider (Twilio, Plivo, Vobiz, Exotel) posts the ringing call
//! to the connection's address; it becomes one `integrations.inbound-calls.created` event in one shape, whatever the
//! provider's own is: `from` (the caller), `to` (the number that was called), `reference` (the carrier's id of the
//! call), `provider`, `connection` and perhaps `contact`. Communications writes the call and picks who takes it.

use crate::inbound::queue;
use crate::oauth::value_str;
use crate::store::Conn;
use mongodb::bson::DateTime;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// A call that rings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ring {
    pub from: String,
    pub to: String,
    pub reference: String,
    /// The caller's name, when the carrier knows it.
    pub name: String,
}

/// The first of `keys` that holds something.
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| value_str(&v[*k]))
        .map(|s| s.trim().to_owned())
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// A ringing call in a provider's post. What ended, a call somebody made out and every other kind of post is none.
pub fn read(conn: &Conn, v: &Value) -> Option<Ring> {
    let id = match conn.provider.id.as_str() {
        "twilio-voice" => "CallSid",
        "plivo-voice" | "vobiz" => "CallUUID",
        "exotel" => "CallSid",
        _ => return None,
    };
    let direction = first(v, &["Direction", "CallDirection"]).to_lowercase();
    if !matches!(direction.as_str(), "inbound" | "incoming") {
        return None;
    }
    let status = first(v, &["CallStatus", "Status"]).to_lowercase();
    if !matches!(
        status.as_str(),
        "" | "ringing" | "in-progress" | "ongoing" | "startapp"
    ) {
        return None;
    }
    let ring = Ring {
        from: first(v, &["From", "CallFrom", "Caller"]),
        to: first(v, &["To", "CallTo", "Called"]),
        reference: first(v, &[id]),
        name: first(v, &["CallerName"]),
    };
    (!ring.from.is_empty() && !ring.reference.is_empty()).then_some(ring)
}

/// The same call always has the same key.
pub fn key(conn: &Conn, r: &Ring) -> String {
    hex::encode(&Sha256::digest(format!("{}|{}", conn.id, r.reference))[..16])
}

/// Tells the portals that a call rings. The carrier posts again when it is unsure the first post arrived: the same
/// call always has the same event id, so it is told once.
pub async fn tell(records: &Records, conn: &Conn, r: &Ring) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let key = key(conn, r);
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let at = DateTime::now().try_to_rfc3339_string().unwrap_or_default();
    let mut ev = Envelope::new(
        "integrations.inbound-calls.created",
        "integrations",
        &conn.org,
        "integrations@events",
        0,
        json!({ "id": key, "title": r.from, "changed": [], "source": null, "values": {
            "from": r.from, "to": r.to, "reference": r.reference, "provider": conn.provider.id,
            "connection": conn.id, "contact": some(&r.name), "at": at,
            "ringsPeople": crate::pickup::on(conn),
        } }),
    );
    ev.id = format!("ring-{key}");
    queue(records, &ev).await
}
