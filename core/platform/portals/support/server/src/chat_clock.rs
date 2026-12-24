//! What happens to a live chat by itself, as Settings asks for it: AI answers a visitor whom nobody of the team answered
//! in time, once, and a chat in which nobody writes any more is closed. Only the chats of visitors, never one an agent
//! wrote down.

use crate::SYSTEM;
use crate::routes::{close_with, live, messages_of, obj, post_message, save, settings};
use crate::rules::{DAY_MS, Settings, flag, iso, now_ms, parse_ms, text};
use crate::visitor_chat;
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::json;
use std::collections::HashMap;

pub const SCHEDULE: &str = "support.chat-clock";
/// The shortest time Settings takes; a younger chat needs no look.
const SHORTEST_MS: i64 = 30_000;
/// A chat quiet for longer than any time Settings takes is left alone.
const LONGEST_MS: i64 = 2 * DAY_MS;
/// Chats looked at in one run, the latest first.
const MOST: i64 = 500;
const STEPS_IN: &str =
    "Nobody of our team could answer yet, so an AI assistant helps you meanwhile.";

/// When a chat closes by itself: so many minutes after its last message, unless the visitor waits for an answer.
pub fn closes_at(chat: &RecordView, s: &Settings) -> Option<String> {
    let open = text(&chat.values, "status").as_deref() == Some("active")
        || flag(&chat.values, "withAi") == Some(true);
    let last = text(&chat.values, "lastMessageAt").and_then(|t| parse_ms(&t))?;
    (open && s.chat_idle > 0).then(|| iso(last + s.chat_idle * 60_000))
}

async fn one(records: &Records, chat: &RecordView, org: &str, s: &Settings) -> ApiResult<()> {
    let v = &chat.values;
    let last = text(v, "lastMessageAt").and_then(|t| parse_ms(&t));
    let quiet = now_ms() - last.unwrap_or_else(now_ms);
    let untouched = text(v, "status").as_deref() == Some("waiting")
        && flag(v, "withAi") != Some(true)
        && flag(v, "aiDone") != Some(true);
    let late = untouched && s.chat_ai_after > 0 && quiet >= s.chat_ai_after * 1000;
    let idle = s.chat_idle > 0 && quiet >= s.chat_idle * 60_000;
    if (!late && !idle) || !visitor_chat::is_public(records, org, &chat.id).await? {
        return Ok(());
    }
    let messages = messages_of(records, org, &chat.id).await?;
    let asks = visitor_chat::visitor_waits(&messages);
    if asks {
        if !late {
            return Ok(());
        }
        // Read again: somebody may have picked it up while we looked.
        let chat = live(records, org, "chats", &chat.id).await?;
        if text(&chat.values, "status").as_deref() != Some("waiting") {
            return Ok(());
        }
        post_message(
            records,
            org,
            &chat.id,
            "System",
            "system",
            STEPS_IN,
            &[],
            SYSTEM,
        )
        .await?;
        let set = obj(json!({ "withAi": true }));
        save(records, org, "chats", &chat, set, SYSTEM).await?;
    } else if idle {
        let line = format!(
            "This chat closed by itself: nobody wrote for {} minutes.",
            s.chat_idle
        );
        close_with(records, org, &chat.id, &line, SYSTEM).await?;
    }
    Ok(())
}

/// One look at the open chats that were quiet for a while. A chat that fails does not keep the others waiting.
pub async fn sweep(records: &Records) -> Result<(), String> {
    let wrong = |e: portal_engine::error::ApiError| e.message;
    let before = iso(now_ms() - SHORTEST_MS);
    let mut cursor = records
        .coll("chats")
        .find(doc! {
            "deletedAt": Bson::Null, "values.status": { "$in": ["waiting", "active"] },
            "values.lastMessageAt": { "$gte": iso(now_ms() - LONGEST_MS), "$lt": before },
        })
        .sort(doc! { "values.lastMessageAt": -1 })
        .limit(MOST)
        .await
        .map_err(|e| e.to_string())?;
    let mut known: HashMap<String, Settings> = HashMap::new();
    let mut errors = Vec::new();
    while cursor.advance().await.map_err(|e| e.to_string())? {
        let row = cursor.deserialize_current().map_err(|e| e.to_string())?;
        let org = row.get_str("orgId").unwrap_or_default().to_owned();
        if !known.contains_key(&org) {
            let s = settings(records, &org).await.map_err(wrong)?;
            known.insert(org.clone(), s);
        }
        let chat = RecordView::from_doc(&row);
        if let Err(e) = one(records, &chat, &org, &known[&org]).await {
            errors.push(format!("{org} {}: {}", chat.id, e.message));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Emails the closed chat to its visitor, when Settings asks for it and they gave an address.
pub async fn send_transcript(
    records: &Records,
    org: &str,
    chat: &RecordView,
    by: &str,
) -> ApiResult<()> {
    let to = text(&chat.values, "email").unwrap_or_default();
    let wanted = settings(records, org).await?.chat_transcript;
    if !wanted
        || !portal_engine::values::is_email(&to)
        || !visitor_chat::is_public(records, org, &chat.id).await?
    {
        return Ok(());
    }
    let about = crate::transcripts::About::Chat;
    crate::transcripts::send(records, org, about, &chat.id, &to, by).await?;
    Ok(())
}

/// `raw` when it is 0 (never) or within `range`, else a refusal under `key`.
pub fn or_never(
    errors: &mut portal_engine::values::FieldErrors,
    key: &str,
    raw: Option<f64>,
    (lo, hi): (i64, i64),
    current: i64,
) -> i64 {
    match raw {
        None => current,
        Some(0.0) => 0,
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        Some(n) if n.fract() == 0.0 && n >= lo as f64 && n <= hi as f64 => n as i64,
        Some(_) => {
            let why = format!("Use 0 for never, or a whole number from {lo} to {hi}");
            errors.insert(key.into(), why);
            current
        }
    }
}
