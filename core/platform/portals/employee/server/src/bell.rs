//! The bell of the other portals (`portal_engine::bell`): they ask here for the notices of the person who is signed in
//! there, member of the organization or not of this portal. And what other portals wrote to someone here: an email that
//! Communications got to send to a member of the organization is a notice too, so it is found in one place.

use crate::notices::{self, Notice};
use crate::routes::{Answer, who};
use crate::rules::{same_email, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::bell::{Read, asker};
use portal_engine::catalog::catalog;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde_json::{Map, Value, json};

pub const WRITTEN: &str = "communications.messages.created";
/// The bell shows a few and its page these; the Notices page here has all of them.
const SHOWN: i64 = 100;
/// Letters that go to many, that carry a code, or that a colleague wrote by hand are no notices.
const NOT_TOLD: [&str; 2] = ["marketing", "authentication"];
/// These portals tell the person here themselves.
const TOLD_HERE: [&str; 3] = ["employee", "hr", "workflows"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/o/{org}/notices", get(list))
        .route("/internal/o/{org}/notices/read", post(read))
}

fn key() -> Option<String> {
    #[cfg(test)]
    return Some(portal_engine::bell::TEST_KEY.into());
    #[cfg(not(test))]
    std::env::var("NOTICES_KEY").ok().filter(|k| k.len() >= 24)
}

async fn belongs(records: &Records, org: &str, email: &str) -> ApiResult<bool> {
    let all = tenancy::members(&records.db, org).await?;
    Ok(all.iter().any(|m| same_email(&m.email, email)))
}

/// The person another portal asks for, once they are known to belong to the organization.
async fn person(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let svc = asker(key().as_deref(), headers)?;
    if belongs(&s.records, org, &svc.actor).await? {
        Ok(svc.actor)
    } else {
        Err(ApiError::forbidden(
            "They do not belong to this organization.",
        ))
    }
}

async fn bell(records: &Records, org: &str, email: &str) -> Answer {
    let all = records.db.collection::<Document>("notices");
    let mine = doc! { "orgId": org, "deletedAt": null, "values.to": email.to_lowercase() };
    let mut new = mine.clone();
    new.insert("values.readAt", doc! { "$in": [null, ""] });
    let unread = all.count_documents(new).await?;
    let rows: Vec<Document> = all
        .find(mine)
        .sort(doc! { "createdAt": -1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    let page = notices::link("employee", org, "notices");
    let items: Vec<Value> = rows
        .iter()
        .map(|row| {
            let n = RecordView::from_doc(row);
            json!({
                "id": n.id, "title": text(&n.values, "subject"), "detail": text(&n.values, "text"), "at": n.created_at,
                "unread": notices::is_unread(&n), "href": text(&n.values, "link").unwrap_or_else(|| page.clone()),
            })
        })
        .collect();
    Ok(Json(json!({ "items": items, "unread": unread })))
}

async fn list(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let email = person(&s, &headers, &org).await?;
    bell(&s.records, &org, &email).await
}

async fn read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(which): Json<Read>,
) -> Answer {
    let email = person(&s, &headers, &org).await?;
    notices::mark_read(&who(&s, &org, &email), which.id.as_deref()).await?;
    bell(&s.records, &org, &email).await
}

/// The portal whose record asked for the message: `support.outbox:<id>` gives `support`.
fn from(ev: &Envelope) -> Option<&str> {
    let source = ev.data["source"].as_str()?;
    source.split_once('.').map(|(portal, _)| portal)
}

/// Communications has a message to send: the member of the organization it goes to finds it here too.
pub async fn written(records: &Records, ev: &Envelope, hops: u32) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let is = |key: &str| text(v, key).unwrap_or_default();
    let Some(app) = from(ev)
        .filter(|p| !TOLD_HERE.contains(p))
        .and_then(|p| catalog().app(p))
    else {
        return Ok(());
    };
    let (to, subject) = (is("recipient"), is("subject"));
    if is("channel") != "email"
        || subject.is_empty()
        || v.get("secret") == Some(&json!(true))
        || NOT_TOLD.contains(&is("category").as_str())
        || !belongs(records, &ev.org_id, &to).await?
    {
        return Ok(());
    }
    let n = Notice {
        kind: "portal",
        subject,
        text: format!("From {}. The whole message is in your email.", app.name),
        link: format!("{}/o/{}", portal_url(&app.id), ev.org_id),
    };
    let key = format!("event:{}", ev.id);
    notices::tell(records, &ev.org_id, &key, &[to], &n, hops).await
}
