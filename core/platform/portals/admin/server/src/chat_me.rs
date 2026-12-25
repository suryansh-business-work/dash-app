//! What a person chooses for themselves in team chat: how they show to colleagues (available, busy, away, or offline
//! although they are here), and how chat works for them (Enter to send, the size of the text, sounds). The list of people says the same as nobody being there when someone wants to appear offline.

use crate::chat::{self, Gather, Me, coll};
use crate::routes::one;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::put;
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use mongodb::{Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

const PEOPLE: &str = "_chat_people";
const AVAILABLE: &str = "available";
const OFFLINE: &str = "offline";
const SIZES: [&str; 3] = ["small", "normal", "large"];
const STATUSES: [&str; 4] = [AVAILABLE, "busy", "away", OFFLINE];

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    coll(&records.db, PEOPLE)
        .create_index(IndexModel::builder().keys(doc! { "orgId": 1 }).build())
        .await
        .map(|_| ())
}

fn key(org: &str, email: &str) -> String {
    format!("{org}|{email}")
}

/// What everyone of the organization chose, by email.
pub async fn chosen(db: &Database, org: &str) -> ApiResult<HashMap<String, Document>> {
    let rows = coll(db, PEOPLE)
        .find(doc! { "orgId": org })
        .await?
        .gather()
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| Some((r.get_str("email").ok()?.to_owned(), r)))
        .collect())
}

/// The status a person chose; without a choice they are available.
pub fn status(own: Option<&Document>) -> &str {
    own.and_then(|d| d.get_str("status").ok())
        .unwrap_or(AVAILABLE)
}

/// How a person shows to the others: offline when no portal saw them, or when they want it so.
pub fn shown(here: bool, own: Option<&Document>) -> &str {
    if here { status(own) } else { OFFLINE }
}

/// Does this person want to look as if they were not there?
pub async fn hides(db: &Database, org: &str, email: &str) -> ApiResult<bool> {
    let own = coll(db, PEOPLE)
        .find_one(doc! { "_id": key(org, email) })
        .await?;
    Ok(status(own.as_ref()) == OFFLINE)
}

/// How chat works for a person: Enter makes a new line and sounds are on until they say otherwise.
pub fn settings(own: Option<&Document>) -> Value {
    let on = |k: &str, else_: bool| own.and_then(|d| d.get_bool(k).ok()).unwrap_or(else_);
    let size = own.and_then(|d| d.get_str("textSize").ok());
    json!({ "enterSends": on("enterSends", false), "textSize": size.unwrap_or("normal"), "sounds": on("sounds", true) })
}

/// Keeps how chat works for `me`, on every device they use.
pub async fn set_up(records: &Records, org: &str, me: &Me, s: &Settings) -> ApiResult<Value> {
    if !SIZES.contains(&s.text_size.as_str()) {
        return Err(one("textSize", "Choose small, normal or large."));
    }
    let set = doc! { "enterSends": s.enter_sends, "textSize": &s.text_size, "sounds": s.sounds };
    keep(&records.db, org, me, set.clone()).await?;
    Ok(settings(Some(&set)))
}

async fn keep(db: &Database, org: &str, me: &Me, set: Document) -> ApiResult<()> {
    let mut all = doc! { "orgId": org, "email": &me.email };
    all.extend(set);
    coll(db, PEOPLE)
        .update_one(doc! { "_id": key(org, &me.email) }, doc! { "$set": all })
        .upsert(true)
        .await?;
    Ok(())
}

/// Chooses how `me` shows; the open pages of the organization hear that somebody changed, not who.
pub async fn choose(records: &Records, org: &str, me: &Me, status: &str) -> ApiResult<Value> {
    if !STATUSES.contains(&status) {
        return Err(one("status", "Choose available, busy, away or offline."));
    }
    keep(&records.db, org, me, doc! { "status": status }).await?;
    let all = tenancy::members(&records.db, org).await?;
    let to = all.into_iter().map(|m| m.email);
    let body = json!({ "type": "status", "thread": "" });
    records
        .live
        .publish(org, chat::EVENT, body, Audience::people(to))
        .await;
    Ok(json!({ "status": status }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    status: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Settings {
    pub enter_sends: bool,
    pub text_size: String,
    pub sounds: bool,
}

async fn chosen_settings(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Settings>,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(set_up(&s.records, &org, &me, &b).await?))
}

async fn chosen_status(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Status>,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(choose(&s.records, &org, &me, &b.status).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/chat/status", put(chosen_status))
        .route("/o/{org}/admin/chat/settings", put(chosen_settings))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn who_is_not_here_or_hides_is_offline() {
        let busy = doc! { "status": "busy" };
        let hidden = doc! { "status": "offline" };
        assert_eq!(shown(true, None), "available");
        assert_eq!(shown(true, Some(&busy)), "busy");
        assert_eq!(shown(false, Some(&busy)), "offline");
        assert_eq!(shown(true, Some(&hidden)), "offline");
    }
}
