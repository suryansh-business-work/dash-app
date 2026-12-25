//! Incoming email: the inbox of a Gmail, Microsoft 365 or (over IMAP) SMTP connection is read every two minutes when
//! its "Read incoming email" is on, and each new mail becomes one `integrations.inbound-emails.created` event with an id that stays the
//! same however often the mail is read. Nothing is marked, moved or kept here, only which mails were told.
//!
//! What came before reading was switched on is never told. The inbox is asked for what came since the last run, and
//! for a little longer, as a mail may turn up late.

use crate::Integrations;
use crate::calls::logged;
use crate::health::tester;
use crate::http::{Ctx, json_or_error, truncate};
use crate::imap::Inbox;
use crate::inbound::queue;
use crate::oauth::{self, value_str};
use crate::routes::{Ext, opened};
use crate::store::{self, Conn, Status};
use crate::webhooks::{expires, expiry};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use futures::{StreamExt, TryStreamExt};
use mail_parser::{AddressList, MessageParser, TextList};
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

const MAIL: &str = "integrations.inbound-emails.created";
/// Whose inbox can be read. SMTP itself only sends: those are read over IMAP, with the same password.
pub const PROVIDERS: [&str; 3] = ["gmail", "microsoft365", SMTP];
pub const SMTP: &str = "smtp";
/// The setting that switches reading on.
pub const SETTING: &str = "read_mail";
/// Read, and people may also star, archive and bin its mail from a portal (`webmail.rs`).
pub const SORT: &str = "yes, and sort it";
/// Mails that were told, by the id of their event.
const SEEN: &str = "_mail_seen";
const SEEN_DAYS: u64 = 30;
const EVERY: Duration = Duration::from_secs(120);
/// After a problem.
const LATER: Duration = Duration::from_secs(900);
pub const BUSY: Duration = Duration::from_secs(600);
/// How far back each run looks again.
const OVERLAP_MS: i64 = 15 * 60_000;
/// Mails told of one mailbox in one run; the rest follow in the next.
const BATCH: usize = 50;
const PAGES: usize = 20;
const TEXT: usize = 20_000;
/// Mailboxes read at the same time.
const AT_ONCE: usize = 4;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/mail", post(read_route))
        .layer(Extension(ext))
}

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, SEEN).await
}

pub fn supported(provider: &str) -> bool {
    PROVIDERS.contains(&provider)
}

pub fn on(conn: &Conn) -> bool {
    supported(&conn.provider.id) && matches!(conn.cfg(SETTING).as_str(), "yes" | SORT)
}

/// The address of the mailbox: the account that signed in, or the one an SMTP connection sends as.
pub fn address(conn: &Conn) -> String {
    let own = if conn.provider.id == SMTP {
        conn.cfg("from_email")
    } else {
        conn.account("name")
    };
    own.to_lowercase()
}

/// The permission a mailbox has to be authorized with to be read.
pub fn scope(conn: &Conn) -> Option<&'static str> {
    let sorts = conn.cfg(SETTING) == SORT;
    match conn.provider.id.as_str() {
        "gmail" if sorts => Some("https://www.googleapis.com/auth/gmail.modify"),
        "microsoft365" if sorts => Some("https://graph.microsoft.com/Mail.ReadWrite"),
        "gmail" if on(conn) => Some("https://www.googleapis.com/auth/gmail.readonly"),
        "microsoft365" if on(conn) => Some("https://graph.microsoft.com/Mail.Read"),
        _ => None,
    }
}

/* ---------------------------------- a mail --------------------------------- */

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mail {
    pub message_id: String,
    pub thread: String,
    pub in_reply_to: String,
    pub references: String,
    pub from: (String, String),
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub reply_to: String,
    pub subject: String,
    pub text: String,
    pub at: Option<i64>,
    /// Sent by a machine: an out-of-office answer, a newsletter, a delivery report.
    pub automated: bool,
    /// `(name, type, bytes)`
    pub files: Vec<(String, String, i64)>,
}

/// The addresses of a header: `"Rao, Asha" <asha@x.example>, ravi@x.example` as (name, address).
pub(crate) fn people(header: &str) -> Vec<(String, String)> {
    let (mut parts, mut one, mut quoted) = (Vec::new(), String::new(), false);
    for c in header.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                parts.push(std::mem::take(&mut one));
                continue;
            }
            _ => {}
        }
        one.push(c);
    }
    parts.push(one);
    parts
        .iter()
        .filter_map(|p| {
            let (name, address) = match p.rsplit_once('<') {
                Some((name, rest)) => (name, rest.trim_end().trim_end_matches('>')),
                None => ("", p.as_str()),
            };
            let address = address.trim().to_lowercase();
            address
                .contains('@')
                .then(|| (name.trim().trim_matches('"').trim().to_owned(), address))
        })
        .collect()
}

fn addresses(header: &str) -> Vec<String> {
    people(header).into_iter().map(|(_, a)| a).collect()
}

/// Headers as both providers give them: a list of names and values.
pub(crate) fn header(list: &Value, name: &str) -> String {
    list.as_array()
        .into_iter()
        .flatten()
        .find(|h| value_str(&h["name"]).eq_ignore_ascii_case(name))
        .map(|h| value_str(&h["value"]).trim().to_owned())
        .unwrap_or_default()
}

fn automated(headers: &Value, from: &str) -> bool {
    let auto = header(headers, "Auto-Submitted").to_lowercase();
    let bulk = header(headers, "Precedence").to_lowercase();
    let who = from.split('@').next().unwrap_or_default();
    (!auto.is_empty() && auto != "no")
        || matches!(bulk.as_str(), "bulk" | "list" | "junk" | "auto_reply")
        || !header(headers, "List-Unsubscribe").is_empty()
        || !header(headers, "X-Autoreply").is_empty()
        || matches!(who, "mailer-daemon" | "postmaster")
        || who.replace(['-', '_', '.'], "").starts_with("noreply")
}

/// The words of an HTML mail that has no plain text.
pub(crate) fn words(html: &str) -> String {
    let low = html.to_ascii_lowercase();
    let (mut out, mut at) = (String::new(), 0);
    while let Some(start) = low[at..].find('<').map(|n| n + at) {
        out.push_str(&html[at..start]);
        let tag: String = low[start + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '/')
            .collect();
        // What is between these tags is not for people.
        let from = if matches!(tag.as_str(), "style" | "script" | "head" | "title") {
            low[start..]
                .find(&format!("</{tag}"))
                .map_or(start, |n| n + start)
        } else {
            start
        };
        if matches!(
            tag.trim_matches('/'),
            "br" | "p" | "div" | "tr" | "li" | "h1" | "h2" | "h3" | "blockquote"
        ) {
            out.push('\n');
        }
        at = low[from..].find('>').map_or(html.len(), |n| from + n + 1);
    }
    out.push_str(&html[at..]);
    for (code, c) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        out = out.replace(code, c);
    }
    let lines: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}

/* --------------------------------- providers -------------------------------- */

async fn get(ctx: &Ctx, url: &str, token: &str, query: &[(&str, String)]) -> Result<Value, String> {
    let req = ctx
        .http
        .get(ctx.url(url))
        .bearer_auth(token)
        // Graph: plain text, and ids that stay when a person moves the mail.
        .header("Prefer", "outlook.body-content-type=\"text\"")
        .header("Prefer", "IdType=\"ImmutableId\"")
        .query(query);
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

pub(crate) const GMAIL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/messages";
pub(crate) const GRAPH: &str = "https://graph.microsoft.com/v1.0/me";

/// The ids of what came to the inbox since then, oldest first.
async fn list(ctx: &Ctx, conn: &Conn, token: &str, since: i64) -> Result<Vec<String>, String> {
    let mut ids: Vec<String> = Vec::new();
    if conn.provider.id == "gmail" {
        let mut page = String::new();
        for _ in 0..PAGES {
            let mut query = vec![
                ("q", format!("in:inbox after:{}", since / 1000)),
                ("maxResults", "500".to_owned()),
            ];
            if !page.is_empty() {
                query.push(("pageToken", page));
            }
            let v = get(ctx, GMAIL, token, &query).await?;
            let found = v["messages"].as_array().into_iter().flatten();
            ids.extend(found.map(|m| value_str(&m["id"])));
            page = value_str(&v["nextPageToken"]);
            if page.is_empty() {
                break;
            }
        }
        ids.reverse();
        return Ok(ids);
    }
    let from = DateTime::from_millis(since)
        .try_to_rfc3339_string()
        .map_err(|e| e.to_string())?;
    let mut url = format!("{GRAPH}/mailFolders/inbox/messages");
    let mut query = vec![
        ("$filter", format!("receivedDateTime ge {from}")),
        ("$orderby", "receivedDateTime asc".to_owned()),
        ("$select", "id".to_owned()),
        ("$top", "200".to_owned()),
    ];
    for _ in 0..PAGES {
        let v = get(ctx, &url, token, &query).await?;
        let found = v["value"].as_array().into_iter().flatten();
        ids.extend(found.map(|m| value_str(&m["id"])));
        let next = value_str(&v["@odata.nextLink"]);
        // The key goes only to Microsoft.
        if !next.starts_with("https://graph.microsoft.com/") {
            break;
        }
        (url, query) = (next, Vec::new());
    }
    Ok(ids)
}

/// The ids of Gmail mails that fit a search written as in Gmail's own search box, newest first.
pub async fn search(ctx: &Ctx, token: &str, q: &str, most: usize) -> Result<Vec<String>, String> {
    let query = [
        ("q", q.to_owned()),
        ("maxResults", most.clamp(1, 100).to_string()),
    ];
    let v = get(ctx, GMAIL, token, &query).await?;
    Ok(v["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| value_str(&m["id"]))
        .collect())
}

/// Gmail's parts, the files and texts among them, whatever they are nested in.
pub(crate) fn parts<'a>(p: &'a Value, out: &mut Vec<&'a Value>) {
    out.push(p);
    for x in p["parts"].as_array().into_iter().flatten() {
        parts(x, out);
    }
}

pub(crate) fn decoded(data: &Value) -> String {
    const ANY: GeneralPurpose = GeneralPurpose::new(
        &alphabet::URL_SAFE,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    ANY.decode(data.as_str().unwrap_or_default())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

fn from_gmail(v: &Value) -> Option<Mail> {
    let labels = v["labelIds"].as_array().cloned().unwrap_or_default();
    if ["SENT", "DRAFT", "SPAM", "TRASH"]
        .iter()
        .any(|l| labels.contains(&json!(l)))
    {
        return None;
    }
    gmail_mail(v)
}

/// A Gmail mail whichever folder it is in.
pub(crate) fn gmail_mail(v: &Value) -> Option<Mail> {
    let h = &v["payload"]["headers"];
    let mut all = Vec::new();
    parts(&v["payload"], &mut all);
    let text_of = |kind: &str| {
        all.iter()
            .filter(|p| p["mimeType"] == json!(kind) && value_str(&p["filename"]).is_empty())
            .map(|p| decoded(&p["body"]["data"]))
            .find(|t| !t.trim().is_empty())
    };
    let from = people(&header(h, "From")).into_iter().next()?;
    Some(Mail {
        message_id: header(h, "Message-ID"),
        thread: value_str(&v["threadId"]),
        in_reply_to: header(h, "In-Reply-To"),
        references: header(h, "References"),
        to: addresses(&header(h, "To")),
        cc: addresses(&header(h, "Cc")),
        reply_to: addresses(&header(h, "Reply-To"))
            .into_iter()
            .next()
            .unwrap_or_default(),
        subject: header(h, "Subject"),
        text: text_of("text/plain")
            .or_else(|| text_of("text/html").map(|t| words(&t)))
            .unwrap_or_default(),
        at: value_str(&v["internalDate"]).parse().ok(),
        automated: automated(h, &from.1),
        files: all
            .iter()
            .filter(|p| !value_str(&p["filename"]).is_empty())
            .map(|p| {
                let size = p["body"]["size"].as_i64().unwrap_or(0);
                (value_str(&p["filename"]), value_str(&p["mimeType"]), size)
            })
            .collect(),
        from,
    })
}

pub(crate) fn from_graph(v: &Value, files: &Value) -> Option<Mail> {
    if v["isDraft"] == true {
        return None;
    }
    let one = |p: &Value| {
        let p = &p["emailAddress"];
        (
            value_str(&p["name"]),
            value_str(&p["address"]).to_lowercase(),
        )
    };
    let many = |p: &Value| -> Vec<String> {
        let list = p.as_array().into_iter().flatten();
        list.map(|x| one(x).1).filter(|a| !a.is_empty()).collect()
    };
    let h = &v["internetMessageHeaders"];
    let from = one(&v["from"]);
    if from.1.is_empty() {
        return None;
    }
    let body = value_str(&v["body"]["content"]);
    Some(Mail {
        message_id: value_str(&v["internetMessageId"]),
        thread: value_str(&v["conversationId"]),
        in_reply_to: header(h, "In-Reply-To"),
        references: header(h, "References"),
        to: many(&v["toRecipients"]),
        cc: many(&v["ccRecipients"]),
        reply_to: many(&v["replyTo"]).into_iter().next().unwrap_or_default(),
        subject: value_str(&v["subject"]),
        text: if v["body"]["contentType"] == "html" {
            words(&body)
        } else {
            body
        },
        at: DateTime::parse_rfc3339_str(value_str(&v["receivedDateTime"]))
            .ok()
            .map(DateTime::timestamp_millis),
        automated: automated(h, &from.1),
        files: files["value"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| {
                let size = f["size"].as_i64().unwrap_or(0);
                (value_str(&f["name"]), value_str(&f["contentType"]), size)
            })
            .collect(),
        from,
    })
}

/// A mail as it travels (RFC 5322 and MIME), as IMAP gives it.
fn from_raw(at: Option<i64>, raw: &[u8]) -> Option<Mail> {
    let m = MessageParser::default().parse(raw)?;
    let many = |list: Option<AddressList>| -> Vec<(String, String)> {
        let list = list.into_iter().flat_map(|l| l.mailboxes());
        list.filter_map(|p| {
            let address = p.address()?.trim().to_lowercase();
            let name = p.name().unwrap_or_default().trim().to_owned();
            address.contains('@').then_some((name, address))
        })
        .collect()
    };
    let to = |list| many(list).into_iter().map(|(_, a)| a).collect::<Vec<_>>();
    let ids = |list: Option<TextList>| -> Vec<String> {
        let list = list.into_iter().flat_map(|l| l.iter());
        list.map(|id| format!("<{id}>")).collect()
    };
    let headers: Value = m
        .headers()
        .iter()
        .map(|h| json!({ "name": h.raw_name(), "value": String::from_utf8_lossy(h.raw_value()) }))
        .collect();
    let from = many(m.from()).into_iter().next()?;
    let message_id = m.message_id().map(|id| format!("<{id}>"));
    let message_id = message_id.unwrap_or_default();
    let (answers, references) = (ids(m.in_reply_to()), ids(m.references()));
    let in_reply_to = answers.into_iter().next().unwrap_or_default();
    // IMAP knows no threads: the mail that began it names one.
    let thread = [references.first(), Some(&in_reply_to), Some(&message_id)]
        .into_iter()
        .flatten()
        .find(|id| !id.is_empty())
        .cloned()
        .unwrap_or_default();
    Some(Mail {
        thread,
        references: references.join(" "),
        to: to(m.to()),
        cc: to(m.cc()),
        reply_to: to(m.reply_to()).into_iter().next().unwrap_or_default(),
        subject: m.subject().unwrap_or_default().to_owned(),
        text: m.body_text(0).unwrap_or_default().trim().to_owned(),
        at,
        automated: automated(&headers, &from.1),
        files: m
            .attachments()
            .map(|p| {
                let kind = p.content_type().map(|t| match t.subtype() {
                    Some(sub) => format!("{}/{sub}", t.ctype()).to_lowercase(),
                    None => t.ctype().to_lowercase(),
                });
                (
                    p.attachment_name().unwrap_or("attachment").to_owned(),
                    kind.unwrap_or_else(|| "application/octet-stream".into()),
                    i64::try_from(p.decoded_len()).unwrap_or(0),
                )
            })
            .collect(),
        message_id,
        in_reply_to,
        from,
    })
}

/// One mail; nothing when it is not one that came in, or is gone already.
pub async fn read(ctx: &Ctx, conn: &Conn, token: &str, id: &str) -> Result<Option<Mail>, String> {
    let id = crate::storage::encode(id);
    let got = if conn.provider.id == "gmail" {
        let query = [("format", "full".to_owned())];
        get(ctx, &format!("{GMAIL}/{id}"), token, &query).await
    } else {
        let what = "internetMessageId,conversationId,subject,from,toRecipients,ccRecipients,replyTo,receivedDateTime,\
                    body,hasAttachments,internetMessageHeaders,isDraft";
        let query = [("$select", what.to_owned())];
        get(ctx, &format!("{GRAPH}/messages/{id}"), token, &query).await
    };
    let v = match got {
        Ok(v) => v,
        Err(e) if e.starts_with("404 ") => return Ok(None),
        Err(e) => return Err(e),
    };
    if conn.provider.id == "gmail" {
        return Ok(from_gmail(&v));
    }
    let files = if v["hasAttachments"] == true {
        let query = [("$select", "name,contentType,size".to_owned())];
        get(
            ctx,
            &format!("{GRAPH}/messages/{id}/attachments"),
            token,
            &query,
        )
        .await?
    } else {
        Value::Null
    };
    Ok(from_graph(&v, &files))
}

/* ---------------------------------- reading --------------------------------- */

/// Counts what was told.
async fn tell(records: &Records, conn: &Conn, key: &str, m: &Mail) -> Result<(), String> {
    if !records.events {
        return Ok(());
    }
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let at = m.at.map_or_else(DateTime::now, DateTime::from_millis);
    let files: Vec<Value> = m
        .files
        .iter()
        .take(50)
        .map(|(name, kind, size)| json!({ "name": name, "type": kind, "size": size }))
        .collect();
    let mut ev = Envelope::new(
        MAIL,
        "integrations",
        &conn.org,
        "integrations@events",
        0,
        json!({ "id": key, "title": truncate(&m.subject, 200), "changed": [], "source": null, "values": {
            "channel": "email", "connection": conn.id, "mailbox": address(conn),
            "from": m.from.1, "name": some(&m.from.0), "to": m.to, "cc": m.cc, "replyTo": some(&m.reply_to),
            "subject": truncate(&m.subject, 500), "text": truncate(&m.text, TEXT),
            "cut": m.text.chars().count() > TEXT, "messageId": some(&m.message_id), "threadId": some(&m.thread),
            "inReplyTo": some(&m.in_reply_to), "references": some(&truncate(&m.references, 4000)),
            "automated": m.automated, "attachments": files,
            "at": at.try_to_rfc3339_string().unwrap_or_default(),
        } }),
    );
    ev.id = format!("inbound-{key}");
    queue(records, &ev).await.map_err(|e| e.message)
}

/// Where the mails come from.
enum Source {
    /// Google's or Microsoft's web API, with this token.
    Web(String),
    Imap(Box<Inbox>),
}

async fn source(ext: &Integrations, records: &Records, conn: &mut Conn) -> Result<Source, String> {
    if conn.provider.id == SMTP {
        return Ok(Source::Imap(Box::new(Inbox::open(&ext.ctx, conn).await?)));
    }
    let before = conn.secrets.clone();
    let (token, _) = oauth::access_token(&ext.ctx, conn).await?;
    if conn.secrets != before {
        store::save_secrets(&records.db, &ext.vault, conn)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(Source::Web(token))
}

/// Reads one inbox: how many mails were told, and whether more wait.
async fn inbox(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    since: i64,
) -> Result<(usize, bool), String> {
    let mut source = source(ext, records, conn).await?;
    let seen = records.db.collection::<Document>(SEEN);
    let key_of = |id: &str| hex::encode(&Sha256::digest(format!("{}|{id}", conn.id))[..16]);
    let mut ids = match &mut source {
        Source::Web(token) => list(&ext.ctx, conn, token, since).await?,
        Source::Imap(inbox) => inbox.since(since).await?,
    };
    // Pages shift while new mail comes in: one may be on two of them.
    let mut once = HashSet::new();
    ids.retain(|id| once.insert(id.clone()));
    let keys: Vec<String> = ids.iter().map(|id| key_of(id)).collect();
    let known: Vec<Document> = seen
        .find(doc! { "_id": { "$in": &keys } })
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let fresh: Vec<(&String, &String)> = ids
        .iter()
        .zip(&keys)
        .filter(|(_, k)| !known.iter().any(|d| d.get_str("_id") == Ok(k.as_str())))
        .collect();
    let own = address(conn);
    let mut told = 0;
    for (id, key) in fresh.iter().take(BATCH) {
        let mail = match &mut source {
            Source::Web(token) => read(&ext.ctx, conn, token, id).await?,
            Source::Imap(inbox) => inbox
                .mail(id)
                .await?
                .and_then(|(at, raw)| from_raw(at, &raw)),
        };
        // A mail from the mailbox itself is one of ours: answering it would never end.
        if let Some(m) = mail.filter(|m| m.from.1 != own) {
            tell(records, conn, key, &m).await?;
            told += 1;
        }
        let row = doc! { "_id": *key, "org": &conn.org, "expireAt": expiry(Duration::from_secs(SEEN_DAYS * 86_400)) };
        match seen.insert_one(row).await {
            Err(e) if !store::duplicate(&e) => return Err(e.to_string()),
            _ => {}
        }
    }
    if let Source::Imap(inbox) = source {
        inbox.close().await;
    }
    Ok((told, fresh.len() > BATCH))
}

/// Reads one mailbox when nobody else does, and keeps how it went. Nothing when it is being read already.
async fn one(
    ext: &Integrations,
    records: &Records,
    org: &str,
    id: &str,
) -> Result<Option<usize>, String> {
    let coll = store::coll(&records.db);
    let now = DateTime::now();
    let free = doc! { "_id": id, "org": org, "$or": [{ "mail.busyUntil": { "$exists": false } }, { "mail.busyUntil": { "$lte": now } }] };
    let claim = doc! { "$set": { "mail.busyUntil": expiry(BUSY) } };
    let Some(d) = coll
        .find_one_and_update(free, claim)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let started = d
        .get_document("mail")
        .ok()
        .and_then(|m| m.get_datetime("since").ok())
        .copied();
    let mut conn = store::open(&ext.vault, &d)?;
    let shadow = conn.clone();
    let todo = async {
        let Some(since) = started else {
            // The first time only says from when on.
            return Ok((0, false));
        };
        let from = since.timestamp_millis() - OVERLAP_MS;
        inbox(ext, records, &mut conn, from).await
    };
    let out = logged(records, &shadow, "mail", todo).await;
    let mut set = doc! { "mail.at": store::now() };
    match &out {
        Ok((told, more)) => {
            set.insert("mail.error", "");
            set.insert("mail.told", i64::try_from(*told).unwrap_or(0));
            set.insert("mail.nextAt", if *more { now } else { expiry(EVERY) });
            if !more {
                set.insert("mail.since", now);
            }
        }
        Err(e) => {
            let refused = e.starts_with("401 ") || e.starts_with("403 ");
            let why = if refused {
                format!("Press Authorize again: reading mail needs its own permission. {e}")
            } else {
                e.clone()
            };
            set.insert("mail.error", truncate(&why, 400));
            set.insert("mail.nextAt", expiry(LATER));
        }
    }
    // Switched off meanwhile: nothing is kept, so that it starts anew.
    let still = doc! { "_id": id, "mail.busyUntil": { "$exists": true } };
    coll.update_one(
        still,
        doc! { "$set": set, "$unset": { "mail.busyUntil": "" } },
    )
    .await
    .map_err(|e| e.to_string())?;
    out.map(|(told, _)| Some(told))
}

/// The schedule: every mailbox that is due.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let due = doc! {
        "provider": { "$in": PROVIDERS.to_vec() }, "active": { "$ne": false }, "status": Status::Connected.as_str(),
        format!("config.{SETTING}"): { "$in": ["yes", SORT] },
        "$or": [{ "mail.nextAt": { "$exists": false } }, { "mail.nextAt": { "$lte": DateTime::now() } }],
    };
    let all = store::waiting(&records.db, due, "mail.nextAt").await?;
    futures::stream::iter(all)
        .for_each_concurrent(AT_ONCE, |d| async move {
            let (org, id) = (
                d.get_str("org").unwrap_or_default(),
                d.get_str("_id").unwrap_or_default(),
            );
            if let Err(e) = one(ext, records, org, id).await {
                tracing::warn!(org, connection = id, error = %e, "reading a mailbox failed");
            }
        })
        .await;
    Ok(())
}

/// Reads a mailbox now, for a person or an agent.
pub async fn by_hand(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
) -> ApiResult<Value> {
    let (d, conn) = opened(ext, state, org, id).await?;
    at_once(ext, &state.records, &d, &conn).await
}

/// Reads an opened mailbox at once.
pub async fn at_once(
    ext: &Integrations,
    records: &Records,
    d: &Document,
    conn: &Conn,
) -> ApiResult<Value> {
    if !supported(&conn.provider.id) {
        return Err(ApiError::bad_request(
            "Only Gmail, Microsoft 365 and SMTP connections can be read.",
        ));
    }
    if !on(conn) {
        return Err(ApiError::bad_request(
            "Reading is off: edit the connection and switch on \"Read incoming email\".",
        ));
    }
    store::must_work(d)?;
    let first = d
        .get_document("mail")
        .is_ok_and(|m| m.get_datetime("since").is_ok());
    let read = one(ext, records, &conn.org, &conn.id).await;
    let told = read.map_err(ApiError::bad_request)?;
    Ok(json!({ "told": told, "busy": told.is_none(), "started": !first }))
}

async fn read_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    tester(&state, &headers, &org).await?;
    Ok(Json(by_hand(&ext, &state, &org, &id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_name_people() {
        assert_eq!(
            people("\"Rao, Asha\" <Asha@X.example>, ravi@x.example, nobody"),
            [
                ("Rao, Asha".to_owned(), "asha@x.example".to_owned()),
                (String::new(), "ravi@x.example".to_owned())
            ]
        );
        assert!(people("").is_empty());
    }

    #[test]
    fn machines_are_told_from_people() {
        let h = |name: &str, value: &str| json!([{ "name": name, "value": value }]);
        assert!(automated(
            &h("auto-submitted", "auto-replied"),
            "a@x.example"
        ));
        assert!(!automated(&h("Auto-Submitted", "no"), "a@x.example"));
        assert!(automated(&h("Precedence", "bulk"), "a@x.example"));
        assert!(automated(
            &h("List-Unsubscribe", "<https://x>"),
            "a@x.example"
        ));
        assert!(automated(&json!([]), "no-reply@x.example"));
        assert!(automated(&Value::Null, "mailer-daemon@x.example"));
        assert!(!automated(&Value::Null, "norah@x.example"));
    }

    #[test]
    fn html_becomes_words() {
        let html = "<html><head><title>T</title></head><style>p{a>b}</style><body><p>Hi&nbsp;Asha &amp; Ravi,</p>\
                    <div>2 &lt; 3<br>bye</div> <b";
        assert_eq!(words(html), "Hi Asha & Ravi,\n2 < 3\nbye");
        assert_eq!(words("plain"), "plain");
        assert_eq!(words("<style>never closed"), "never closed");
    }
}
