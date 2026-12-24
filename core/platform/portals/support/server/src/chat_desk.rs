//! Who gets a new chat: Settings names the colleagues who take chats. One with a Support page open goes first, then the
//! one with the fewest open chats, then the one who was given a chat longest ago. The chat keeps waiting until they (or
//! anyone else) pick it up, and the visitor is told a name only then.
//!
//! An open Support page says so about once a minute; that is kept in `_chat_agents`, not in a record.

use crate::hours;
use crate::routes::{obj, person, queue, save, settings};
use crate::rules::{Settings, now_ms, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::FieldErrors;
use serde_json::{Value, json};
use std::collections::HashMap;

const AGENTS: &str = "_chat_agents";
/// A page says it is open every minute; two and a half without news is gone.
const ONLINE_MS: i64 = 150_000;
/// Colleagues who may take chats.
const MOST: usize = 20;

fn agents(records: &Records) -> Collection<Document> {
    records.db.collection(AGENTS)
}

fn row_of(org: &str, email: &str) -> String {
    format!("{org}|{}", email.to_lowercase())
}

async fn note(records: &Records, org: &str, email: &str, key: &str) -> ApiResult<()> {
    agents(records)
        .update_one(
            doc! { "_id": row_of(org, email) },
            doc! { "$set": { "orgId": org, "email": email.to_lowercase(), key: DateTime::now() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

fn takes(s: &Settings, email: &str) -> bool {
    s.chat_agents.iter().any(|a| a.eq_ignore_ascii_case(email))
}

/// The list as Settings may keep it: real colleagues, each once. Those who were on it before may stay.
pub async fn check_agents(
    records: &Records,
    org: &str,
    before: &[String],
    next: &[String],
) -> ApiResult<()> {
    let refuse = |why: String| {
        let mut e = FieldErrors::new();
        e.insert("chatAgents".into(), why);
        Err(ApiError::invalid(e))
    };
    if next.len() > MOST {
        return refuse(format!("Choose at most {MOST} colleagues"));
    }
    for email in next.iter().filter(|e| !before.contains(e)) {
        if !records.staff().is_staff(org, email).await? {
            return refuse(format!("{email} cannot open Support"));
        }
    }
    Ok(())
}

/// The colleague a new chat goes to, and whether they have a page open.
async fn freest(records: &Records, org: &str, s: &Settings) -> ApiResult<Option<(String, bool)>> {
    let listed = &s.chat_agents;
    if listed.is_empty() {
        return Ok(None);
    }
    let staff = records.staff().search(org, None, listed, MOST).await?;
    let rows: Vec<Document> = agents(records)
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    let known: HashMap<&str, &Document> = rows
        .iter()
        .filter_map(|r| Some((r.get_str("email").ok()?, r)))
        .collect();
    let mut choices = Vec::new();
    for one in staff {
        let email = one.email.to_lowercase();
        let at = |key: &str| {
            let row = known.get(email.as_str());
            row.and_then(|r| r.get_datetime(key).ok())
                .map_or(0, |d| d.timestamp_millis())
        };
        let online = now_ms() - at("seenAt") < ONLINE_MS;
        let given = at("givenAt");
        let open = records
            .coll("chats")
            .count_documents(doc! {
                "orgId": org, "deletedAt": Bson::Null, "values.agent": &email,
                "values.status": { "$in": ["waiting", "active"] },
            })
            .await?;
        choices.push((!online, open, given, email));
    }
    let first = choices.into_iter().min();
    Ok(first.map(|(offline, _, _, email)| (email, !offline)))
}

/// Gives `chat` to the freest agent and tells them: on their open pages, or by email when they have none open. A chat
/// somebody has, or one outside the opening hours, stays as it is.
pub async fn give(
    records: &Records,
    org: &str,
    chat: RecordView,
    by: &str,
) -> ApiResult<RecordView> {
    let s = settings(records, org).await?;
    if text(&chat.values, "agent").is_some() || hours::away(records, &s).await?.is_some() {
        return Ok(chat);
    }
    let Some((to, online)) = freest(records, org, &s).await? else {
        return Ok(chat);
    };
    let chat = save(
        records,
        org,
        "chats",
        &chat,
        obj(json!({ "agent": to })),
        by,
    )
    .await?;
    note(records, org, &to, "givenAt").await?;
    let word = |key: &str| text(&chat.values, key).unwrap_or_default();
    let (no, visitor, said) = (word("chatNo"), word("visitor"), word("lastMessage"));
    if online {
        let news = json!({ "chat": chat.id, "chatNo": no, "visitor": visitor });
        records
            .live()
            .publish(org, "chat-assigned", news, Audience::people([to.as_str()]))
            .await;
        return Ok(chat);
    }
    let link = format!(
        "{}/o/{org}/live-chat?chat={}",
        portal_engine::config::portal_url("support"),
        chat.id
    );
    queue(
        records,
        org,
        json!({
            "subject": format!("A chat waits for you: {visitor} [{no}]"), "kind": "alert", "channel": "email", "to": to,
            "body": format!("{visitor} writes: {said}\n\nIt is yours to answer. Anyone else in Support can pick it up too.\n\n{link}"),
        }),
        by,
    )
    .await?;
    Ok(chat)
}

/// `{ takesChats }`: a Support page of this person is open. Kept only for those who take chats.
async fn here(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let mine = takes(&settings(records, &org).await?, &email);
    if mine {
        note(records, &org, &email, "seenAt").await?;
    }
    Ok(Json(json!({ "takesChats": mine })))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/support/here", post(here))
}
