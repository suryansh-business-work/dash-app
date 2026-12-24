//! What Communications' email warm-up asks of the mailboxes (`mailbox.warmup-*` requests, see [`crate::asks`]): which
//! of the organization's email senders may join, sending one warm-up mail, finding it where the receiver filed it,
//! rescuing it, reading it and answering it. Communications never holds a key: the tokens and passwords stay here.
//!
//! What lets a Gmail mailbox take part is the owner's: **Email warm-up** switched on in the connection, and Google's
//! permission to change mail (`gmail.modify`) granted when the owner authorized it. A mailbox that was connected before
//! only reads (or only sends) and keeps working as it did; for warm-up it is asked to authorize again, and says so.
//! Only the organization's own mailboxes take part: a warm-up mail goes to an address of one of its connections, never
//! to anybody else, and from the address of the connection it is sent through.

use crate::adapters::{self, Options, Outbound};
use crate::asks::shared;
use crate::calls;
use crate::http::{Ctx, json_or_error, truncate};
use crate::mailbox::{decoded, header, parts, words};
use crate::oauth::{self, value_str};
use crate::providers::{self, AuthKind, Category};
use crate::routes::{Ext, manager_of};
use crate::storage::encode;
use crate::store::{self, Conn, Status};
use crate::whatsapp_work::arg;
use crate::{Integrations, mailbox_work};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::TryStreamExt;
use lettre::message::SinglePart;
use lettre::message::header::ContentType;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use reqwest::Method;
use serde_json::{Value, json};
use std::sync::Arc;

/// The setting of a Gmail connection that switches warm-up on.
pub const SETTING: &str = "warmup";
/// Google's permission to read, label, move and send mail. Full access (`mail.google.com`) covers it too.
const MODIFY: &str = "https://www.googleapis.com/auth/gmail.modify";
const FULL: &str = "https://mail.google.com/";
const GMAIL: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
/// What a mail may say, the same as what an incoming mail is told with.
const TEXT: usize = 20_000;
const SUBJECT: usize = 200;
const QUERY: usize = 300;
const LABEL: usize = 225;
const THREADS: usize = 4_000;
/// The tabs of Gmail besides the main one.
const TABS: [&str; 4] = [
    "CATEGORY_PROMOTIONS",
    "CATEGORY_SOCIAL",
    "CATEGORY_UPDATES",
    "CATEGORY_FORUMS",
];

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/connections/{id}/warmup/revoke",
            post(revoke_route),
        )
        .layer(Extension(ext))
}

/* ------------------------------ what the owner allowed ------------------------------ */

/// Has the owner switched warm-up on for this Gmail mailbox?
pub fn on(conn: &Conn) -> bool {
    conn.provider.id == "gmail" && conn.cfg(SETTING) == "yes"
}

/// The permission a Gmail mailbox is authorized with for warm-up.
pub fn scope(conn: &Conn) -> Option<&'static str> {
    on(conn).then_some(MODIFY)
}

/// Did Google give the permission to change mail? What it granted was kept when the owner authorized.
pub fn granted(conn: &Conn) -> bool {
    conn.provider.id == "gmail"
        && !conn.secret("access_token").is_empty()
        && conn
            .account("scope")
            .split_whitespace()
            .any(|s| s == MODIFY || s == FULL)
}

/// `off`, `ready`, or `reauthorize` (switched on, but the owner has still to authorize it again). Nothing for others
/// than Gmail.
pub fn state(conn: &Conn) -> Option<&'static str> {
    if conn.provider.id != "gmail" {
        return None;
    }
    Some(match (on(conn), granted(conn)) {
        (false, _) => "off",
        (true, true) => "ready",
        (true, false) => "reauthorize",
    })
}

/// What the Connections page needs to say it.
pub fn view(conn: &Conn) -> Value {
    if conn.provider.id != "gmail" {
        return Value::Null;
    }
    json!({ "on": on(conn), "granted": granted(conn) })
}

/* ---------------------------------- the mailboxes ---------------------------------- */

#[derive(Clone, Copy, PartialEq)]
enum Role {
    /// Sends, finds, files, reads and answers.
    Gmail,
    /// Only sends.
    Sender,
}

/// An address as it is written in a header: `Acme <hi@acme.example>` is `hi@acme.example`.
fn bare(address: &str) -> String {
    let inner = address
        .rsplit_once('<')
        .map_or(address, |(_, rest)| rest.trim_end().trim_end_matches('>'));
    inner.trim().to_lowercase()
}

/// The address a connection sends as: the Gmail account, or the sender's From address.
fn address_of(conn: &Conn) -> String {
    if conn.provider.id == "gmail" {
        return bare(&conn.account("name"));
    }
    bare(&conn.cfg("from_email"))
}

/// The connection of this organization that Communications may use and that can do what is asked.
async fn open(
    ext: &Integrations,
    records: &Records,
    org: &str,
    id: &str,
    role: Role,
) -> Result<Conn, String> {
    if id.is_empty() {
        return Err("Say which mailbox.".into());
    }
    let mut filter = shared(org);
    filter.insert("_id", id);
    let found = store::coll(&records.db).find_one(filter).await;
    let d = found
        .map_err(|e| e.to_string())?
        .ok_or("This mailbox is no longer in Integrations.")?;
    let conn = store::open(&ext.vault, &d)?;
    let name = &conn.name;
    if !d.get_bool("active").unwrap_or(true) {
        return Err(format!("{name} is switched off in Integrations."));
    }
    let status = d.get_str("status").unwrap_or_default();
    if status != Status::Connected.as_str() {
        let why = d.get_str("statusMessage").unwrap_or("It needs a look.");
        return Err(if status == Status::NeedsAuthorization.as_str() {
            format!("Press Authorize again: {name} is not signed in. {why}")
        } else {
            format!("{name} is not working: {why}")
        });
    }
    match role {
        Role::Gmail => {
            if conn.provider.id != "gmail" {
                return Err("Warm-up finds and files mail in Gmail mailboxes only.".into());
            }
            if !on(&conn) {
                return Err(format!(
                    "Email warm-up is switched off for {name}: switch it on in its connection, then authorize it again."
                ));
            }
            if !granted(&conn) {
                return Err(format!(
                    "Press Authorize again: warm-up needs the permission to change mail in {name}."
                ));
            }
        }
        Role::Sender => {
            if !is_sender(&conn) {
                return Err(format!(
                    "{name} is not one of the organization's email senders."
                ));
            }
            if address_of(&conn).is_empty() {
                return Err(format!("{name} has no From address."));
            }
        }
    }
    Ok(conn)
}

/// An email provider that signs in with keys or a password (SMTP and the sending services), not with Google or Microsoft.
fn is_sender(conn: &Conn) -> bool {
    conn.provider.category == Category::Email && conn.provider.auth == AuthKind::Key
}

/// The email senders that may join: connected, switched on, shared with Communications, with an address of their own.
async fn senders(ext: &Integrations, records: &Records, org: &str) -> Result<Value, String> {
    let kinds: Vec<&str> = providers::registry()
        .providers
        .iter()
        .filter(|p| p.category == Category::Email && p.auth == AuthKind::Key)
        .map(|p| p.id.as_str())
        .collect();
    let mut filter = shared(org);
    filter.insert("provider", doc! { "$in": kinds });
    filter.insert("active", doc! { "$ne": false });
    filter.insert("status", Status::Connected.as_str());
    let found = store::coll(&records.db)
        .find(filter)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await
        .map_err(|e| e.to_string())?;
    let all: Vec<Document> = found.try_collect().await.map_err(|e| e.to_string())?;
    let items: Vec<Value> = all
        .iter()
        .filter_map(|d| store::open(&ext.vault, d).ok())
        .filter_map(|c| {
            let address = address_of(&c);
            (address.contains('@')).then(|| {
                json!({ "id": c.id, "name": c.name, "address": address, "provider": c.provider.name })
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// Every address of the organization's connections that Communications may use.
async fn addresses(records: &Records, org: &str) -> Result<Vec<String>, String> {
    let found = store::coll(&records.db)
        .find(shared(org))
        .projection(doc! { "provider": 1, "account": 1, "config": 1 })
        .await
        .map_err(|e| e.to_string())?;
    let all: Vec<Document> = found.try_collect().await.map_err(|e| e.to_string())?;
    Ok(all
        .iter()
        .filter_map(|d| match d.get_str("provider") {
            Ok("gmail" | "microsoft365") => d.get_document("account").ok()?.get_str("name").ok(),
            _ => d.get_document("config").ok()?.get_str("from_email").ok(),
        })
        .map(bare)
        .filter(|a| a.contains('@'))
        .collect())
}

/* ------------------------------------ what is said ------------------------------------ */

/// One line of at most `most` characters, nothing in it that ends a header.
fn line(args: &Value, key: &str, most: usize, what: &str) -> Result<String, String> {
    let v = arg(args, key);
    if v.chars().any(char::is_control) || v.chars().count() > most {
        return Err(format!("{what} is one line of at most {most} characters."));
    }
    Ok(v)
}

fn needed(args: &Value, key: &str, most: usize, what: &str) -> Result<String, String> {
    let v = line(args, key, most, what)?;
    if v.is_empty() {
        return Err(format!("{what} is needed."));
    }
    Ok(v)
}

fn address(args: &Value, key: &str, what: &str) -> Result<String, String> {
    let v = needed(args, key, 254, what)?.to_lowercase();
    if v.parse::<lettre::Address>().is_err() {
        return Err(format!("{what} is not an email address."));
    }
    Ok(v)
}

/// The ids Gmail gives to mails and threads.
fn gmail_id(args: &Value, key: &str, what: &str) -> Result<String, String> {
    let v = needed(args, key, 64, what)?;
    if !v
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!("{what} is not one Gmail knows."));
    }
    Ok(v)
}

fn body(args: &Value) -> Result<String, String> {
    let v = args["text"].as_str().unwrap_or_default().trim().to_owned();
    if v.is_empty() || v.chars().count() > TEXT {
        return Err(format!("The text is needed, at most {TEXT} characters."));
    }
    Ok(v)
}

/// A mail goes out as the connection and to a mailbox of the organization, so warm-up cannot be used to write to anybody.
async fn check_people(
    records: &Records,
    org: &str,
    conn: &Conn,
    from: &str,
    to: &str,
) -> Result<(), String> {
    if from != address_of(conn) {
        return Err(format!(
            "{} sends as {}, not as {from}.",
            conn.name,
            address_of(conn)
        ));
    }
    if !addresses(records, org).await?.iter().any(|a| a == to) {
        return Err(format!(
            "Warm-up mail goes only between the organization's own mailboxes, and {to} is not one."
        ));
    }
    Ok(())
}

/* ------------------------------------- Gmail ------------------------------------- */

/// A refusal of Gmail for lack of the permission is told as such, so that the mailbox is asked to authorize again.
fn refusal(e: String) -> String {
    let low = e.to_lowercase();
    let busy = low.contains("rate limit") || low.contains("quota");
    if (e.starts_with("401 ") || e.starts_with("403 ")) && !busy {
        return format!("Press Authorize again: warm-up needs its own permission. {e}");
    }
    truncate(&e, 300)
}

async fn call(
    ctx: &Ctx,
    method: Method,
    path: &str,
    token: &str,
    query: &[(&str, String)],
    body: Option<&Value>,
) -> Result<Value, String> {
    let mut req = ctx
        .http
        .request(method, ctx.url(&format!("{GMAIL}{path}")))
        .bearer_auth(token)
        .query(query);
    if let Some(b) = body {
        req = req.json(b);
    }
    let res = req.send().await.map_err(|e| e.to_string())?;
    json_or_error(res).await.map_err(refusal)
}

/// A token that works, kept when it was renewed.
async fn token(ext: &Integrations, records: &Records, conn: &mut Conn) -> Result<String, String> {
    let before = conn.secrets.clone();
    let (token, _) = oauth::access_token(&ext.ctx, conn).await?;
    if conn.secrets != before {
        store::save_secrets(&records.db, &ext.vault, conn)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(token)
}

/// The id of the label of that name, made when it is not there yet.
async fn label_id(ctx: &Ctx, token: &str, name: &str) -> Result<String, String> {
    let all = call(ctx, Method::GET, "/labels", token, &[], None).await?;
    let same = |l: &&Value| value_str(&l["name"]).eq_ignore_ascii_case(name);
    if let Some(l) = all["labels"].as_array().and_then(|a| a.iter().find(same)) {
        return Ok(value_str(&l["id"]));
    }
    let new = json!({ "name": name, "labelListVisibility": "labelShow", "messageListVisibility": "show" });
    let made = call(ctx, Method::POST, "/labels", token, &[], Some(&new)).await?;
    let id = value_str(&made["id"]);
    if id.is_empty() {
        return Err("Gmail did not make the label.".into());
    }
    Ok(id)
}

async fn find(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let query = needed(args, "query", QUERY, "The search")?;
    let mut conn = open(ext, records, org, &arg(args, "connection"), Role::Gmail).await?;
    let shadow = conn.clone();
    let todo = async {
        let token = token(ext, records, &mut conn).await?;
        let ctx = &ext.ctx;
        // Spam and the bin too: that is where a warm-up mail may have been put.
        let ask = [
            ("q", query),
            ("includeSpamTrash", "true".to_owned()),
            ("maxResults", "1".to_owned()),
        ];
        let listed = call(ctx, Method::GET, "/messages", &token, &ask, None).await?;
        let Some(id) = listed["messages"][0]["id"].as_str() else {
            return Ok(json!({ "found": null }));
        };
        let what = [
            ("format", "metadata".to_owned()),
            ("metadataHeaders", "Subject".to_owned()),
            ("metadataHeaders", "Message-ID".to_owned()),
            ("metadataHeaders", "References".to_owned()),
        ];
        let path = format!("/messages/{}", encode(id));
        let m = match call(ctx, Method::GET, &path, &token, &what, None).await {
            Ok(m) => m,
            // Gone between the search and now.
            Err(e) if e.starts_with("404 ") => return Ok(json!({ "found": null })),
            Err(e) => return Err(e),
        };
        let h = &m["payload"]["headers"];
        Ok(json!({ "found": {
            "id": id, "threadId": value_str(&m["threadId"]), "labels": m["labelIds"].clone(),
            "subject": header(h, "Subject"), "messageId": header(h, "Message-ID"), "references": header(h, "References"),
        } }))
    };
    calls::logged(records, &shadow, "Warm-up find", todo).await
}

async fn rescue(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let id = gmail_id(args, "id", "The mail")?;
    let label = line(args, "label", LABEL, "The label")?;
    let mut conn = open(ext, records, org, &arg(args, "connection"), Role::Gmail).await?;
    let shadow = conn.clone();
    let todo = async {
        let token = token(ext, records, &mut conn).await?;
        // Opened, in the inbox for good, and important.
        let mut put = vec!["INBOX".to_owned(), "IMPORTANT".to_owned()];
        if !label.is_empty() {
            put.push(label_id(&ext.ctx, &token, &label).await?);
        }
        let mut take = vec!["SPAM", "UNREAD"];
        take.extend(TABS);
        let change = json!({ "addLabelIds": put, "removeLabelIds": take });
        let path = format!("/messages/{}/modify", encode(&id));
        call(&ext.ctx, Method::POST, &path, &token, &[], Some(&change)).await?;
        Ok(json!({ "label": label }))
    };
    calls::logged(records, &shadow, "Warm-up rescue", todo).await
}

async fn read(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let id = gmail_id(args, "id", "The mail")?;
    let mut conn = open(ext, records, org, &arg(args, "connection"), Role::Gmail).await?;
    let shadow = conn.clone();
    let todo = async {
        let token = token(ext, records, &mut conn).await?;
        let what = [("format", "full".to_owned())];
        let path = format!("/messages/{}", encode(&id));
        let m = call(&ext.ctx, Method::GET, &path, &token, &what, None).await?;
        let text = plain_text(&m["payload"]);
        Ok(json!({
            "subject": header(&m["payload"]["headers"], "Subject"),
            "text": text.chars().take(TEXT).collect::<String>(),
        }))
    };
    calls::logged(records, &shadow, "Warm-up read", todo).await
}

/// The words of a mail: its plain text, else those of its HTML.
fn plain_text(payload: &Value) -> String {
    let mut all = Vec::new();
    parts(payload, &mut all);
    let text_of = |kind: &str| {
        all.iter()
            .filter(|p| p["mimeType"] == json!(kind) && value_str(&p["filename"]).is_empty())
            .map(|p| decoded(&p["body"]["data"]))
            .find(|t| !t.trim().is_empty())
    };
    text_of("text/plain")
        .or_else(|| text_of("text/html").map(|t| words(&t)))
        .unwrap_or_default()
}

/* ------------------------------------ sending ------------------------------------ */

async fn send(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let role = match arg(args, "kind").as_str() {
        "gmail" => Role::Gmail,
        "smtp" => Role::Sender,
        _ => return Err("The kind of mailbox is gmail or smtp.".into()),
    };
    let (from, to) = (
        address(args, "from", "The sender")?,
        address(args, "to", "The receiver")?,
    );
    let subject = needed(args, "subject", SUBJECT, "The subject")?;
    let text = body(args)?;
    let mut conn = open(ext, records, org, &arg(args, "connection"), role).await?;
    check_people(records, org, &conn, &from, &to).await?;
    // Answers to a warm-up mail come to the mailbox itself, not to the address the connection keeps for people.
    let options = Options {
        reply_to: from,
        ..Options::default()
    };
    let out = Outbound::Message {
        to,
        subject,
        body: text,
        template: None,
        params: Vec::new(),
        options: Box::new(options),
    };
    let (shadow, before) = (conn.clone(), conn.secrets.clone());
    let sent = calls::logged(
        records,
        &shadow,
        "Warm-up send",
        adapters::send(&ext.ctx, &mut conn, &out),
    )
    .await;
    if conn.secrets != before {
        store::save_secrets(&records.db, &ext.vault, &conn)
            .await
            .map_err(|e| e.to_string())?;
    }
    let sent = sent.map_err(|e| if role == Role::Gmail { refusal(e) } else { e })?;
    Ok(json!({ "id": sent.reference }))
}

/// The message that answers one, as Gmail takes it: in its thread, with the headers that tie it to the first.
fn raw_answer(
    conn: &Conn,
    from: &str,
    to: &str,
    subject: &str,
    text: &str,
    ties: (&str, &str),
) -> Result<String, String> {
    let to: lettre::message::Mailbox = to.parse().map_err(|e| format!("To address: {e}"))?;
    let mut b = lettre::Message::builder()
        .from(adapters::mailbox(conn, from)?)
        .to(to)
        .subject(subject);
    if !ties.0.is_empty() {
        b = b.in_reply_to(ties.0.to_owned());
    }
    if !ties.1.is_empty() {
        b = b.references(ties.1.to_owned());
    }
    let part = SinglePart::builder()
        .header(ContentType::TEXT_PLAIN)
        .body(text.to_owned());
    let msg = b.singlepart(part).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(msg.formatted()))
}

async fn reply(
    ext: &Integrations,
    records: &Records,
    org: &str,
    args: &Value,
) -> Result<Value, String> {
    let (from, to) = (
        address(args, "from", "The sender")?,
        address(args, "to", "The receiver")?,
    );
    let subject = needed(args, "subject", SUBJECT, "The subject")?;
    let text = body(args)?;
    let thread = gmail_id(args, "threadId", "The thread")?;
    let ties = (
        line(args, "inReplyTo", THREADS, "The mail it answers")?,
        line(args, "references", THREADS, "The earlier mails")?,
    );
    let mut conn = open(ext, records, org, &arg(args, "connection"), Role::Gmail).await?;
    check_people(records, org, &conn, &from, &to).await?;
    let raw = raw_answer(&conn, &from, &to, &subject, &text, (&ties.0, &ties.1))?;
    let shadow = conn.clone();
    let todo = async {
        let token = token(ext, records, &mut conn).await?;
        let body = json!({ "raw": raw, "threadId": thread });
        let path = "/messages/send";
        let sent = call(&ext.ctx, Method::POST, path, &token, &[], Some(&body)).await?;
        Ok(json!({ "id": value_str(&sent["id"]) }))
    };
    calls::logged(records, &shadow, "Warm-up reply", todo).await
}

/// The answer to one `mailbox.warmup-*` request.
pub async fn run(
    ext: &Integrations,
    records: &Records,
    org: &str,
    what: &str,
    args: &Value,
) -> Result<Value, String> {
    match what {
        "senders" => senders(ext, records, org).await,
        "send" => send(ext, records, org, args).await,
        "find" => find(ext, records, org, args).await,
        "rescue" => rescue(ext, records, org, args).await,
        "read" => read(ext, records, org, args).await,
        "reply" => reply(ext, records, org, args).await,
        _ => Err("Integrations does not know this request.".into()),
    }
}

/* ------------------------------------ revoking ------------------------------------ */

/// Ends the permission at Google, deletes the tokens here and switches warm-up off. The owner authorizes again to read
/// or send as before. A mailbox that was added from Communications goes with its tokens.
pub async fn revoke(ext: &Integrations, records: &Records, d: Document) -> ApiResult<Value> {
    let conn = store::open(&ext.vault, &d).map_err(ApiError::bad_request)?;
    if conn.provider.id != "gmail" {
        return Err(ApiError::bad_request(
            "Only Gmail mailboxes have warm-up access.",
        ));
    }
    if conn.secret("access_token").is_empty() && conn.secret("refresh_token").is_empty() {
        return Err(ApiError::bad_request(
            "It is not signed in: there is nothing to revoke.",
        ));
    }
    mailbox_work::disconnect(ext, records, (d, conn))
        .await
        .map_err(ApiError::bad_request)
}

async fn revoke_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (_, d) = manager_of(&state, &headers, &org, &id).await?;
    Ok(Json(revoke(&ext, &state.records, d).await?))
}
