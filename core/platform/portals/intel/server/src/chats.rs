//! A person's chats: questions, their answers, and what the person did with them (stop, ask again, change, save,
//! rate). A chat belongs to one person; nobody else reads it, an admin only sees in `questions` that something was
//! asked. Whether an answer may still be shown is decided every time it is read, not when it was written.

use crate::answer::{self, Given, Outcome, Turn};
use crate::audit;
use crate::files::{self, FileInput};
use crate::index::{now, text};
use crate::known::{FILES, INTEL, Known, OUTSIDE, portal_name};
use crate::reach::{Reach, check, viewer};
use crate::rules;
use crate::search::{Hit, by_ids, keys_of, stored_text};
use crate::settings::{self, DEPTHS};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::{IndexOptions, ReturnDocument};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub const CHATS: &str = "_chats";
pub const MESSAGES: &str = "_messages";
/// The audit module: who asked, from which portals, and how it went. Never the question's words.
pub const QUESTIONS: &str = "questions";

const THINKING: &str = "thinking";
const MAX_MESSAGES: u64 = 100;

fn chats(db: &Database) -> Collection<Document> {
    db.collection(CHATS)
}

fn messages(db: &Database) -> Collection<Document> {
    db.collection(MESSAGES)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let plain = |keys: Document| IndexModel::builder().keys(keys).build();
    chats(db)
        .create_index(plain(doc! { "org": 1, "person": 1, "updatedAt": -1 }))
        .await?;
    messages(db)
        .create_indexes([
            plain(doc! { "org": 1, "person": 1, "savedAt": -1 }),
            plain(doc! { "chat": 1, "askedAt": 1 }),
            // One question at a time in a chat.
            IndexModel::builder()
                .keys(doc! { "chat": 1 })
                .options(
                    IndexOptions::builder()
                        .name("one-thinking".to_owned())
                        .unique(true)
                        .partial_filter_expression(doc! { "status": THINKING })
                        .build(),
                )
                .build(),
        ])
        .await?;
    Ok(())
}

fn busy() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "The last question of this chat is still being answered. Wait for it or stop it.",
    )
}

fn is_duplicate(e: &mongodb::error::Error) -> bool {
    e.to_string().contains("E11000")
}

fn no_chat() -> ApiError {
    ApiError::not_found("This chat does not exist any more.")
}

fn no_message() -> ApiError {
    ApiError::not_found("This question does not exist any more.")
}

fn mine(reach: &Reach) -> Document {
    doc! { "org": &reach.org, "person": &reach.email }
}

// Reading

fn chat_json(d: &Document) -> Value {
    json!({
        "id": text(d, "_id"), "title": text(d, "title"), "pinned": d.get_bool("pinned").unwrap_or(false),
        "archived": d.get_bool("archived").unwrap_or(false), "createdAt": d.get_i64("createdAt").ok(),
        "updatedAt": d.get_i64("updatedAt").ok(),
    })
}

/// The person's chats, pinned ones first.
pub async fn list(db: &Database, reach: &Reach, q: &str, archived: bool) -> ApiResult<Value> {
    let mut filter = mine(reach);
    filter.insert("archived", archived);
    let q = q.trim();
    if !q.is_empty() {
        let like = doc! { "$regex": regex::escape(q), "$options": "i" };
        let mut asked = mine(reach);
        asked.insert("question", like.clone());
        let in_chats = messages(db).distinct("chat", asked).await?;
        filter.insert(
            "$or",
            vec![doc! { "title": like }, doc! { "_id": { "$in": in_chats } }],
        );
    }
    let rows: Vec<Document> = chats(db)
        .find(filter)
        .sort(doc! { "pinned": -1, "updatedAt": -1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    Ok(json!(rows.iter().map(chat_json).collect::<Vec<_>>()))
}

async fn chat_of(db: &Database, reach: &Reach, id: &str) -> ApiResult<Document> {
    let mut filter = mine(reach);
    filter.insert("_id", id);
    chats(db).find_one(filter).await?.ok_or_else(no_chat)
}

async fn message_of(db: &Database, reach: &Reach, id: &str) -> ApiResult<Document> {
    let mut filter = mine(reach);
    filter.insert("_id", id);
    messages(db).find_one(filter).await?.ok_or_else(no_message)
}

/// Questions nobody is working on any more (the server restarted) count as failed.
async fn give_up_stuck(db: &Database, reach: &Reach) -> ApiResult<()> {
    let mut filter = mine(reach);
    filter.insert("status", THINKING);
    filter.insert("expiresAt", doc! { "$lt": now() });
    let result = json!({ "errorKind": "slow", "error": "The answer took too long. Ask again." });
    messages(db)
        .update_many(
            filter,
            doc! { "$set": { "status": "failed", "finishedAt": now(), "result": result.to_string() } },
        )
        .await?;
    Ok(())
}

/// The records of a message: `{ id, n, keys, cited }`.
struct Used {
    id: String,
    n: i64,
    keys: Vec<String>,
    cited: bool,
}

fn used(d: &Document) -> Vec<Used> {
    d.get_array("used")
        .map(|a| {
            a.iter()
                .filter_map(Bson::as_document)
                .map(|u| Used {
                    id: text(u, "id").to_owned(),
                    n: u.get_i64("n").unwrap_or(0),
                    keys: u
                        .get_array("keys")
                        .map(|k| {
                            k.iter()
                                .filter_map(|b| b.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default(),
                    cited: u.get_bool("cited").unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// May a record's fields that an answer was written from still be read? A field that became private since then hides
/// the answer.
fn still_readable(known: &Known, d: &Document, keys: &[String]) -> bool {
    let (portal, module) = (text(d, "portal"), text(d, "module"));
    portal == INTEL
        || known.kind(portal, module).is_some_and(|k| {
            keys.iter()
                .all(|key| k.fields.iter().any(|f| f.key == *key))
        })
}

/// Messages as the person may see them now. An answer is held back when they can no longer open a record it was
/// written from, when a record it quotes was deleted, or when one of its fields became private.
pub async fn views(db: &Database, reach: &Reach, rows: &[Document]) -> ApiResult<Vec<Value>> {
    let ids: Vec<String> = rows
        .iter()
        .flat_map(used)
        .map(|u| u.id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let (_, gone) = check(db, reach, &ids).await?;
    let docs: HashMap<String, Document> = by_ids(db, reach, &ids)
        .await?
        .into_iter()
        .map(|d| (text(&d, "_id").to_owned(), d))
        .collect();
    let known = &reach.known;
    Ok(rows.iter().map(|d| view(known, d, &docs, &gone)).collect())
}

fn view(
    known: &Known,
    d: &Document,
    docs: &HashMap<String, Document>,
    gone: &HashSet<String>,
) -> Value {
    let result: Value = serde_json::from_str(text(d, "result")).unwrap_or_default();
    let used = used(d);
    let mut hidden = "";
    let answered = text(d, "status") == "answered";
    for u in used.iter().filter(|_| answered) {
        match docs.get(&u.id) {
            Some(doc) if still_readable(known, doc, &u.keys) => {}
            None if gone.contains(&u.id) => {
                if u.cited && hidden.is_empty() {
                    hidden = "deleted";
                }
            }
            _ => hidden = "access",
        }
    }
    let wanted = rules::words(text(d, "question"));
    let sources: Vec<Value> = used
        .iter()
        .filter_map(|u| {
            let row = docs.get(&u.id)?;
            let body = stored_text(row);
            let best = rules::passages(&body)
                .into_iter()
                .map(|p| (rules::coverage(&wanted, &p), p))
                .reduce(|a, b| if b.0 > a.0 { b } else { a })
                .map_or_else(String::new, |(_, p)| p);
            let hit = Hit {
                doc: u.id.clone(),
                portal: text(row, "portal").to_owned(),
                module: text(row, "module").to_owned(),
                record: text(row, "record").to_owned(),
                title: text(row, "title").to_owned(),
                passages: vec![best],
                keys: keys_of(row),
                flagged: row.get_bool("flagged").unwrap_or(false),
                at: row.get_i64("eventAt").unwrap_or(0),
                score: 0.0,
            };
            let mut s = hit.json(known, &wanted);
            s["n"] = json!(u.n);
            s["cited"] = json!(u.cited);
            Some(s)
        })
        .collect();
    let shown = hidden.is_empty();
    let list = |key: &str| {
        if shown {
            result[key].as_array().cloned().unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    json!({
        "id": text(d, "_id"), "chat": text(d, "chat"), "question": text(d, "question"), "depth": text(d, "depth"),
        "portals": d.get_array("portals").map(|a| a.iter().filter_map(Bson::as_str).collect::<Vec<_>>()).unwrap_or_default(),
        "status": text(d, "status"), "hidden": hidden, "claims": list("claims"), "followUps": list("followUps"),
        "sources": sources, "dropped": result["dropped"].as_u64().unwrap_or(0),
        "leftOut": result["leftOut"].as_u64().unwrap_or(0), "model": result["model"].as_str().unwrap_or_default(),
        "tokens": result["tokens"].as_u64().unwrap_or(0), "seconds": result["seconds"].as_f64().unwrap_or(0.0),
        "errorKind": result["errorKind"].as_str().unwrap_or_default(), "error": result["error"].as_str().unwrap_or_default(),
        "files": files::json_of(d), "askedAt": d.get_i64("askedAt").ok(), "saved": d.get_i64("savedAt").is_ok(), "rating": text(d, "rating"),
    })
}

/// One chat with its messages, oldest first.
pub async fn open(db: &Database, reach: &Reach, id: &str) -> ApiResult<Value> {
    give_up_stuck(db, reach).await?;
    let chat = chat_of(db, reach, id).await?;
    let rows: Vec<Document> = messages(db)
        .find(doc! { "chat": id })
        .sort(doc! { "askedAt": 1 })
        .await?
        .try_collect()
        .await?;
    let mut out = chat_json(&chat);
    out["messages"] = json!(views(db, reach, &rows).await?);
    Ok(out)
}

pub async fn one(db: &Database, reach: &Reach, id: &str) -> ApiResult<Value> {
    let row = message_of(db, reach, id).await?;
    let mut v = views(db, reach, std::slice::from_ref(&row)).await?;
    Ok(v.pop().unwrap_or_default())
}

/// The saved answers, newest first.
pub async fn saved(db: &Database, reach: &Reach, q: &str) -> ApiResult<Value> {
    let mut filter = mine(reach);
    filter.insert("savedAt", doc! { "$type": "long" });
    if !q.trim().is_empty() {
        filter.insert(
            "question",
            doc! { "$regex": regex::escape(q.trim()), "$options": "i" },
        );
    }
    let rows: Vec<Document> = messages(db)
        .find(filter)
        .sort(doc! { "savedAt": -1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    Ok(json!(views(db, reach, &rows).await?))
}

// Changing chats

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatEdit {
    /// A new title of 1 to 120 characters.
    pub title: Option<String>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
}

pub async fn change(db: &Database, reach: &Reach, id: &str, edit: &ChatEdit) -> ApiResult<Value> {
    let mut set = doc! {};
    if let Some(t) = &edit.title {
        let t = t.trim();
        if !(1..=120).contains(&t.chars().count()) {
            return Err(one_wrong("title", "Use 1 to 120 characters."));
        }
        set.insert("title", t);
    }
    if let Some(p) = edit.pinned {
        set.insert("pinned", p);
    }
    if let Some(a) = edit.archived {
        set.insert("archived", a);
    }
    if set.is_empty() {
        return Err(ApiError::bad_request("Nothing to change."));
    }
    chat_of(db, reach, id).await?;
    chats(db)
        .update_one(doc! { "_id": id }, doc! { "$set": set })
        .await?;
    Ok(chat_json(&chat_of(db, reach, id).await?))
}

/// The ids of the files given with these questions.
async fn files_of(db: &Database, which: Document) -> ApiResult<Vec<String>> {
    let rows: Vec<Document> = messages(db)
        .find(which)
        .projection(doc! { "files": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().flat_map(files::ids).collect())
}

/// Deletes questions with their answers and the files given with them.
async fn forget_messages(db: &Database, which: Document) -> ApiResult<()> {
    let gone = files_of(db, which.clone()).await?;
    messages(db).delete_many(which).await?;
    files::forget(db, &gone).await
}

/// Deletes a chat with its questions and answers, the saved ones too. It cannot be undone.
pub async fn delete(db: &Database, reach: &Reach, id: &str) -> ApiResult<Value> {
    chat_of(db, reach, id).await?;
    forget_messages(db, doc! { "chat": id }).await?;
    chats(db).delete_one(doc! { "_id": id }).await?;
    audit::note(db, reach, "chat-deleted", "").await;
    Ok(json!({ "ok": true }))
}

fn one_wrong(key: &str, message: &str) -> ApiError {
    let mut wrong = FieldErrors::new();
    wrong.insert(key.to_owned(), message.to_owned());
    ApiError::invalid(wrong)
}

// Asking

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub question: String,
    /// The chat to go on with; a new one without it.
    pub chat: Option<String>,
    /// `quick` or `thorough`; the organization's choice without it.
    pub depth: Option<String>,
    /// Only these sources; all the person has without them.
    #[serde(default)]
    pub portals: Vec<String>,
    /// Files this question is about, as text.
    #[serde(default)]
    pub files: Vec<FileInput>,
}

/// Work that was accepted and stored, to be done by [`work`].
pub struct Started {
    pub message: String,
    run: String,
    question: String,
    thorough: bool,
    portals: Vec<String>,
    history: Vec<Turn>,
    given: Given,
    channel: &'static str,
}

fn question_of(text: &str) -> ApiResult<String> {
    let q = text.trim();
    if (2..=2000).contains(&q.chars().count()) {
        Ok(q.to_owned())
    } else {
        Err(one_wrong("question", "Ask in 2 to 2000 characters."))
    }
}

fn depth_of(reach: &Reach, depth: Option<&str>) -> ApiResult<String> {
    let d = depth
        .filter(|d| !d.is_empty())
        .unwrap_or(&reach.settings.depth);
    if DEPTHS.contains(&d) {
        Ok(d.to_owned())
    } else {
        Err(one_wrong("depth", "Choose quick or thorough."))
    }
}

fn portals_of(reach: &Reach, portals: &[String]) -> ApiResult<Vec<String>> {
    if let Some(bad) = portals.iter().find(|p| !reach.portals.contains(p)) {
        return Err(one_wrong(
            "portals",
            &format!("{} is not a source you can use.", portal_name(bad)),
        ));
    }
    Ok(portals.to_vec())
}

/// The last three answers before `before` that the person may still see.
async fn history(db: &Database, reach: &Reach, chat: &str, before: i64) -> ApiResult<Vec<Turn>> {
    let rows: Vec<Document> = messages(db)
        .find(doc! { "chat": chat, "status": "answered", "askedAt": { "$lt": before } })
        .sort(doc! { "askedAt": -1 })
        .limit(3)
        .await?
        .try_collect()
        .await?;
    let mut turns: Vec<Turn> = views(db, reach, &rows)
        .await?
        .iter()
        .filter(|v| v["hidden"] == "")
        .map(|v| Turn {
            question: v["question"].as_str().unwrap_or_default().to_owned(),
            answer: v["claims"]
                .as_array()
                .map(|c| {
                    c.iter()
                        .filter_map(|x| x["text"].as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default(),
            docs: v["sources"]
                .as_array()
                .map(|s| {
                    s.iter()
                        .filter(|x| x["cited"] == true)
                        .filter_map(|x| x["id"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect();
    turns.reverse();
    Ok(turns)
}

async fn deadline(records: &Records, org: &str) -> ApiResult<i64> {
    let s = records.ai().settings(org).await?;
    Ok(now() + i64::try_from(s.timeout_seconds).unwrap_or(120) * 1000 + 30_000)
}

/// Stores a new question, in a new chat when none is named.
pub async fn start(
    records: &Records,
    reach: &Reach,
    ask: &Ask,
    channel: &'static str,
) -> ApiResult<Started> {
    let db = &records.db;
    let question = question_of(&ask.question)?;
    let depth = depth_of(reach, ask.depth.as_deref())?;
    let portals = portals_of(reach, &ask.portals)?;
    let given = files::checked(&ask.files)?;
    give_up_stuck(db, reach).await?;
    if let Some(id) = &ask.chat {
        chat_of(db, reach, id).await?;
        let filter = doc! { "chat": id };
        if messages(db).count_documents(filter).await? >= MAX_MESSAGES {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "This chat is full. Start a new one.",
            ));
        }
        if messages(db)
            .find_one(doc! { "chat": id, "status": THINKING })
            .await?
            .is_some()
        {
            return Err(busy());
        }
    }
    let expires = deadline(records, &reach.org).await?;
    settings::count_question(db, reach).await?;
    let at = now();
    let chat = if let Some(id) = &ask.chat {
        chats(db)
            .update_one(
                doc! { "_id": id },
                doc! { "$set": { "updatedAt": at, "archived": false } },
            )
            .await?;
        id.clone()
    } else {
        let id = new_id();
        chats(db)
            .insert_one(doc! {
                "_id": &id, "org": &reach.org, "person": &reach.email, "title": rules::title_of(&question, 80),
                "pinned": false, "archived": false, "createdAt": at, "updatedAt": at,
            })
            .await?;
        id
    };
    let kept = files::add(db, reach, given).await?;
    let now_given: Vec<String> = kept.iter().map(|f| text(f, "id").to_owned()).collect();
    let before = files_of(db, doc! { "chat": &chat, "askedAt": { "$lt": at } }).await?;
    let started = Started {
        message: new_id(),
        run: new_id(),
        thorough: depth == "thorough",
        history: history(db, reach, &chat, at).await?,
        given: Given {
            now: now_given.clone(),
            before,
        },
        portals,
        question,
        channel,
    };
    let stored = messages(db)
        .insert_one(doc! {
            "_id": &started.message, "org": &reach.org, "person": &reach.email, "chat": &chat,
            "question": &started.question, "depth": depth, "portals": &started.portals, "status": THINKING,
            "run": &started.run, "askedAt": at, "expiresAt": expires, "rating": "", "used": [],
            "files": kept,
        })
        .await;
    if let Err(e) = stored {
        files::forget(db, &now_given).await?;
        return Err(if is_duplicate(&e) { busy() } else { e.into() });
    }
    Ok(started)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Again {
    /// The changed question; the same one without it. Later messages of the chat are deleted when it changes.
    pub question: Option<String>,
    pub depth: Option<String>,
}

/// Asks a question again, changed or not.
pub async fn again(
    records: &Records,
    reach: &Reach,
    id: &str,
    input: &Again,
    channel: &'static str,
) -> ApiResult<Started> {
    let db = &records.db;
    give_up_stuck(db, reach).await?;
    let row = message_of(db, reach, id).await?;
    let question = match &input.question {
        Some(q) => question_of(q)?,
        None => text(&row, "question").to_owned(),
    };
    let depth = depth_of(
        reach,
        input.depth.as_deref().or_else(|| row.get_str("depth").ok()),
    )?;
    let asked: Vec<String> = row
        .get_array("portals")
        .map(|a| {
            a.iter()
                .filter_map(|b| b.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let portals = portals_of(reach, &asked)?;
    let (chat, at) = (
        text(&row, "chat").to_owned(),
        row.get_i64("askedAt").unwrap_or_default(),
    );
    if messages(db)
        .find_one(doc! { "chat": &chat, "status": THINKING })
        .await?
        .is_some()
    {
        return Err(busy());
    }
    let expires = deadline(records, &reach.org).await?;
    settings::count_question(db, reach).await?;
    let run = new_id();
    messages(db)
        .update_one(
            doc! { "_id": id },
            doc! {
                "$set": { "question": &question, "depth": &depth, "status": THINKING, "run": &run, "expiresAt": expires,
                    "rating": "", "used": [], "result": "{}" },
                "$unset": { "savedAt": "", "audit": "" },
            },
        )
        .await
        .map_err(|e| if is_duplicate(&e) { busy() } else { e.into() })?;
    if input.question.is_some() {
        forget_messages(db, doc! { "chat": &chat, "askedAt": { "$gt": at } }).await?;
    }
    chats(db)
        .update_one(
            doc! { "_id": &chat },
            doc! { "$set": { "updatedAt": now() } },
        )
        .await?;
    Ok(Started {
        message: id.to_owned(),
        run,
        thorough: depth == "thorough",
        history: history(db, reach, &chat, at).await?,
        given: Given {
            now: files::ids(&row),
            before: files_of(db, doc! { "chat": &chat, "askedAt": { "$lt": at } }).await?,
        },
        portals,
        question,
        channel,
    })
}

async fn tell(records: &Records, reach: &Reach, message: &str, chat: &str, status: &str) {
    records
        .live()
        .publish(
            &reach.org,
            "answer",
            json!({ "message": message, "chat": chat, "status": status }),
            Audience::people([reach.email.clone()]),
        )
        .await;
}

/// Finds the answer of a started question and stores it, unless the person stopped or changed it meanwhile.
pub async fn work(records: &Records, reach: &Reach, s: Started) -> ApiResult<()> {
    let began = std::time::Instant::now();
    let narrow = reach.only(&s.portals);
    let out = answer::run(
        records,
        &narrow,
        &s.question,
        s.thorough,
        &s.history,
        &s.given,
    )
    .await
    .unwrap_or_else(|e| {
        tracing::error!(error = %e.message, "answering a question failed");
        Outcome {
            status: "failed",
            error_kind: "failed",
            error: "Something went wrong. Ask again.".into(),
            ..Outcome::default()
        }
    });
    let seconds = (began.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    let db = &records.db;
    if out.status == "answered" || !out.model.is_empty() {
        settings::remember_ai(db, &reach.org, "ok", &out.model).await?;
    } else if out.status == "failed" {
        settings::remember_ai(db, &reach.org, out.error_kind, &out.error).await?;
    }
    let cited: HashSet<i64> = out
        .claims
        .iter()
        .filter_map(|c| c["refs"].as_array())
        .flatten()
        .filter_map(Value::as_i64)
        .collect();
    let used: Vec<Document> = (1_i64..)
        .zip(&out.sources)
        .map(|(n, h)| doc! { "id": &h.doc, "n": n, "keys": &h.keys, "cited": cited.contains(&n) })
        .collect();
    let result = json!({
        "claims": out.claims, "followUps": out.follow_ups, "dropped": out.dropped, "leftOut": out.left_out,
        "model": out.model, "tokens": out.tokens, "seconds": seconds, "errorKind": out.error_kind, "error": out.error,
    });
    let row = messages(db)
        .find_one_and_update(
            doc! { "_id": &s.message, "run": &s.run, "status": THINKING },
            doc! { "$set": { "status": out.status, "used": used, "result": result.to_string(), "finishedAt": now() } },
        )
        .return_document(ReturnDocument::After)
        .await?;
    let Some(row) = row else {
        return Ok(()); // stopped, changed or deleted
    };
    log(records, reach, &row, &out, seconds, s.channel).await;
    tell(records, reach, &s.message, text(&row, "chat"), out.status).await;
    Ok(())
}

/// What the audit says happened, without the question's words.
fn summary(out: &Outcome, portals: &[String]) -> String {
    let names: Vec<String> = portals.iter().map(|p| portal_name(p)).collect();
    match (out.status, out.error_kind) {
        ("answered", _) if names.is_empty() => "Answered from the files given".into(),
        ("answered", _) => format!("Answered from {}", names.join(", ")),
        ("no-match", _) => "No record answers it".into(),
        ("stopped", _) => "Stopped".into(),
        (_, "connect") => "No AI connection".into(),
        _ => "The AI did not answer".into(),
    }
}

/// One line in `questions` for owners and admins. Best effort: an answer is not lost because its line is.
async fn log(
    records: &Records,
    reach: &Reach,
    row: &Document,
    out: &Outcome,
    seconds: f64,
    channel: &str,
) {
    let mut portals: Vec<String> = out
        .sources
        .iter()
        .filter(|h| h.module != FILES)
        .map(|h| h.portal.clone())
        .collect();
    portals.sort();
    portals.dedup();
    let cited = used(row).iter().filter(|u| u.cited).count();
    let mut line = json!({
        "summary": summary(out, &portals), "person": reach.email, "status": out.status, "depth": text(row, "depth"),
        "channel": channel, "portals": portals, "passages": out.sources.len(), "cited": cited, "leftOut": out.left_out,
        "seconds": seconds, "tokens": out.tokens, "model": out.model, "error": out.error_kind,
    });
    line["askedAt"] = DateTime::from_millis(row.get_i64("askedAt").unwrap_or_default())
        .try_to_rfc3339_string()
        .map_or(Value::Null, Value::String);
    let values = line.as_object().cloned().unwrap_or_default();
    let what = summary(out, &portals);
    audit::note(&records.db, reach, "asked", &what).await;
    let made = records
        .create(
            &reach.org,
            QUESTIONS,
            &values,
            None,
            &Actor::person(&reach.email),
        )
        .await;
    let kept = match made {
        Ok(r) => {
            messages(&records.db)
                .update_one(
                    doc! { "_id": text(row, "_id") },
                    doc! { "$set": { "audit": r.id } },
                )
                .await
        }
        Err(e) => {
            tracing::warn!(error = %e.message, details = ?e.extra, "a question was not logged");
            return;
        }
    };
    if let Err(e) = kept {
        tracing::warn!(error = %e, "a question's log line was not linked");
    }
}

/// Stops waiting for an answer. What the AI still sends is thrown away.
pub async fn stop(records: &Records, reach: &Reach, id: &str) -> ApiResult<Value> {
    let db = &records.db;
    message_of(db, reach, id).await?;
    let row = messages(db)
        .find_one_and_update(
            doc! { "_id": id, "status": THINKING },
            doc! { "$set": { "status": "stopped", "finishedAt": now() } },
        )
        .return_document(ReturnDocument::After)
        .await?;
    if let Some(row) = row {
        let out = Outcome {
            status: "stopped",
            ..Outcome::default()
        };
        #[allow(clippy::cast_precision_loss)]
        let seconds = (now() - row.get_i64("askedAt").unwrap_or_else(|_| now())) as f64 / 1000.0;
        log(records, reach, &row, &out, seconds, "portal").await;
        tell(records, reach, id, text(&row, "chat"), "stopped").await;
    }
    one(db, reach, id).await
}

pub async fn keep(db: &Database, reach: &Reach, id: &str, save: bool) -> ApiResult<Value> {
    let row = message_of(db, reach, id).await?;
    if save && text(&row, "status") != "answered" {
        return Err(ApiError::bad_request("Only an answer can be saved."));
    }
    let change = if save {
        doc! { "$set": { "savedAt": now() } }
    } else {
        doc! { "$unset": { "savedAt": "" } }
    };
    messages(db).update_one(doc! { "_id": id }, change).await?;
    one(db, reach, id).await
}

pub const RATINGS: [&str; 3] = ["", "helpful", "not-helpful"];

/// Says whether an answer helped; "" takes it back.
pub async fn rate(records: &Records, reach: &Reach, id: &str, rating: &str) -> ApiResult<Value> {
    let db = &records.db;
    if !RATINGS.contains(&rating) {
        return Err(one_wrong("rating", "Choose helpful or not-helpful."));
    }
    let row = message_of(db, reach, id).await?;
    if text(&row, "status") != "answered" {
        return Err(ApiError::bad_request("Only an answer can be rated."));
    }
    messages(db)
        .update_one(doc! { "_id": id }, doc! { "$set": { "rating": rating } })
        .await?;
    if let Some(line) = records
        .get(&reach.org, QUESTIONS, text(&row, "audit"))
        .await?
    {
        let mut values: Map<String, Value> = line.values.clone();
        values.insert(
            "rating".into(),
            if rating.is_empty() {
                Value::Null
            } else {
                json!(rating)
            },
        );
        records
            .update(
                &reach.org,
                QUESTIONS,
                &line.id,
                &values,
                line.version,
                &Actor::person(&reach.email),
            )
            .await?;
    }
    one(db, reach, id).await
}

// The start screen

/// Questions to start with: the organization's own, or ones its sources can answer.
fn suggestions(reach: &Reach, counts: &HashMap<String, u64>) -> Vec<String> {
    if !reach.settings.suggestions.is_empty() {
        return reach.settings.suggestions.clone();
    }
    let ideas = [
        ("crm", "Which deals changed most recently?"),
        ("support", "What are customers complaining about lately?"),
        ("finance", "Which invoices are overdue?"),
        ("hr", "Who is on leave soon?"),
        ("ecomm", "Which orders still need attention?"),
        ("marketing", "Which campaigns are running now?"),
        ("tech", "Which incidents are open?"),
        ("legal", "Which contracts need a decision?"),
        ("website", "What did people ask through the website lately?"),
        ("employee", "Which expense claims are waiting?"),
        (INTEL, "What do our notes say about how we work?"),
    ];
    ideas
        .iter()
        .filter(|(id, _)| counts.get(*id).is_some_and(|n| *n > 0))
        .map(|(_, q)| (*q).to_owned())
        .take(4)
        .collect()
}

/// What the Ask page needs before the first question.
pub async fn home(s: &AppState, reach: &Reach) -> ApiResult<Value> {
    let db = &s.records.db;
    let counts = crate::sources::counts(db, reach).await?;
    let mut per: HashMap<String, u64> = HashMap::new();
    for c in &counts {
        *per.entry(c.portal.clone()).or_default() += c.records;
    }
    let sources: Vec<Value> = reach
        .portals
        .iter()
        .filter(|id| id.as_str() != OUTSIDE || per.contains_key(id.as_str()))
        .map(|id| json!({ "id": id, "name": portal_name(id), "records": per.get(id).copied().unwrap_or(0) }))
        .collect();
    let set = &reach.settings;
    let mut ai = settings::ai_state(db, &reach.org).await?;
    if !s.records.events {
        ai["state"] = json!("offline");
    }
    Ok(json!({
        "assistantName": set.assistant_name, "depth": set.depth, "suggestions": suggestions(reach, &per),
        "ai": ai, "integrationsUrl": s.cfg.app_url("integrations"), "sources": sources,
        "records": per.values().sum::<u64>(), "manager": reach.manager,
        "mayPublish": crate::notes::may_publish(reach), "mayAsk": reach.manager || set.members_ask, "leftToday": settings::left_today(db, reach).await?,
    }))
}

// Routes

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/intel/home", get(home_route))
        .route("/o/{org}/intel/chats", get(list_route))
        .route(
            "/o/{org}/intel/chats/{id}",
            get(open_route).put(change_route).delete(delete_route),
        )
        .route("/o/{org}/intel/ask", post(ask_route))
        .route("/o/{org}/intel/messages/{id}", put(again_route))
        .route("/o/{org}/intel/messages/{id}/stop", post(stop_route))
        .route("/o/{org}/intel/messages/{id}/save", post(save_route))
        .route("/o/{org}/intel/messages/{id}/rate", post(rate_route))
        .route("/o/{org}/intel/saved", get(saved_route))
}

type At = Path<(String, String)>;

async fn home_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(home(&s, &reach).await?))
}

#[derive(Debug, Default, Deserialize)]
struct ListParams {
    #[serde(default)]
    q: String,
    #[serde(default)]
    archived: bool,
}

async fn list_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<ListParams>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(list(&s.records.db, &reach, &p.q, p.archived).await?))
}

async fn open_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(open(&s.records.db, &reach, &id).await?))
}

async fn change_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(body): Json<ChatEdit>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(change(&s.records.db, &reach, &id, &body).await?))
}

async fn delete_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(delete(&s.records.db, &reach, &id).await?))
}

/// Works on a started question in the background; the page hears `intel.answer` when it is done.
async fn begin(s: &AppState, reach: Reach, started: Started) -> ApiResult<Json<Value>> {
    let message = one(&s.records.db, &reach, &started.message).await?;
    let records = s.records.clone();
    tokio::spawn(async move {
        if let Err(e) = work(&records, &reach, started).await {
            tracing::error!(error = %e.message, "storing an answer failed");
        }
    });
    Ok(Json(message))
}

async fn ask_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Ask>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    let started = start(&s.records, &reach, &body, "portal").await?;
    begin(&s, reach, started).await
}

async fn again_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(body): Json<Again>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    let started = again(&s.records, &reach, &id, &body, "portal").await?;
    begin(&s, reach, started).await
}

async fn stop_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(stop(&s.records, &reach, &id).await?))
}

#[derive(Debug, Deserialize)]
struct SaveBody {
    saved: bool,
}

async fn save_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(body): Json<SaveBody>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(keep(&s.records.db, &reach, &id, body.saved).await?))
}

#[derive(Debug, Deserialize)]
struct RateBody {
    rating: String,
}

async fn rate_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(body): Json<RateBody>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(rate(&s.records, &reach, &id, &body.rating).await?))
}

#[derive(Debug, Default, Deserialize)]
struct SavedParams {
    #[serde(default)]
    q: String,
}

async fn saved_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<SavedParams>,
) -> ApiResult<Json<Value>> {
    let reach = viewer(&s, &headers, &org).await?;
    Ok(Json(saved(&s.records.db, &reach, &p.q).await?))
}
