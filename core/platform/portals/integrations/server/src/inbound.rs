//! Messages people send to an organization's WhatsApp number. The provider posts them to an address of the connection
//! (`/api/inbound/<connection>/<token>`, shown under "Receive messages and reports"; `webhooks.rs` takes the posts);
//! each becomes an `integrations.inbound-messages.created` event in one shape, whatever the provider's own is.
//!
//! The portals also hear which numbers an organization has: `integrations.numbers.created`, `.updated`, `.deleted`.

use crate::oauth::value_str;
use crate::providers::{self, Category};
use crate::routes::{Ext, manager, opened};
use crate::store::{self, Conn, Status};
use crate::{Integrations, gateway, receipts, signatures, social_sync, vault};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// A portal that starts asks for what it missed.
pub const SNAPSHOT: &str = "platform.snapshot.requested";
const MESSAGE: &str = "integrations.inbound-messages.created";
/// The portals that keep the organization's numbers.
const NUMBER_PORTALS: [&str; 2] = ["agents", "ai"];
/// The modules other portals keep a copy of, and which portals do.
const KEPT: [(&str, &[&str]); 3] = [
    (
        "templates",
        &[
            "communications",
            "marketing",
            "workflows",
            "agents",
            "ai",
            "crm",
        ],
    ),
    ("message-rates", &["marketing"]),
    ("ai-models", &["ai"]),
];

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/inbound", post(address))
        .layer(Extension(ext))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AddressBody {
    /// Make a new address; the old one stops working.
    renew: bool,
}

/// The public address of a connection.
pub fn url(origin: &str, id: &str, token: &str) -> String {
    format!("{}/api/inbound/{id}/{token}", origin.trim_end_matches('/'))
}

/// The secret part of the connection's address, made the first time it is needed.
pub async fn ensure_token(records: &Records, d: &Document, renew: bool) -> ApiResult<String> {
    if let Some(t) = token_of(d).filter(|_| !renew) {
        return Ok(t.to_owned());
    }
    let fresh = vault::token(32);
    let id = d.get_str("_id").unwrap_or_default();
    let mut only = doc! { "_id": id };
    if !renew {
        // Two messages at once make one address.
        only.insert("inbound.token", doc! { "$exists": false });
    }
    let coll = store::coll(&records.db);
    let done = coll
        .update_one(only, doc! { "$set": { "inbound.token": &fresh } })
        .await?;
    if done.matched_count > 0 {
        return Ok(fresh);
    }
    let now = coll.find_one(doc! { "_id": id }).await?;
    now.as_ref()
        .and_then(token_of)
        .map(str::to_owned)
        .ok_or_else(|| ApiError::not_found("No such connection."))
}

/// The connection's address for what its provider posts, made the first time it is asked for.
async fn address(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<AddressBody>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let (d, conn) = opened(&ext, &state, &org, &id).await?;
    let messages = conn.provider.category == Category::Whatsapp;
    let reports = receipts::supported(&conn.provider.id);
    let payments = gateway::of(&conn.provider.id).is_some_and(gateway::Gateway::posts);
    let social = social_sync::posts(&conn.provider.id);
    if !messages && !reports && !payments && !social {
        return Err(ApiError::bad_request(
            "This provider posts neither messages nor delivery reports.",
        ));
    }
    let meta = is_meta(&conn.provider.id) || social;
    let token = ensure_token(&state.records, &d, body.renew).await?;
    let last = d
        .get_document("inbound")
        .ok()
        .and_then(|i| i.get_datetime("lastAt").ok())
        .and_then(|at| at.try_to_rfc3339_string().ok());
    Ok(Json(json!({
        "url": url(&state.cfg.public_origin, &id, &token),
        "messages": messages,
        "reports": reports,
        "payments": payments,
        "social": social,
        // Twilio and its like are told with each message where to report it.
        "automatic": receipts::told_per_message(&conn.provider.id),
        // Meta asks for a verify token of its own; it is the same secret.
        "verifyToken": meta.then_some(&token),
        // Can the provider prove that a post is its own, and does the connection hold the key that checks it?
        "signed": signatures::configured(&conn),
        "lastAt": last,
    })))
}

pub fn token_of(d: &Document) -> Option<&str> {
    d.get_document("inbound").ok()?.get_str("token").ok()
}

fn is_meta(provider: &str) -> bool {
    matches!(provider, "meta-whatsapp" | "wapi")
}

/// One message as the portals get it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    /// The organization's number it came to, when the provider says.
    pub number: String,
    pub from: String,
    pub name: String,
    pub id: String,
    /// text | button | list | media | location | other
    pub kind: &'static str,
    pub text: String,
    /// The id of the button or list row that was chosen.
    pub reply_id: String,
    pub media_url: String,
    pub media_type: String,
    pub at: Option<i64>,
}

pub async fn tell_message(records: &Records, conn: &Conn, m: &Message) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let at =
        m.at.map_or_else(DateTime::now, |s| DateTime::from_millis(s * 1000))
            .try_to_rfc3339_string()
            .unwrap_or_default();
    // Providers post a message again when they are unsure it arrived: the same one always has the same ids.
    let key = if m.id.is_empty() {
        uuid::Uuid::new_v4().simple().to_string()
    } else {
        hex::encode(&Sha256::digest(format!("{}|{}", conn.id, m.id))[..16])
    };
    let title = if m.name.is_empty() { &m.from } else { &m.name };
    let mut ev = Envelope::new(
        MESSAGE,
        "integrations",
        &conn.org,
        "integrations@events",
        0,
        json!({ "id": key, "title": title, "changed": [], "source": null, "values": {
            "channel": "whatsapp", "connection": conn.id, "number": some(&m.number), "from": m.from,
            "name": some(&m.name), "messageId": some(&m.id), "kind": m.kind, "text": m.text,
            "replyId": some(&m.reply_id), "mediaUrl": some(&m.media_url), "mediaType": some(&m.media_type),
            "at": at,
        } }),
    );
    ev.id = format!("inbound-{key}");
    queue(records, &ev).await
}

pub async fn queue(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let outbox = records.db.collection::<Document>(OUTBOX);
    match outbox.insert_one(ev.outbox_doc()).await {
        Err(e) if !store::duplicate(&e) => return Err(e.into()),
        _ => {}
    }
    records.outbox_ready.notify_one();
    Ok(())
}

/// The first of `keys` that holds something.
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|k| v.pointer(k))
        .map(value_str)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// Seconds since 1970 from a number or text of seconds or milliseconds.
fn seconds(v: &Value) -> Option<i64> {
    let n = v
        .as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))?;
    Some(if n > 100_000_000_000 { n / 1000 } else { n })
}

fn digits(s: &str) -> String {
    let d: String = s.chars().filter(char::is_ascii_digit).collect();
    if d.is_empty() { d } else { format!("+{d}") }
}

/// The messages in a provider's post. Status reports and the organization's own messages are none.
pub fn read(conn: &Conn, v: &Value) -> Vec<Message> {
    let found = match conn.provider.id.as_str() {
        "meta-whatsapp" | "wapi" => meta(v),
        "wati" => wati(v).into_iter().collect(),
        "gupshup" => gupshup(v).into_iter().collect(),
        "interakt" => interakt(v).into_iter().collect(),
        "aisensy" => aisensy(v).into_iter().collect(),
        _ => Vec::new(),
    };
    found
        .into_iter()
        .filter(|m| !m.from.is_empty())
        .map(|mut m| {
            if m.number.is_empty() {
                m.number = number_of(conn);
            }
            m.text = m.text.trim().chars().take(4096).collect();
            m
        })
        .collect()
}

fn media_kind(kind: &str) -> bool {
    matches!(
        kind,
        "image" | "video" | "audio" | "voice" | "document" | "file" | "sticker"
    )
}

fn meta(v: &Value) -> Vec<Message> {
    let each = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for change in each(&v["entry"]).iter().flat_map(|e| each(&e["changes"])) {
        let value = &change["value"];
        let contacts = each(&value["contacts"]);
        for m in each(&value["messages"]) {
            let kind = value_str(&m["type"]);
            let from = value_str(&m["from"]);
            let mut msg = Message {
                number: digits(&value_str(&value["metadata"]["display_phone_number"])),
                name: contacts
                    .iter()
                    .find(|c| c["wa_id"] == m["from"])
                    .map(|c| value_str(&c["profile"]["name"]))
                    .unwrap_or_default(),
                from: digits(&from),
                id: value_str(&m["id"]),
                at: seconds(&m["timestamp"]),
                kind: "other",
                ..Message::default()
            };
            match kind.as_str() {
                "text" => {
                    msg.kind = "text";
                    msg.text = value_str(&m["text"]["body"]);
                }
                // The answer to a template's quick-reply button.
                "button" => {
                    msg.kind = "button";
                    msg.text = value_str(&m["button"]["text"]);
                    msg.reply_id = value_str(&m["button"]["payload"]);
                }
                "interactive" => {
                    let i = &m["interactive"];
                    let (kind, r) = if i["list_reply"].is_object() {
                        ("list", &i["list_reply"])
                    } else {
                        ("button", &i["button_reply"])
                    };
                    msg.kind = kind;
                    msg.text = value_str(&r["title"]);
                    msg.reply_id = value_str(&r["id"]);
                }
                "location" => {
                    msg.kind = "location";
                    msg.text = place(&m["location"]);
                }
                k if media_kind(k) => {
                    // Meta keeps the file behind the organization's own token, so there is no address to pass on.
                    msg.kind = "media";
                    msg.text = value_str(&m[k]["caption"]);
                    msg.media_type = value_str(&m[k]["mime_type"]);
                }
                _ => {}
            }
            out.push(msg);
        }
    }
    out
}

/// "Office, MG Road (18.52, 73.85)"
fn place(v: &Value) -> String {
    let at = format!(
        "{}, {}",
        first(v, &["/latitude"]),
        first(v, &["/longitude"])
    );
    let name: Vec<String> = [first(v, &["/name"]), first(v, &["/address"])]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if name.is_empty() {
        at
    } else {
        format!("{} ({at})", name.join(", "))
    }
}

fn wati(v: &Value) -> Option<Message> {
    if v["owner"] == json!(true) || !value_str(&v["eventType"]).starts_with("message") {
        return None;
    }
    let kind = value_str(&v["type"]);
    let reply = [
        ("list", "listReply"),
        ("button", "interactiveButtonReply"),
        ("button", "buttonReply"),
    ]
    .into_iter()
    .find(|(_, k)| v[*k].is_object());
    let mut m = Message {
        from: digits(&value_str(&v["waId"])),
        name: value_str(&v["senderName"]),
        id: first(v, &["/whatsappMessageId", "/id"]),
        at: seconds(&v["timestamp"]),
        text: value_str(&v["text"]),
        kind: "other",
        ..Message::default()
    };
    if let Some((kind, key)) = reply {
        m.kind = kind;
        m.text = first(&v[key], &["/title", "/text"]);
        m.reply_id = first(&v[key], &["/id", "/payload"]);
    } else if kind == "text" {
        m.kind = "text";
    } else if kind == "location" {
        m.kind = "location";
    } else if media_kind(&kind) {
        m.kind = "media";
        m.media_url = value_str(&v["data"]);
        m.media_type = kind;
    }
    Some(m)
}

fn gupshup(v: &Value) -> Option<Message> {
    if v["type"] != "message" {
        return None;
    }
    let p = &v["payload"];
    let body = &p["payload"];
    let kind = value_str(&p["type"]);
    let mut m = Message {
        from: digits(&first(p, &["/sender/phone", "/source"])),
        name: value_str(&p["sender"]["name"]),
        id: value_str(&p["id"]),
        at: seconds(&v["timestamp"]),
        kind: "other",
        ..Message::default()
    };
    match kind.as_str() {
        "text" => {
            m.kind = "text";
            m.text = value_str(&body["text"]);
        }
        "button_reply" | "quick_reply" | "button" => {
            m.kind = "button";
            m.text = first(body, &["/title", "/text"]);
            m.reply_id = first(body, &["/postbackText", "/payload", "/id"]);
        }
        "list_reply" => {
            m.kind = "list";
            m.text = value_str(&body["title"]);
            m.reply_id = first(body, &["/postbackText", "/id"]);
        }
        "location" => {
            m.kind = "location";
            m.text = place(body);
        }
        k if media_kind(k) => {
            m.kind = "media";
            m.text = value_str(&body["caption"]);
            m.media_url = value_str(&body["url"]);
            m.media_type = value_str(&body["contentType"]);
        }
        _ => {}
    }
    Some(m)
}

fn interakt(v: &Value) -> Option<Message> {
    if v["type"] != "message_received" {
        return None;
    }
    let (who, msg) = (&v["data"]["customer"], &v["data"]["message"]);
    let kind = value_str(&msg["message_content_type"]).to_lowercase();
    let mut m = Message {
        from: digits(&value_str(&who["channel_phone_number"])),
        name: value_str(&who["traits"]["name"]),
        id: value_str(&msg["id"]),
        text: value_str(&msg["message"]),
        kind: "other",
        ..Message::default()
    };
    // A tapped button or row arrives as JSON in the text.
    let tapped: Value = serde_json::from_str(&m.text).unwrap_or(Value::Null);
    if kind.contains("reply") || tapped["type"].as_str().is_some_and(|t| t.contains("reply")) {
        let list = kind.contains("list") || tapped["list_reply"].is_object();
        m.kind = if list { "list" } else { "button" };
        let title = first(&tapped, &["/list_reply/title", "/button_reply/title"]);
        if !title.is_empty() {
            m.text = title;
        }
        m.reply_id = first(&tapped, &["/list_reply/id", "/button_reply/id"]);
    } else if kind == "text" {
        m.kind = "text";
    } else if media_kind(&kind) {
        m.kind = "media";
        m.media_url = value_str(&msg["media_url"]);
        m.media_type = kind;
    }
    Some(m)
}

fn aisensy(v: &Value) -> Option<Message> {
    if v["topic"] != "message.sender.user" {
        return None;
    }
    let msg = &v["data"]["message"];
    let content = &msg["message_content"];
    let kind = value_str(&msg["message_type"]).to_lowercase();
    let mut m = Message {
        from: digits(&value_str(&msg["phone_number"])),
        name: first(msg, &["/userName", "/name"]),
        id: first(msg, &["/messageId", "/id"]),
        at: seconds(&msg["sent_at"]),
        text: first(content, &["/text", "/title", "/caption"]),
        kind: "other",
        ..Message::default()
    };
    if kind == "text" {
        m.kind = "text";
    } else if kind.contains("list") {
        m.kind = "list";
        m.reply_id = first(content, &["/id", "/payload"]);
    } else if kind.contains("button") || kind.contains("reply") {
        m.kind = "button";
        m.reply_id = first(content, &["/id", "/payload"]);
    } else if media_kind(&kind) {
        m.kind = "media";
        m.media_url = first(content, &["/url", "/link"]);
        m.media_type = first(content, &["/mime_type", "/contentType"]);
    }
    Some(m)
}

// Which numbers an organization has

fn channel_of(c: Category) -> Option<&'static str> {
    match c {
        Category::Whatsapp => Some("whatsapp"),
        Category::Sms => Some("sms"),
        Category::Voice => Some("voice"),
        _ => None,
    }
}

/// The connection's own phone number, as far as it is known.
pub fn number_of(conn: &Conn) -> String {
    let known = conn.account("display_phone_number");
    let set = ["source_number", "from", "caller_id"]
        .into_iter()
        .map(|k| conn.cfg(k))
        .find(|n| !n.is_empty() && n.chars().all(|c| !c.is_alphabetic()));
    digits(&if known.is_empty() {
        set.unwrap_or_default()
    } else {
        known
    })
}

/// Tells the portals that a connection with a number was added, changed or removed.
pub async fn tell_number(ext: &Integrations, records: &Records, d: &Document, action: &str) {
    social_sync::changed(ext, records, d, action).await;
    let Some(provider) = providers::provider(d.get_str("provider").unwrap_or_default()) else {
        return;
    };
    let Some(channel) = channel_of(provider.category).filter(|_| records.events) else {
        return;
    };
    let Ok(conn) = store::open(&ext.vault, d) else {
        return;
    };
    let active = d.get_bool("active").unwrap_or(true)
        && d.get_str("status").unwrap_or_default() == Status::Connected.as_str();
    let number = number_of(&conn);
    let ev = Envelope::new(
        &format!("integrations.numbers.{action}"),
        "integrations",
        &conn.org,
        "integrations@events",
        0,
        json!({ "id": conn.id, "title": conn.name, "changed": [], "source": null, "values": {
            "channel": channel, "number": (!number.is_empty()).then_some(number), "label": conn.name,
            "connection": conn.id, "provider": provider.name, "active": active,
        } }),
    );
    // The change itself is saved; a portal that starts asks for every number again.
    if let Err(e) = queue(records, &ev).await {
        tracing::warn!(org = %conn.org, error = %e.message, "telling about a number failed");
    }
}

/// A portal that keeps the numbers started: tell it every organization's.
pub async fn on_snapshot(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
) -> Result<(), String> {
    for (module, portals) in KEPT {
        if portals.contains(&ev.source.as_str()) && records.events {
            resend(records, module).await?;
        }
    }
    if ev.source == "marketing" {
        social_sync::retell(records).await?;
    }
    if ev.source != "integrations" && records.events {
        resend(records, crate::slot_status::MODULE).await?;
    }
    if !NUMBER_PORTALS.contains(&ev.source.as_str()) {
        return Ok(());
    }
    let slots = [Category::Whatsapp, Category::Sms, Category::Voice].map(Category::id);
    let ids: Vec<&str> = providers::registry()
        .providers
        .iter()
        .filter(|p| slots.contains(&p.category.id()))
        .map(|p| p.id.as_str())
        .collect();
    let mut rows = store::coll(&records.db)
        .find(doc! { "provider": { "$in": ids } })
        .await
        .map_err(|e| e.to_string())?;
    while let Some(d) = rows.try_next().await.map_err(|e| e.to_string())? {
        tell_number(ext, records, &d, "updated").await;
    }
    Ok(())
}

/// Tells every organization's records of a module again, as `.updated`.
async fn resend(records: &Records, module: &str) -> Result<(), String> {
    let mut all = records
        .coll(module)
        .find(doc! { "deletedAt": mongodb::bson::Bson::Null })
        .await
        .map_err(|e| e.to_string())?;
    while let Some(d) = all.try_next().await.map_err(|e| e.to_string())? {
        let r = RecordView::from_doc(&d);
        let ev = Envelope::new(
            &format!("integrations.{module}.updated"),
            "integrations",
            d.get_str("orgId").unwrap_or_default(),
            "integrations@events",
            0,
            json!({ "id": r.id, "title": r.values.get("name"), "values": records.shareable(module, &r.values),
                "changed": [], "source": null }),
        );
        queue(records, &ev).await.map_err(|e| e.message)?;
    }
    Ok(())
}
