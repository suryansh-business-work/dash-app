//! The inboxes connected in Integrations. Each new mail in one arrives as `integrations.inbound-emails.created`; a
//! support mailbox takes the mails of its own address once an owner or admin says so, and not before.
//!
//! A mail is written down first and worked on by a schedule: the event loop must stay free, as the AI that may word the
//! reply answers through it. A mail is known by its sender and Message-ID, so one that is told twice, or comes through
//! two connections, is taken once. Its text goes as soon as it is dealt with; what stays for a year is which ticket it
//! went to, so that an answer finds it by its headers.

use crate::SYSTEM;
use crate::mail_in::{InboundInput, LONGEST, mailbox_of, receive_mail};
use crate::routes::{self, live, obj, save};
use crate::rules::{self, flag, now_ms, text};
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::error::{Error, ErrorKind, WriteFailure};
use mongodb::options::{IndexOptions, ReturnDocument};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::Draft;
use portal_engine::links::token_hash;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::is_email;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::Duration;

pub const EVENT: &str = "integrations.inbound-emails.created";
/// Integrations noticed that a connection stopped working, works again, or that its sign-in ends soon.
pub const HEALTH: &str = "integrations.alerts.created";
pub const SCHEDULE: &str = "support.incoming-mail";
/// The mails that were taken, or set aside.
const MAILS: &str = "_mails";
/// The inboxes Integrations told mails of: `_id` is `org|address`.
const INBOXES: &str = "_inboxes";
/// What Integrations last said about a connection: `_id` is `org|connection`.
const CONNECTIONS: &str = "_connections";
const KEEP_DAYS: u64 = 365;
const MOST_TRIES: i32 = 5;
/// One run stops taking new mails after this long; the next goes on.
const RUN: Duration = Duration::from_secs(120);
/// A mail somebody works on is free again after this long.
const LEASE_MS: i64 = 180_000;

fn mails(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(MAILS)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let index = |keys: Document, options: Option<IndexOptions>| {
        IndexModel::builder().keys(keys).options(options).build()
    };
    let gone = IndexOptions::builder()
        .expire_after(Duration::from_secs(KEEP_DAYS * 86_400))
        .build();
    mails(records)
        .create_indexes([
            index(doc! { "at": 1 }, Some(gone)),
            index(doc! { "state": 1, "free": 1 }, None),
            index(doc! { "orgId": 1, "messageId": 1 }, None),
            index(doc! { "orgId": 1, "thread": 1 }, None),
            index(doc! { "orgId": 1, "ticket": 1 }, None),
        ])
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn duplicate(e: &Error) -> bool {
    matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
}

// ---------- an incoming mail ----------

fn list<'a>(v: &'a Value, key: &str) -> Vec<&'a str> {
    let items = v[key].as_array().into_iter().flatten();
    items.filter_map(Value::as_str).collect()
}

fn said<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().map(str::trim).unwrap_or_default()
}

/// The mailbox a mail is for, when it takes mails from the connected inbox.
async fn taker(records: &Records, org: &str, address: &str) -> ApiResult<Option<RecordView>> {
    let found = mailbox_of(records, org, address).await?;
    Ok(found.filter(|m| flag(&m.values, "fromInbox") == Some(true)))
}

/// Writes down a mail of a chosen inbox. Nothing for a mail that was told before.
pub async fn arrived(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let v = &ev.data["values"];
    let address = said(v, "mailbox").to_lowercase();
    if address.is_empty() {
        return Ok(());
    }
    let now = DateTime::now();
    let connection = said(v, "connection");
    records
        .db
        .collection::<Document>(INBOXES)
        .update_one(
            doc! { "_id": format!("{org}|{address}") },
            doc! { "$set": { "orgId": org, "mailbox": &address, "lastAt": now, "connection": connection } },
        )
        .upsert(true)
        .await?;
    // A mail came through: whatever was broken is not any more.
    let read = doc! { "_id": format!("{org}|{connection}"), "kind": "failed", "at": { "$lt": &ev.occurred_at } };
    let well = doc! { "$set": { "kind": "recovered", "at": &ev.occurred_at } };
    connections(records).update_one(read, well).await?;
    if taker(records, org, &address).await?.is_none() {
        return Ok(());
    }
    let id = ev.data["id"].as_str().unwrap_or(&ev.id);
    let from = said(v, "from").to_lowercase();
    let message = match said(v, "messageId") {
        "" => id,
        m => m,
    };
    let mut people = list(v, "to");
    people.extend(list(v, "cc"));
    let people: Vec<String> = people.iter().map(|p| p.trim().to_lowercase()).collect();
    let thread = match said(v, "threadId") {
        "" => Bson::Null,
        t => Bson::String(format!("{}|{t}", said(v, "connection"))),
    };
    let row = doc! {
        "_id": token_hash(&format!("{org}|{from}|{message}")), "orgId": org, "state": "new", "tries": 0, "free": now, "at": now,
        "source": format!("integrations.inbound-emails:{id}"), "from": from, "people": people, "messageId": message,
        "thread": thread, "letter": v.to_string(),
    };
    match mails(records).insert_one(row).await {
        Err(e) if !duplicate(&e) => Err(e.into()),
        _ => Ok(()),
    }
}

fn connections(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(CONNECTIONS)
}

/// Keeps the latest news of a connection. An older one that comes late changes nothing.
pub async fn health(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let (connection, kind) = (said(v, "connection"), said(v, "kind"));
    if connection.is_empty() || !["failed", "recovered", "expiring"].contains(&kind) {
        return Ok(());
    }
    let org = ev.org_id.as_str();
    let why: String = said(v, "message").chars().take(400).collect();
    let id = format!("{org}|{connection}");
    let set = doc! { "orgId": org, "kind": kind, "why": why, "at": &ev.occurred_at };
    let newer = doc! { "_id": &id, "at": { "$lt": &ev.occurred_at } };
    let told = connections(records)
        .update_one(newer, doc! { "$set": set.clone() })
        .await?;
    if told.matched_count == 0 {
        let mut first = set;
        first.insert("_id", id);
        match connections(records).insert_one(first).await {
            Err(e) if !duplicate(&e) => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

/// Why a mail opens nothing: a machine sent it, or the organization itself did.
async fn set_aside(
    records: &Records,
    org: &str,
    v: &Value,
    from: &str,
) -> ApiResult<Option<&'static str>> {
    if v["automated"] == true {
        return Ok(Some("It was sent by a machine."));
    }
    if !is_email(from) {
        return Ok(Some("Its sender has no valid address."));
    }
    let ours = records
        .db
        .collection::<Document>(INBOXES)
        .find_one(doc! { "_id": format!("{org}|{from}") })
        .await?;
    if ours.is_some() || mailbox_of(records, org, from).await?.is_some() {
        return Ok(Some("It is the organization's own."));
    }
    Ok(None)
}

/// The text without the conversation an email program quotes under an answer ("On … wrote:" and lines with ">").
/// All of it when nothing else is in there.
fn own_words(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let quoted = |l: &&str| l.trim().is_empty() || l.trim_start().starts_with('>');
    let cut = lines.iter().enumerate().position(|(i, l)| {
        let l = l.trim();
        let rest = &lines[i + 1..];
        l.starts_with("On ")
            && l.ends_with("wrote:")
            && rest.iter().any(|r| r.trim_start().starts_with('>'))
            && rest.iter().all(quoted)
    });
    let own = lines[..cut.unwrap_or(lines.len())].join("\n");
    let own = own.trim();
    if own.is_empty() { text.trim() } else { own }.to_owned()
}

fn size(bytes: i64) -> String {
    if bytes >= 1_048_576 {
        format!("{} MB", bytes / 1_048_576)
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

/// What the ticket says: the mail's words, whether it was longer, and the names of its files. The files themselves are
/// not sent here; they are in the mailbox.
fn letter(v: &Value) -> String {
    let mut tail = String::new();
    let own = own_words(said(v, "text"));
    if v["cut"] == true || own.chars().count() > LONGEST {
        tail.push_str("\n\n(The email is longer. The rest is in the mailbox.)");
    }
    let files: Vec<String> = v["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let name: String = f["name"].as_str()?.chars().take(120).collect();
            Some(format!(
                "- {name} ({})",
                size(f["size"].as_i64().unwrap_or(0))
            ))
        })
        .take(20)
        .collect();
    if !files.is_empty() {
        let _ = write!(
            tail,
            "\n\nFiles in the email (they are in the mailbox):\n{}",
            files.join("\n")
        );
    }
    let room = LONGEST.saturating_sub(tail.chars().count());
    let body: String = own.chars().take(room).collect();
    let body = format!("{body}{tail}");
    match body.trim() {
        "" => "(The email has no text.)".into(),
        b => b.to_owned(),
    }
}

/// The ticket an earlier mail of the same conversation went to, and who was in that ticket's mails.
async fn earlier(
    records: &Records,
    org: &str,
    row: &Document,
    v: &Value,
) -> ApiResult<(Option<String>, Vec<String>)> {
    let refs: Vec<&str> = [said(v, "inReplyTo"), said(v, "references")]
        .iter()
        .flat_map(|s| s.split_whitespace())
        .take(50)
        .collect();
    let mut any = vec![doc! { "messageId": { "$in": refs } }];
    if let Ok(t) = row.get_str("thread") {
        any.push(doc! { "thread": t });
    }
    let found = mails(records)
        .find_one(doc! { "orgId": org, "ticket": { "$type": "string" }, "$or": any })
        .sort(doc! { "at": -1 })
        .await?;
    let Some(ticket) = found.and_then(|d| d.get_str("ticket").ok().map(str::to_owned)) else {
        return Ok((None, Vec::new()));
    };
    let mut people = Vec::new();
    let mut rows = mails(records)
        .find(doc! { "orgId": org, "ticket": &ticket })
        .limit(200)
        .await?;
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let in_it = d.get_array("people").into_iter().flatten();
        people.extend(in_it.filter_map(Bson::as_str).map(str::to_owned));
    }
    Ok((Some(ticket), people))
}

/// Deals with one mail: the ticket it went to, or why it opened nothing.
async fn deal(records: &Records, row: &Document) -> ApiResult<Document> {
    let org = row.get_str("orgId").unwrap_or_default();
    let from = row.get_str("from").unwrap_or_default();
    let v: Value =
        serde_json::from_str(row.get_str("letter").unwrap_or_default()).unwrap_or_default();
    let skipped = |why: &str| Ok(doc! { "state": "skipped", "why": why });
    if let Some(why) = set_aside(records, org, &v, from).await? {
        return skipped(why);
    }
    // Switched off since the mail came.
    if taker(records, org, said(&v, "mailbox")).await?.is_none() {
        return skipped("The mailbox no longer reads this inbox.");
    }
    let source = row.get_str("source").unwrap_or_default().to_owned();
    if let Some(t) = records.find_by_source(org, "tickets", &source).await?
        && text(&t.values, "ticketNo").is_some()
    {
        // A try that broke off after the ticket was opened.
        return Ok(doc! { "state": "done", "why": null, "ticket": t.id });
    }
    let (answers, people) = earlier(records, org, row, &v).await?;
    let input = InboundInput {
        mailbox: said(&v, "mailbox").to_owned(),
        from_email: from.to_owned(),
        from_name: said(&v, "name").chars().take(120).collect(),
        subject: said(&v, "subject").to_owned(),
        body: letter(&v),
        thread_id: row.get_str("thread").unwrap_or_default().to_owned(),
        answers,
        people,
        source: Some(source),
    };
    let done = receive_mail(records, org, &input, SYSTEM).await?;
    if let Some(why) = done["skipped"].as_str() {
        return skipped(why);
    }
    let ticket = done["ticket"]["id"].as_str().or(done["ticket"].as_str());
    Ok(doc! { "state": "done", "why": null, "ticket": ticket })
}

/// Takes the next mail that waits.
async fn next(records: &Records) -> ApiResult<Option<Document>> {
    let now = now_ms();
    let found = mails(records)
        .find_one_and_update(
            doc! { "state": "new", "free": { "$lte": DateTime::from_millis(now) } },
            doc! { "$set": { "free": DateTime::from_millis(now + LEASE_MS) }, "$inc": { "tries": 1 } },
        )
        .sort(doc! { "at": 1, "_id": 1 })
        .return_document(ReturnDocument::After)
        .await?;
    Ok(found)
}

/// A mail that did not work: again in a while, and after the last try the mailbox says why.
async fn failed(records: &Records, row: &Document, why: &str) -> ApiResult<Document> {
    let tries = row.get_i32("tries").unwrap_or(MOST_TRIES);
    if tries < MOST_TRIES {
        let again = DateTime::from_millis(now_ms() + i64::from(tries) * 60_000);
        return Ok(doc! { "$set": { "free": again, "why": why } });
    }
    let org = row.get_str("orgId").unwrap_or_default();
    let v: Value =
        serde_json::from_str(row.get_str("letter").unwrap_or_default()).unwrap_or_default();
    if let Some(m) = mailbox_of(records, org, said(&v, "mailbox")).await? {
        let line = format!(
            "An email from {} opened no ticket: {why}",
            row.get_str("from").unwrap_or_default()
        );
        let line: String = line.chars().take(500).collect();
        let set = obj(json!({ "lastError": line }));
        save(records, org, "mailboxes", &m, set, SYSTEM).await?;
    }
    Ok(doc! { "$set": { "state": "failed", "why": why }, "$unset": { "letter": "" } })
}

/// The schedule: deals with every mail that waits.
pub async fn sweep(records: &Records) -> ApiResult<()> {
    let started = std::time::Instant::now();
    while started.elapsed() < RUN {
        let Some(row) = next(records).await? else {
            break;
        };
        let change = match deal(records, &row).await {
            Ok(set) => doc! { "$set": set, "$unset": { "letter": "" } },
            Err(e) => failed(records, &row, &e.message).await?,
        };
        let id = row.get_str("_id").unwrap_or_default();
        mails(records)
            .update_one(doc! { "_id": id }, change)
            .await?;
    }
    Ok(())
}

// ---------- which inboxes ----------

/// The inboxes mails were told of: when the last one came, whether a support mailbox takes them, and whether the email
/// account behind each still works (`state`: connected, failed or expiring, with `why`).
pub async fn inboxes(records: &Records, org: &str) -> ApiResult<Value> {
    let taken: Vec<String> = records
        .all(
            org,
            "mailboxes",
            &Map::from_iter([("fromInbox".into(), json!(true))]),
        )
        .await?
        .iter()
        .filter_map(|m| text(&m.values, "mailbox").map(|a| a.to_lowercase()))
        .collect();
    let mut rows = records
        .db
        .collection::<Document>(INBOXES)
        .find(doc! { "orgId": org })
        .sort(doc! { "mailbox": 1 })
        .await?;
    let mut news: HashMap<String, Document> = HashMap::new();
    let mut told = connections(records).find(doc! { "orgId": org }).await?;
    while told.advance().await? {
        let d = told.deserialize_current()?;
        news.insert(d.get_str("_id").unwrap_or_default().to_owned(), d);
    }
    let mut items = Vec::new();
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let address = d.get_str("mailbox").unwrap_or_default();
        let connection = d.get_str("connection").unwrap_or_default();
        let bad = news
            .get(&format!("{org}|{connection}"))
            .filter(|n| n.get_str("kind") != Ok("recovered"));
        items.push(json!({
            "state": bad.and_then(|n| n.get_str("kind").ok()).unwrap_or("connected"),
            "why": bad.and_then(|n| n.get_str("why").ok()),
            "mailbox": address, "taken": taken.iter().any(|t| t == address),
            "lastAt": d.get_datetime("lastAt").ok().map(|t| rules::iso(t.timestamp_millis())),
        }));
    }
    Ok(json!(items))
}

/// Makes a mailbox take the mails of the connected inbox of its address, or stop.
pub async fn choose(
    records: &Records,
    org: &str,
    id: &str,
    on: bool,
    by: &str,
) -> ApiResult<RecordView> {
    let mailbox = live(records, org, "mailboxes", id).await?;
    let set = obj(json!({ "fromInbox": on }));
    save(records, org, "mailboxes", &mailbox, set, by).await
}

/// Only owners and admins choose what is read and how it is sorted: the plain record API, which every member has,
/// keeps both as they are, and the address of a mailbox that reads an inbox too.
pub fn keep_choice(draft: &Draft) -> ApiResult<()> {
    let before = draft.current.as_ref().map(|c| &c.values);
    let is = |v: Option<&Map<String, Value>>, key: &str| {
        let v = v.and_then(|v| v.get(key)).unwrap_or(&Value::Null);
        if *v == json!(false) || *v == json!("") {
            Value::Null
        } else {
            v.clone()
        }
    };
    let changed = |key: &str| is(before, key) != is(Some(&draft.values), key);
    for key in ["fromInbox", "sortingRules"] {
        if changed(key) {
            let why = "Owners and admins change this on the Mail automation page.";
            return Err(routes::field_error(key, why));
        }
    }
    if changed("mailbox") && is(before, "fromInbox") == json!(true) {
        let why = "This mailbox reads the connected inbox. Switch that off first.";
        return Err(routes::field_error("mailbox", why));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_kept_without_what_it_quotes() {
        let answer = "Yes, please.\n\nOn Mon, Asha wrote:\n> Shall we?\n>\n> Support\n";
        assert_eq!(own_words(answer), "Yes, please.");
        let below = "On Mon, Asha wrote:\n> Shall we?\n\nYes.";
        assert_eq!(own_words(below), below, "the answer is under the question");
        let only = "On Mon, Asha wrote:\n> Shall we?";
        assert_eq!(own_words(only), only);
        assert_eq!(own_words("On Monday she wrote:"), "On Monday she wrote:");
    }

    #[test]
    fn a_letter_names_its_files_and_says_when_it_is_cut() {
        let v = json!({ "text": " Hello ", "cut": false, "attachments": [
            { "name": "a.pdf", "type": "application/pdf", "size": 3_145_728 }, { "name": "b.txt", "size": 10 }, { "size": 1 } ] });
        assert_eq!(
            letter(&v),
            "Hello\n\nFiles in the email (they are in the mailbox):\n- a.pdf (3 MB)\n- b.txt (1 KB)"
        );
        assert_eq!(letter(&json!({})), "(The email has no text.)");
        let long = letter(&json!({ "text": "é".repeat(12_000) }));
        assert_eq!(long.chars().count(), LONGEST);
        assert!(long.ends_with("The rest is in the mailbox.)"));
        assert!(letter(&json!({ "text": "Hi", "cut": true })).starts_with("Hi\n\n(The email"));
    }
}
