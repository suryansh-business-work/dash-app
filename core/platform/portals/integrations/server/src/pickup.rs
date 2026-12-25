//! Incoming calls that ring people. With "Ring people" on for a calling connection the caller hears a short pause while
//! the CRM says who should take the call (`call.route`: the phones, the best first, and `last`, the one after all of
//! them, such as an AI agent's); each phone rings in turn, then the connection's shared phone (unless `only` those
//! named ring), then the last one, and when nobody takes it the caller hears the connection's message. The carrier
//! asks at `/api/voice/ring/{connection}/{key}` for every step. How it ended goes to the portals as
//! `integrations.inbound-calls.updated`. Twilio, Plivo and Vobiz.

use crate::http::truncate;
use crate::inbound::queue;
use crate::messaging::xml_escape;
use crate::oauth::value_str;
use crate::rings::Ring;
use crate::store::{self, Conn};
use crate::webhooks::{expires, expiry};
use crate::{Integrations, voice};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// The switch on a connection, its shared phone and what a caller hears when nobody answers.
pub const SETTING: &str = "ring_people";
const SHARED: &str = "ring_phone";
const MESSAGE: &str = "no_answer_message";
const USUAL_MESSAGE: &str =
    "Sorry, nobody can take your call right now. We will call you back as soon as we can.";
/// Who takes the calls that ring now.
const COLL: &str = "_ring_people";
const KEPT: Duration = Duration::from_secs(3600);
/// How long the caller waits for the CRM to say who takes the call.
const PAUSE: u32 = 3;
const RING_SECONDS: u32 = 20;
const MOST_PHONES: usize = 4;
const STEPS: Limit = Limit::per_minute(600, 600);

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, COLL).await
}

pub fn on(conn: &Conn) -> bool {
    conn.provider.field(SETTING).is_some() && conn.cfg(SETTING) == "yes"
}

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/voice/ring/{id}/{key}", get(step).post(step))
        .layer(Extension(ext))
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

fn row(conn: &str, reference: &str) -> String {
    hex::encode(Sha256::digest(format!("{conn}|{reference}")))
}

/// The CRM says whose phones ring for a call, the best first (`call.route`).
pub async fn route(records: &Records, conn: &Conn, args: &Value) -> Result<Value, String> {
    if !on(conn) {
        return Err("Incoming calls of this connection do not ring people.".into());
    }
    let reference = value_str(&args["reference"]);
    if reference.is_empty() {
        return Err("Say which call.".into());
    }
    let phones = args["phones"].as_array().cloned().unwrap_or_default();
    let phones: Vec<String> = phones
        .iter()
        .map(value_str)
        .filter(|p| (7..=15).contains(&digits(p).len()))
        .take(MOST_PHONES)
        .collect();
    let count = phones.len();
    let last = value_str(&args["last"]);
    let only = args["only"] == json!(true);
    let set = doc! { "$set": { "org": &conn.org, "phones": phones, "last": last, "only": only, "expireAt": expiry(KEPT) } };
    records
        .db
        .collection::<Document>(COLL)
        .update_one(doc! { "_id": row(&conn.id, &reference) }, set)
        .upsert(true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "phones": count }))
}

/// The phones of one call: those the CRM named, the shared one and the last one; never the caller's own.
async fn phones(records: &Records, conn: &Conn, r: &Ring) -> ApiResult<Vec<String>> {
    let kept = records
        .db
        .collection::<Document>(COLL)
        .find_one(doc! { "_id": row(&conn.id, &r.reference) })
        .await?;
    let kept = kept.unwrap_or_default();
    let named = kept.get_array("phones").cloned().unwrap_or_default();
    let last = kept.get_str("last").unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let shared = if kept.get_bool("only").unwrap_or(false) {
        String::new()
    } else {
        conn.cfg(SHARED)
    };
    let named = named.iter().filter_map(|p| p.as_str());
    for p in named.chain([&*shared, last]) {
        let own = digits(p);
        if own.len() >= 7 && own != digits(&r.from) && !out.iter().any(|o| digits(o) == own) {
            out.push(p.to_owned());
        }
    }
    Ok(out)
}

fn reply(inside: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Response>{inside}</Response>")
}

pub fn xml(body: String) -> Response {
    ([(header::CONTENT_TYPE, "application/xml")], body).into_response()
}

fn step_url(conn: &Conn, r: &Ring, n: usize) -> String {
    let at = voice::ring_url(&conn.id).unwrap_or_default();
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("n", &n.to_string())
        .append_pair("ref", &r.reference)
        .append_pair("from", &r.from)
        .append_pair("to", &r.to)
        .finish();
    xml_escape(&format!("{at}?{q}"))
}

/// The first answer to a ringing call: a moment for the CRM, then the first phone.
pub fn first(conn: &Conn, r: &Ring) -> String {
    let next = step_url(conn, r, 0);
    let pause = if conn.provider.id == "twilio-voice" {
        "Pause"
    } else {
        "Wait"
    };
    reply(&format!(
        "<{pause} length=\"{PAUSE}\"/><Redirect method=\"POST\">{next}</Redirect>"
    ))
}

/// The number the phones that ring see: carriers only let a call out with a number of the account.
fn caller_id(conn: &Conn, r: &Ring) -> String {
    let own = [conn.cfg("from"), r.to.clone()];
    own.into_iter().find(|c| !c.is_empty()).unwrap_or_default()
}

fn dial(conn: &Conn, r: &Ring, phone: &str, n: usize) -> String {
    let next = step_url(conn, r, n + 1);
    let caller = &*caller_id(conn, r);
    let record = conn.cfg("record_calls") == "yes";
    if conn.provider.id == "twilio-voice" {
        let record = if record {
            " record=\"record-from-answer\""
        } else {
            ""
        };
        return reply(&format!(
            "<Dial callerId=\"{}\" timeout=\"{RING_SECONDS}\" action=\"{next}\" method=\"POST\"{record}><Number>{}</Number></Dial>",
            xml_escape(caller),
            xml_escape(phone)
        ));
    }
    let record = if record {
        "<Record recordSession=\"true\" startOnDialAnswer=\"true\" redirect=\"false\" maxLength=\"3600\"/>"
    } else {
        ""
    };
    reply(&format!(
        "{record}<Dial callerId=\"{}\" timeout=\"{RING_SECONDS}\" action=\"{next}\" method=\"POST\" redirect=\"true\"><Number>{}</Number></Dial>",
        digits(caller),
        digits(phone)
    ))
}

fn sorry(conn: &Conn) -> String {
    let said = conn.cfg(MESSAGE);
    let said = if said.trim().is_empty() {
        USUAL_MESSAGE
    } else {
        said.trim()
    };
    let tag = if conn.provider.id == "twilio-voice" {
        "Say"
    } else {
        "Speak"
    };
    let said = xml_escape(&truncate(said, 500));
    reply(&format!("<{tag}>{said}</{tag}><Hangup/>"))
}

type Fields = HashMap<String, String>;

/// Every step of a ringing call: did the phone that rang take it, and which one rings next.
async fn step(
    State(state): State<AppState>,
    Extension(ext): Extension<Arc<Integrations>>,
    Path((id, key)): Path<(String, String)>,
    headers: HeaderMap,
    Query(q): Query<Fields>,
    body: Bytes,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    let limiter = &state.limiter;
    limiter.check("voice-ring", ip.as_deref(), &id, STEPS)?;
    let gone = || ApiError::not_found("No such address.");
    if !voice::ring_valid(&id, &key) {
        return Err(gone());
    }
    let records = &state.records;
    let found: Option<Document> = store::coll(&records.db)
        .find_one(doc! { "_id": &id, "active": { "$ne": false } })
        .await?;
    let conn = store::open(&ext.vault, &found.ok_or_else(gone)?).map_err(ApiError::bad_request)?;
    let posted: Fields = url::form_urlencoded::parse(&body).into_owned().collect();
    let asked = |k: &str| q.get(k).cloned().unwrap_or_default();
    let said = |k: &str| {
        posted
            .get(k)
            .or_else(|| q.get(k))
            .cloned()
            .unwrap_or_default()
    };
    let r = Ring {
        from: asked("from"),
        to: asked("to"),
        reference: asked("ref"),
        name: String::new(),
    };
    let n: usize = asked("n").parse().unwrap_or(0);
    let phones = phones(records, &conn, &r).await?;
    if n > 0 {
        let ended = [said("DialCallStatus"), said("DialStatus")];
        if ended
            .iter()
            .any(|s| matches!(s.as_str(), "completed" | "answered"))
        {
            let seconds = [said("DialCallDuration"), said("DialBLegDuration")];
            let seconds = seconds.iter().find_map(|s| s.parse::<i64>().ok());
            let by = phones.get(n - 1).map(String::as_str);
            tell(records, &conn, &r, by, seconds).await?;
            return Ok(xml(voice::NOTHING.to_owned()));
        }
    }
    if let Some(phone) = phones.get(n) {
        return Ok(xml(dial(&conn, &r, phone, n)));
    }
    tell(records, &conn, &r, None, None).await?;
    Ok(xml(sorry(&conn)))
}

/// Tells the portals who took a call, or that nobody did. The carrier may ask twice: it is told once.
async fn tell(
    records: &Records,
    conn: &Conn,
    r: &Ring,
    phone: Option<&str>,
    seconds: Option<i64>,
) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let key = crate::rings::key(conn, r);
    let mut ev = Envelope::new(
        "integrations.inbound-calls.updated",
        "integrations",
        &conn.org,
        "integrations@events",
        0,
        json!({ "id": key, "title": r.from, "changed": ["status"], "source": null, "values": {
            "from": r.from, "to": r.to, "reference": r.reference, "provider": conn.provider.id, "connection": conn.id,
            "status": if phone.is_some() { "answered" } else { "missed" }, "phone": phone, "seconds": seconds,
            "callerId": caller_id(conn, r),
        } }),
    );
    ev.id = format!("rang-{key}");
    queue(records, &ev).await
}
