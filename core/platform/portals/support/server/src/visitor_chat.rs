//! Live chat from the customer's side (under /api/public/o/<org>/support/chats, no sign-in, any origin): the help page's
//! Chat tab and the widget on the organization's own site use it, while Settings offers it.
//!
//! Starting a chat answers a key, once. The visitor's browser keeps it and sends it in the body of every later call,
//! never in an address, so it is in no log; here only its SHA-256 is kept, in `_chat_visitors`, with when the visitor
//! was last there and who is typing. Those change every few seconds, so they are not values of the chat.
//!
//! With "AI answers chats first" on, an assistant answers from the published FAQs and articles until it cannot help or
//! the visitor asks for a person. Outside the opening hours it answers first in any case (`hours.rs`). Then, and only then, the team is alerted. A person who answers takes over for good.

use crate::ask;
use crate::chat_clock;
use crate::chat_desk;
use crate::help::{self, Form, VISITOR, thanks};
use crate::hours;
use crate::routes::{
    self, ChatInput, ReplyInput, alert, chat_answer, close_with, field_error, live, messages_of,
    obj, open_chat, person, picked_up, post_message, refuse, save, send_chat,
};
use crate::rules::{self, Settings, iso, now_ms, number, parse_ms, text};
use crate::uploads::{self, Purpose};
use crate::visitor_live;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{post, put};
use axum::{Json, Router};
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::{IndexOptions, ReturnDocument};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::live::Audience;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::{FieldErrors, is_email};
use serde::Deserialize;
use serde_json::{Value, json};

/// One row per public chat: `_id` is the chat's id.
const VISITORS: &str = "_chat_visitors";
/// A chat page asks every few seconds.
const CHAT: Limit = Limit::per_minute(120, 12_000);
/// How long a key opens its chat.
const VALID_MS: i64 = 30 * 86_400_000;
/// "Typing" lasts this long after the last key press.
const TYPING_MS: i64 = 8_000;
const ONLINE_MS: i64 = 20_000;
/// An answer that takes longer than this was lost.
const ANSWERING_MS: i64 = 120_000;
const LONGEST: usize = 2000;
/// Files of one message, and of one chat, that a visitor may send.
const FILES_EACH: usize = 5;
const MOST_FILES: usize = 20;
/// Files a visitor opens.
const OPENING: Limit = Limit::per_minute(60, 3_000);
const HANDOVER: &str = "A person from our team will answer you here.";
/// The same outside the opening hours.
const AWAY: &str = "Our team is away right now and will answer you here when it is back.";

pub async fn init(records: &Records) -> Result<(), String> {
    let by_key = IndexModel::builder()
        .keys(doc! { "tokenHash": 1 })
        .options(IndexOptions::builder().unique(true).build())
        .build();
    records
        .db
        .collection::<Document>(VISITORS)
        .create_index(by_key)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn visitors(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(VISITORS)
}

fn within(d: &Document, key: &str, ms: i64) -> bool {
    d.get_datetime(key)
        .is_ok_and(|t| now_ms() - t.timestamp_millis() < ms)
}

/// Whether the visitor of a public chat is there and typing; null for a chat an agent logged.
pub async fn presence(records: &Records, org: &str, chat: &str) -> ApiResult<Value> {
    let row = visitors(records)
        .find_one(doc! { "_id": chat, "orgId": org })
        .await?;
    Ok(row.map_or(Value::Null, |d| {
        json!({ "online": within(&d, "seenAt", ONLINE_MS), "typing": within(&d, "typingAt", TYPING_MS) })
    }))
}

async fn push_typing(records: &Records, org: &str, chat: &str, typing: bool) {
    let data = json!({ "chat": chat, "typing": typing });
    records
        .live()
        .publish(org, "chat-typing", data, Audience::everyone())
        .await;
}

// ---------- what the visitor sees ----------

/// A line of ours without the address of the colleague in it.
fn notice(body: &str, agent: &str) -> String {
    if body.starts_with("Support executive ") {
        format!("{agent} joined the chat.")
    } else if body.starts_with("Chat closed by ") {
        "This chat is closed.".into()
    } else if body.starts_with("Chat re-opened by ") {
        "This chat is open again.".into()
    } else {
        body.to_owned()
    }
}

/// The files of a message as the visitor sees them. They open through `chats/file`, with the chat's key.
fn attached(m: &RecordView) -> Vec<Value> {
    let list = m.values.get("attachments").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .map(|f| json!({ "id": f["id"], "name": f["name"], "mime": f["mime"], "size": f["size"] }))
        .collect()
}

async fn for_visitor(
    records: &Records,
    org: &str,
    chat: &RecordView,
    row: &Document,
    s: &Settings,
) -> ApiResult<Value> {
    let v = &chat.values;
    let agent = match text(v, "agent").filter(|_| picked_up(chat)) {
        Some(email) => Some(help::public_name(records, &email).await?),
        None => None,
    };
    let name = agent.clone().unwrap_or_else(|| help::TEAM.into());
    let mut messages = Vec::new();
    for m in messages_of(records, org, &chat.id).await? {
        let body = text(&m.values, "body").unwrap_or_default();
        let (who, author, body) = match text(&m.values, "role").as_deref() {
            Some("visitor") => ("you", None, body),
            Some("agent") => {
                let email = text(&m.values, "authorEmail").unwrap_or_default();
                (
                    "team",
                    Some(help::public_name(records, &email).await?),
                    body,
                )
            }
            Some("ai") => ("ai", text(&m.values, "author"), body),
            _ => ("notice", None, notice(&body, &name)),
        };
        messages.push(
            json!({ "id": m.id, "who": who, "name": author, "body": body, "files": rules::files_of(&m.values), "attached": attached(&m), "at": m.created_at }),
        );
    }
    let status = text(v, "status").unwrap_or_default();
    let closed = text(v, "closedAt").and_then(|c| parse_ms(&c));
    Ok(json!({
        "chatNo": text(v, "chatNo"), "status": status, "agent": agent, "withAi": rules::flag(v, "withAi") == Some(true),
        "typing": within(row, "agentTypingAt", TYPING_MS), "readAt": text(v, "agentReadAt"), "rating": number(v, "rating"),
        "mayReply": status != "closed" || !rules::reopen_expired(closed, now_ms(), s.reopen_days, s.utc_offset_minutes),
        "welcome": s.chat_welcome, "away": hours::away(records, s).await?, "closesAt": chat_clock::closes_at(chat, s), "messages": messages,
    }))
}

/// The row of a key that still opens its chat.
fn by_key(org: &str, key: &str) -> Document {
    doc! {
        "tokenHash": token_hash(key), "orgId": org,
        "createdAt": { "$gt": DateTime::from_millis(now_ms() - VALID_MS) },
    }
}

/// Whether a key still opens a chat, without counting the visitor as there.
pub async fn is_open(records: &Records, org: &str, key: &str) -> ApiResult<bool> {
    Ok(visitors(records)
        .find_one(by_key(org, key))
        .await?
        .is_some())
}

/// The chat a key opens, its visitor row and the settings.
pub async fn opened(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    key: &str,
) -> ApiResult<(RecordView, Document, Settings)> {
    let s = help::offered(state, headers, org, "chat", "help-chat", CHAT).await?;
    let missing = || ApiError::not_found("This chat is not here any more.");
    let records = &state.records;
    let row = visitors(records)
        .find_one_and_update(
            by_key(org, key),
            doc! { "$set": { "seenAt": DateTime::now() } },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(missing)?;
    let chat = live(
        records,
        org,
        "chats",
        row.get_str("_id").unwrap_or_default(),
    )
    .await
    .map_err(|_| missing())?;
    Ok((chat, row, s))
}

fn writer(chat: &RecordView) -> String {
    text(&chat.values, "email").unwrap_or_else(|| VISITOR.into())
}

// ---------- the visitor's calls ----------

async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<Form<ChatInput>>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let s = help::offered(&state, &headers, &org, "chat", "help-form", help::FORMS).await?;
    if !form.website.trim().is_empty() {
        return Ok(thanks("Thanks! We will answer you here.", None));
    }
    let input = form.input;
    short(&input.message)?;
    let by = help::sender(&input.email)?;
    let records = &state.records;
    // Outside the opening hours AI answers, also when people usually answer first.
    let with_ai = s.chat_ai || hours::away(records, &s).await?.is_some();
    let chat = open_chat(records, &org, &input, with_ai, &by).await?;
    let key = portal_engine::seal::token(32);
    let now = DateTime::now();
    let row = doc! {
        "_id": &chat.id, "orgId": &org, "tokenHash": token_hash(&key), "createdAt": now, "seenAt": now,
    };
    visitors(records).insert_one(&row).await?;
    let mut out = for_visitor(records, &org, &chat, &row, &s).await?;
    out["key"] = json!(key);
    Ok((StatusCode::CREATED, Json(out)))
}

fn short(message: &str) -> ApiResult<()> {
    if message.chars().count() > LONGEST {
        return Err(field_error("message", "Use at most 2000 characters"));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyInput {
    pub key: String,
    #[serde(default)]
    typing: Option<bool>,
    #[serde(default)]
    message: String,
    /// The keys of the files that go with the message (`uploads.rs`).
    #[serde(default)]
    files: Vec<String>,
    /// The file of this chat the visitor opens.
    #[serde(default)]
    file: String,
    #[serde(default)]
    rating: f64,
    #[serde(default)]
    comment: String,
}

/// How the chat stands. Asking is what makes the visitor "online" and their unread messages "read".
async fn look(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Json<Value>> {
    let (mut chat, row, s) = opened(&state, &headers, &org, &input.key).await?;
    let records = &state.records;
    if let Some(typing) = input.typing {
        let was = within(&row, "typingAt", TYPING_MS);
        let set = if typing {
            doc! { "$set": { "typingAt": DateTime::now() } }
        } else {
            doc! { "$unset": { "typingAt": "" } }
        };
        visitors(records)
            .update_one(doc! { "_id": &chat.id }, set)
            .await?;
        if was != typing {
            push_typing(records, &org, &chat.id, typing).await;
        }
    }
    let seen = text(&chat.values, "visitorReadAt").and_then(|t| parse_ms(&t));
    let fresh = messages_of(records, &org, &chat.id)
        .await?
        .iter()
        .filter(|m| text(&m.values, "role").as_deref() == Some("agent"))
        .filter_map(|m| parse_ms(&m.created_at))
        .any(|at| seen.is_none_or(|s| s < at));
    if fresh {
        let set = obj(json!({ "visitorReadAt": iso(now_ms()) }));
        let by = writer(&chat);
        // An agent who writes at the same moment wins; the next look notes the reading.
        chat = save(records, &org, "chats", &chat, set, &by)
            .await
            .unwrap_or(chat);
    }
    Ok(Json(for_visitor(records, &org, &chat, &row, &s).await?))
}

async fn say(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Json<Value>> {
    let (chat, row, s) = opened(&state, &headers, &org, &input.key).await?;
    short(&input.message)?;
    let records = &state.records;
    if !input.files.is_empty() {
        let sent: usize = messages_of(records, &org, &chat.id)
            .await?
            .iter()
            .filter(|m| text(&m.values, "role").as_deref() == Some("visitor"))
            .map(|m| rules::files_of(&m.values))
            .sum();
        if sent + input.files.len() > MOST_FILES {
            return Err(field_error(
                "files",
                format!("One chat takes at most {MOST_FILES} files."),
            ));
        }
    }
    let attachments =
        uploads::claim(records, &org, Purpose::Chat, &input.files, FILES_EACH).await?;
    let reply = ReplyInput {
        body: input.message,
        role: Some("visitor".into()),
        attachments,
        ..ReplyInput::default()
    };
    let chat = send_chat(records, &org, &chat.id, &reply, &writer(&chat)).await?;
    if within(&row, "typingAt", TYPING_MS) {
        visitors(records)
            .update_one(
                doc! { "_id": &chat.id },
                doc! { "$unset": { "typingAt": "" } },
            )
            .await?;
        push_typing(records, &org, &chat.id, false).await;
    }
    Ok(Json(for_visitor(records, &org, &chat, &row, &s).await?))
}

/// One file of the chat, for its visitor: only a file that is in a message of this very chat.
async fn file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Response> {
    help::allowed(&state, &headers, &org, "help-chat-file", OPENING).await?;
    let (chat, _, _) = opened(&state, &headers, &org, &input.key).await?;
    let records = &state.records;
    let missing = || ApiError::not_found("This file is not here any more.");
    let messages = messages_of(records, &org, &chat.id).await?;
    let in_it = messages
        .iter()
        .flat_map(attached)
        .any(|f| f["id"].as_str().is_some_and(|id| id == input.file));
    if !in_it {
        return Err(missing());
    }
    let (meta, bytes) = files::bytes(&records.db, &org, &input.file)
        .await?
        .ok_or_else(missing)?;
    Ok(files::made(&meta.name, &meta.mime, bytes))
}

/// Gives the chat to the team: the visitor reads that a person will answer, and the alert rules hear of it.
async fn hand_over(
    records: &Records,
    org: &str,
    chat: &RecordView,
    by: &str,
) -> ApiResult<RecordView> {
    if rules::flag(&chat.values, "withAi") != Some(true) {
        return Ok(chat.clone());
    }
    let away = hours::away(records, &routes::settings(records, org).await?).await?;
    // AI does not take the same chat twice (`chat_clock.rs`).
    let set = obj(json!({ "withAi": false, "aiDone": true }));
    let saved = save(records, org, "chats", chat, set, by).await?;
    post_message(
        records,
        org,
        &chat.id,
        "System",
        "system",
        if away.is_some() { AWAY } else { HANDOVER },
        &[],
        by,
    )
    .await?;
    let v = &saved.values;
    let title = format!(
        "{} {}",
        text(v, "chatNo").unwrap_or_default(),
        text(v, "visitor").unwrap_or_default()
    );
    let last = text(v, "lastMessage").unwrap_or_default();
    alert(records, org, "chat-started", &title, &last, ("", ""), by).await?;
    chat_desk::give(records, org, saved, by).await
}

async fn ask_person(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Json<Value>> {
    let (chat, row, s) = opened(&state, &headers, &org, &input.key).await?;
    let chat = hand_over(&state.records, &org, &chat, &writer(&chat)).await?;
    Ok(Json(
        for_visitor(&state.records, &org, &chat, &row, &s).await?,
    ))
}

/// The assistant answers the visitor's last message. The page asks for it after a message while AI has the chat; the
/// message itself is already kept, so nothing is lost when the assistant is slow or down.
async fn assistant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Json<Value>> {
    let (chat, row, s) = opened(&state, &headers, &org, &input.key).await?;
    let records = &state.records;
    // One answer at a time, also when the page asks twice.
    let lost = DateTime::from_millis(now_ms() - ANSWERING_MS);
    let turn = visitors(records)
        .find_one_and_update(
            doc! { "_id": &chat.id, "$or": [{ "answeringAt": null }, { "answeringAt": { "$lt": lost } }] },
            doc! { "$set": { "answeringAt": DateTime::now() } },
        )
        .await?;
    let chat = if turn.is_some() {
        let done = answer(records, &org, &chat).await;
        visitors(records)
            .update_one(
                doc! { "_id": &chat.id },
                doc! { "$unset": { "answeringAt": "" } },
            )
            .await?;
        done?
    } else {
        chat
    };
    Ok(Json(for_visitor(records, &org, &chat, &row, &s).await?))
}

/// Whether the visitor wrote last; our own notices do not count as an answer.
pub fn visitor_waits(messages: &[RecordView]) -> bool {
    let role = |m: &RecordView| text(&m.values, "role").unwrap_or_default();
    let said = messages.iter().rev().map(role).find(|r| r != "system");
    said.as_deref() == Some("visitor")
}

/// Whether a visitor has the key of this chat; one an agent wrote down has none.
pub async fn is_public(records: &Records, org: &str, chat: &str) -> ApiResult<bool> {
    let mine = doc! { "_id": chat, "orgId": org };
    Ok(visitors(records).find_one(mine).await?.is_some())
}

async fn answer(records: &Records, org: &str, chat: &RecordView) -> ApiResult<RecordView> {
    let by = writer(chat);
    let messages = messages_of(records, org, &chat.id).await?;
    let closed = text(&chat.values, "status").as_deref() == Some("closed");
    if rules::flag(&chat.values, "withAi") != Some(true) || closed || !visitor_waits(&messages) {
        return Ok(chat.clone());
    }
    let made = ask::answer_chat(records, org, &messages, &by).await;
    // While it was thinking, a colleague may have taken the chat or the visitor may have asked for a person.
    let chat = live(records, org, "chats", &chat.id).await?;
    if rules::flag(&chat.values, "withAi") != Some(true) {
        return Ok(chat);
    }
    let Ok(made) = made else {
        return hand_over(records, org, &chat, &by).await;
    };
    let mut chat = chat;
    if !made.reply.is_empty() {
        post_message(
            records,
            org,
            &chat.id,
            ask::ASSISTANT,
            "ai",
            &made.reply,
            &[],
            &by,
        )
        .await?;
        let set = obj(
            json!({ "lastMessage": rules::preview_of(&made.reply), "lastMessageAt": iso(now_ms()) }),
        );
        chat = save(records, org, "chats", &chat, set, &by).await?;
    }
    if made.handoff {
        return hand_over(records, org, &chat, &by).await;
    }
    Ok(chat)
}

async fn leave(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Json<Value>> {
    let (chat, row, s) = opened(&state, &headers, &org, &input.key).await?;
    let line = "The visitor closed this chat.";
    let chat = close_with(&state.records, &org, &chat.id, line, &writer(&chat)).await?;
    Ok(Json(
        for_visitor(&state.records, &org, &chat, &row, &s).await?,
    ))
}

/// 1 to 5 for a closed chat, once; 2 or less raises the low-rating alert.
async fn rate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Json<Value>> {
    let (chat, row, s) = opened(&state, &headers, &org, &input.key).await?;
    let v = &chat.values;
    if text(v, "status").as_deref() != Some("closed") {
        return Err(refuse("Close the chat before rating it."));
    }
    let rating = rules::check_feedback("closed", number(v, "rating"), input.rating)
        .map_err(|m| field_error("rating", m))?;
    let comment: String = input.comment.trim().chars().take(1000).collect();
    let by = writer(&chat);
    let records = &state.records;
    let set = obj(json!({ "rating": rating, "feedback": comment }));
    let chat = save(records, &org, "chats", &chat, set, &by).await?;
    if rating <= 2 {
        let no = text(&chat.values, "chatNo").unwrap_or_default();
        let title = format!("{no} rated {rating}/5");
        alert(records, &org, "low-rating", &title, &comment, ("", ""), &by).await?;
    }
    Ok(Json(for_visitor(records, &org, &chat, &row, &s).await?))
}

pub fn public_router() -> Router<AppState> {
    let at = |step: &str| format!("/public/o/{{org}}/support/chats{step}");
    Router::new()
        .route(&at(""), post(start))
        .route(&at("/look"), post(look))
        .route(&at("/live"), post(visitor_live::listen))
        .route(&at("/messages"), post(say))
        .route(&at("/file"), post(file))
        .route(&at("/assistant"), post(assistant))
        .route(&at("/person"), post(ask_person))
        .route(&at("/close"), post(leave))
        .route(&at("/rating"), post(rate))
}

// ---------- the agent's side ----------

/// Shows the visitor that an agent is typing.
async fn agent_typing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    person(&state, &headers, &org).await?;
    visitors(&state.records)
        .update_one(
            doc! { "_id": &id, "orgId": &org },
            doc! { "$set": { "agentTypingAt": DateTime::now() } },
        )
        .await?;
    // For the visitor's open page alone: no colleague is in the audience.
    let data = json!({ "chat": id });
    state
        .records
        .live()
        .publish(&org, visitor_live::TYPING, data, Audience::default())
        .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct VisitorInput {
    pub visitor: String,
    pub email: String,
    pub phone: String,
}

/// Writes down who the visitor is, as the agent learned it in the chat. With an address or a number the chat joins
/// that customer's history, and a ticket from it reaches them.
pub async fn name_visitor(
    records: &Records,
    org: &str,
    id: &str,
    input: &VisitorInput,
    by: &str,
) -> ApiResult<RecordView> {
    let mut e = FieldErrors::new();
    let (name, email) = (input.visitor.trim(), input.email.trim().to_lowercase());
    if name.is_empty() {
        e.insert("visitor".into(), "Enter the visitor's name".into());
    } else if name.chars().count() > 120 {
        e.insert("visitor".into(), "Use at most 120 characters".into());
    }
    if !email.is_empty() && !is_email(&email) {
        e.insert("email".into(), "Enter a valid email".into());
    }
    routes::check(e)?;
    let chat = live(records, org, "chats", id).await?;
    let or_none = |s: &str| {
        if s.is_empty() { Value::Null } else { json!(s) }
    };
    let set = obj(
        json!({ "visitor": name, "email": or_none(&email), "phone": or_none(input.phone.trim()) }),
    );
    save(records, org, "chats", &chat, set, by).await
}

/// CRM tells people apart by at least this many digits of a number.
const PHONE_DIGITS: usize = 8;

/// Passes the visitor to CRM as a customer, once: CRM hears `customerAt` on the chat and adds the contact it does not
/// have yet.
pub async fn keep_customer(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let chat = live(records, org, "chats", id).await?;
    if text(&chat.values, "customerAt").is_some() {
        return Ok(chat);
    }
    let phone = text(&chat.values, "phone").unwrap_or_default();
    let digits = phone.chars().filter(char::is_ascii_digit).count();
    if text(&chat.values, "email").is_none() && digits < PHONE_DIGITS {
        return Err(refuse("Write down the visitor's email or phone first."));
    }
    let set = obj(json!({ "customerAt": iso(now_ms()) }));
    save(records, org, "chats", &chat, set, by).await
}

async fn customer_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let chat = keep_customer(&state.records, &org, &id, &email).await?;
    Ok(Json(chat_answer(&state.records, &org, chat).await?))
}

async fn visitor_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<VisitorInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let chat = name_visitor(&state.records, &org, &id, &input, &email).await?;
    Ok(Json(chat_answer(&state.records, &org, chat).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/support/chats/{id}/typing", post(agent_typing))
        .route("/o/{org}/support/chats/{id}/visitor", put(visitor_route))
        .route("/o/{org}/support/chats/{id}/customer", post(customer_route))
}

#[cfg(test)]
mod tests {
    use super::notice;

    #[test]
    fn a_visitor_never_reads_a_colleagues_address() {
        for (body, want) in [
            (
                "Support executive a@acme.com will be assisting you now.",
                "Ravi joined the chat.",
            ),
            ("Chat closed by a@acme.com.", "This chat is closed."),
            (
                "Chat re-opened by a@acme.com. Reason: x",
                "This chat is open again.",
            ),
            (super::HANDOVER, super::HANDOVER),
        ] {
            assert_eq!(notice(body, "Ravi"), want);
        }
    }
}
