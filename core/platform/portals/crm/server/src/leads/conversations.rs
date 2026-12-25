//! Email conversations of a lead: every email to and from them that belongs together, the parts an answer needs so
//! that mail apps show it in the same conversation, and the addresses the mail service reads attached files from.

use crate::leads::comms::{self, COMMS, s};
use crate::leads::service;
use crate::store;
use axum::extract::{Path, State};
use axum::response::Response;
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files::{self, FileMeta};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde_json::{Value, json};
use std::collections::HashSet;

/// What opens a file of one email: the hash of its key, and the file.
const FILES: &str = "crm_mail_files";
const FILE_DAYS: i64 = 7;
/// A picture in a chat stays to be seen there.
const CHAT_FILE_DAYS: i64 = 365;
const FILES_MAX: usize = 10;
const BYTES_MAX: u64 = 7 * 1024 * 1024;
const COPIES_MAX: usize = 20;
/// The emails of a lead that are looked through for one conversation.
const LOGS: i64 = 1000;

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    let ttl = IndexOptions::builder()
        .expire_after(std::time::Duration::ZERO)
        .build();
    let gone = IndexModel::builder()
        .keys(doc! { "until": 1 })
        .options(ttl)
        .build();
    store::coll(db, FILES).create_index(gone).await.map(|_| ())
}

fn wrong(field: &str, why: String) -> ApiError {
    service::invalid([(field.to_owned(), why)].into())
}

/// The people who get a copy: each address once.
pub fn copies(raw: &str) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for one in raw.split([',', ';', ' ', '\n']).map(str::trim) {
        let one = one.to_lowercase();
        if one.is_empty() || out.contains(&one) {
            continue;
        }
        if !is_email(&one) {
            return Err(wrong("cc", format!("{one} is not an email address")));
        }
        out.push(one);
    }
    if out.len() > COPIES_MAX {
        return Err(wrong("cc", format!("At most {COPIES_MAX} addresses")));
    }
    Ok(out)
}

/// The files somebody attached: they exist, they may read them, and together they fit in an email.
pub async fn attached(
    records: &Records,
    org: &str,
    ids: &[String],
    by: &str,
) -> ApiResult<Vec<FileMeta>> {
    if ids.len() > FILES_MAX {
        return Err(wrong(
            "files",
            format!("An email takes at most {FILES_MAX} files"),
        ));
    }
    let mut known = files::lookup(&records.db, org, ids).await?;
    let mut out = Vec::new();
    for id in ids {
        let Some(file) = known.remove(id) else {
            return Err(wrong(
                "files",
                "One of the files no longer exists. Upload it again.".into(),
            ));
        };
        if !files::member_may_read(records, org, id, by).await? {
            return Err(wrong("files", "You cannot attach this file.".into()));
        }
        out.push(file);
    }
    if out.iter().map(|f| f.size).sum::<u64>() > BYTES_MAX {
        return Err(wrong(
            "files",
            format!(
                "The files are larger than {} MB together",
                BYTES_MAX / 1024 / 1024
            ),
        ));
    }
    Ok(out)
}

/// A new address of a file, for `days`.
async fn address(records: &Records, org: &str, id: &str, days: i64) -> ApiResult<String> {
    let until = DateTime::from_millis(DateTime::now().timestamp_millis() + days * 86_400_000);
    let key = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    store::coll(&records.db, FILES)
        .insert_one(doc! { "_id": token_hash(&key), "org": org, "file": id, "until": until })
        .await?;
    Ok(format!("{}/api/crm-mail-files/{key}", portal_url("crm")))
}

/// An address for each file, one per line, that only this email has and that stops working after a week.
pub async fn addresses(records: &Records, org: &str, ids: &[String]) -> ApiResult<String> {
    let mut out = Vec::new();
    for id in ids {
        out.push(address(records, org, id, FILE_DAYS).await?);
    }
    Ok(out.join("\n"))
}

/// The address WhatsApp reads an uploaded file from: it ends with the file's name, which tells what it is.
pub async fn chat_file(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<String> {
    let found = attached(records, org, &[id.to_owned()], by).await?;
    let name: String = found[0]
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let at = address(records, org, id, CHAT_FILE_DAYS).await?;
    Ok(format!("{at}/{name}"))
}

/// `GET /api/crm-mail-files/{key}`: the file of one email, for the mail service.
pub async fn open_file(state: State<AppState>, Path(key): Path<String>) -> ApiResult<Response> {
    file_of(state, key).await
}

/// `GET /api/crm-mail-files/{key}/{name}`: the file of a WhatsApp message.
pub async fn open_named(
    state: State<AppState>,
    Path((key, _)): Path<(String, String)>,
) -> ApiResult<Response> {
    file_of(state, key).await
}

async fn file_of(State(state): State<AppState>, key: String) -> ApiResult<Response> {
    let gone = || ApiError::not_found("This file is no longer here.");
    let db = &state.records.db;
    let find = doc! { "_id": token_hash(&key), "until": { "$gt": DateTime::now() } };
    let d = store::coll(db, FILES)
        .find_one(find)
        .await?
        .ok_or_else(gone)?;
    let found = files::bytes(db, &s(&d, "org"), &s(&d, "file")).await?;
    let (meta, bytes) = found.ok_or_else(gone)?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

/// A subject without the `Re:` and `Fwd:` mail apps put before it.
pub fn bare_subject(subject: &str) -> String {
    let mut rest = subject.trim();
    while let Some((before, after)) = rest.split_once(':') {
        if !matches!(
            before.trim().to_lowercase().as_str(),
            "re" | "fw" | "fwd" | "aw" | "sv" | "antw"
        ) {
            break;
        }
        rest = after.trim();
    }
    rest.to_lowercase()
}

fn ids(d: &Document) -> impl Iterator<Item = String> {
    let all = format!("{} {}", s(d, "messageId"), s(d, "references"));
    let list: Vec<String> = all.split_whitespace().map(str::to_owned).collect();
    list.into_iter()
}

/// The emails that belong together with one, oldest first: they name each other's message, or have the same subject.
async fn thread(records: &Records, org: &str, log: &Document) -> ApiResult<Vec<Document>> {
    let lead = s(log, "lead");
    let mut of = doc! { "org": org, "type": "EMAIL", "lead": &lead };
    if lead.is_empty() {
        of.insert("contact", s(log, "contact"));
    }
    let mut left: Vec<Document> = store::coll(&records.db, COMMS)
        .find(of)
        .sort(doc! { "createdAt": -1 })
        .limit(LOGS)
        .await?
        .try_collect()
        .await?;
    left.retain(|d| s(d, "_id") != s(log, "_id"));
    let mut found = vec![log.clone()];
    let mut messages: HashSet<String> = ids(log).collect();
    let mut subjects = HashSet::from([bare_subject(&s(log, "subject"))]);
    loop {
        let (ours, others): (Vec<_>, Vec<_>) = left.into_iter().partition(|d| {
            let subject = bare_subject(&s(d, "subject"));
            (!subject.is_empty() && subjects.contains(&subject))
                || ids(d).any(|id| messages.contains(&id))
        });
        left = others;
        if ours.is_empty() {
            break;
        }
        for d in ours {
            messages.extend(ids(&d));
            subjects.insert(bare_subject(&s(&d, "subject")));
            found.push(d);
        }
    }
    let at = |d: &Document| d.get_datetime("createdAt").copied().ok();
    found.sort_by_key(at);
    Ok(found)
}

/// What an answer to a log's conversation carries.
pub struct Answer {
    pub subject: String,
    /// The inbox the conversation is in: answers to the answer go there too.
    pub mailbox: String,
    pub in_reply_to: String,
    pub references: String,
}

async fn email(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    let d = comms::get_doc(records, org, id).await?;
    if s(&d, "type") != "EMAIL" {
        return Err(ApiError::bad_request("This is not an email."));
    }
    Ok(d)
}

/// The conversation as text, oldest first, for the AI.
pub async fn talk(records: &Records, org: &str, lead: &str, id: &str) -> ApiResult<String> {
    let log = email(records, org, id).await?;
    if s(&log, "lead") != lead {
        return Err(ApiError::not_found("This email is not one of this lead."));
    }
    let all = thread(records, org, &log).await?;
    let lines = all.iter().map(|d| {
        let who = if s(d, "direction") == "INBOUND" {
            "Lead"
        } else {
            "Team"
        };
        format!("{who}: {}", portal_engine::mail::plain_text(&s(d, "body")))
    });
    Ok(lines.collect::<Vec<_>>().join("\n\n"))
}

pub async fn answer(records: &Records, org: &str, lead: &str, id: &str) -> ApiResult<Answer> {
    let log = email(records, org, id).await?;
    if s(&log, "lead") != lead {
        return Err(ApiError::not_found("This email is not one of this lead."));
    }
    let all = thread(records, org, &log).await?;
    let subject = s(&log, "subject");
    let last = all.iter().rev().find(|d| !s(d, "messageId").is_empty());
    let (in_reply_to, references) = last.map_or_else(Default::default, |d| {
        let id = s(d, "messageId");
        let before = s(d, "references");
        (id.clone(), format!("{before} {id}").trim().to_owned())
    });
    let inbox = all.iter().rev().find(|d| s(d, "direction") == "INBOUND");
    Ok(Answer {
        subject: if bare_subject(&subject) == subject.trim().to_lowercase() {
            format!("Re: {}", subject.trim())
        } else {
            subject
        },
        mailbox: inbox
            .map(|d| s(d, "providerName"))
            .filter(|m| is_email(m))
            .unwrap_or_default(),
        in_reply_to,
        references,
    })
}

/// A conversation as its window shows it: every email, whom an answer goes to, and who gets a copy.
pub async fn view(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let log = email(records, org, id).await?;
    let all = thread(records, org, &log).await?;
    let last = all.last().unwrap_or(&log);
    Ok(json!({
        "subject": s(&log, "subject"),
        "to": s(last, "contactValue"),
        "contactName": s(last, "contactName"),
        "cc": s(last, "cc"),
        "messages": all.iter().map(comms::view).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn subjects_and_copies_are_tidied() {
        assert_eq!(
            bare_subject(" RE: Fwd: Re : Lunch: Friday "),
            "lunch: friday"
        );
        assert_eq!(bare_subject("Price"), "price");
        assert_eq!(
            copies("A@b.in; c@d.in, a@b.in").unwrap(),
            ["a@b.in", "c@d.in"]
        );
        assert!(copies("nobody").is_err());
        let many: Vec<String> = (0..21).map(|n| format!("a{n}@b.in")).collect();
        assert!(copies(&many.join(",")).is_err());
    }
}
