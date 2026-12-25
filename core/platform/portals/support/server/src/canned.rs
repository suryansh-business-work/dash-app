//! Canned replies: answers the team wrote once, to pick from in a ticket or a chat. The words go to the reply box and an
//! agent sends them; nothing here is sent by itself. A reply that is switched off stays on the page but is not offered.
//!
//! They sit in a collection of their own, `_canned_replies`: they are words to start from, not records of a customer.

use crate::routes::{check, person};
use crate::rules::{iso, now_ms};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, put};
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, Regex, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::seal;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};

const REPLIES: &str = "_canned_replies";
/// Replies one organization keeps.
const MOST: u64 = 500;
const LONGEST: usize = 5000;

fn replies(records: &Records) -> Collection<Document> {
    records.db.collection(REPLIES)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let by_org = IndexModel::builder()
        .keys(doc! { "orgId": 1, "sort": 1 })
        .build();
    let made = replies(records).create_index(by_org).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// One canned reply as the page or a tool saves it.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Canned {
    /// What the team finds it by.
    pub title: String,
    /// One of the ticket categories of this organization, or "" for any.
    pub category: String,
    /// The words, in plain text.
    pub body: String,
    /// Whether it is offered in the reply box.
    pub active: bool,
}

impl Default for Canned {
    fn default() -> Self {
        Self {
            title: String::new(),
            category: String::new(),
            body: String::new(),
            active: true,
        }
    }
}

fn shown(d: &Document) -> Value {
    let word = |key: &str| d.get_str(key).unwrap_or_default();
    json!({
        "id": word("_id"), "title": word("title"), "category": word("category"), "body": word("body"),
        "active": d.get_bool("active").unwrap_or(true), "updatedBy": word("updatedBy"),
        "updatedAt": d.get_datetime("updatedAt").ok().map(|t| iso(t.timestamp_millis())),
    })
}

/// The replies whose name or words hold `q`, by name. `offered`: only the ones that are in use.
pub async fn list(records: &Records, org: &str, q: &str, offered: bool) -> ApiResult<Vec<Value>> {
    let mut filter = doc! { "orgId": org };
    if offered {
        filter.insert("active", true);
    }
    let q: String = q.trim().chars().take(100).collect();
    if !q.is_empty() {
        let has = Regex {
            pattern: regex::escape(&q),
            options: "i".into(),
        };
        filter.insert(
            "$or",
            vec![doc! { "title": has.clone() }, doc! { "body": has }],
        );
    }
    let mut found = replies(records)
        .find(filter)
        .sort(doc! { "sort": 1, "_id": 1 })
        .await?;
    let mut all = Vec::new();
    while found.advance().await? {
        all.push(shown(&found.deserialize_current()?));
    }
    Ok(all)
}

fn checked(records: &Records, org: &str, input: &Canned) -> ApiResult<Document> {
    let mut e = FieldErrors::new();
    let (title, body) = (input.title.trim(), input.body.trim());
    if title.is_empty() {
        e.insert("title".into(), "Give the reply a name".into());
    } else if title.chars().count() > 120 {
        e.insert("title".into(), "Use at most 120 characters".into());
    }
    if body.is_empty() {
        e.insert("body".into(), "Write the reply".into());
    } else if body.chars().count() > LONGEST {
        e.insert("body".into(), "Use at most 5000 characters".into());
    }
    let def = records.def_for(org);
    let tickets = portal_engine::records::module_of(&def, "tickets")?;
    let known = tickets
        .field("category")
        .is_some_and(|f| f.has_option(&input.category));
    if !input.category.is_empty() && !known {
        e.insert("category".into(), "Choose one of the options.".into());
    }
    check(e)?;
    Ok(doc! {
        "title": title, "sort": title.to_lowercase(), "body": body, "category": &input.category, "active": input.active,
    })
}

fn gone() -> ApiError {
    ApiError::not_found("This canned reply is not here any more.")
}

/// Saves a reply: a new one, or `id` with these words.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &Canned,
    by: &str,
) -> ApiResult<Value> {
    let mut row = checked(records, org, input)?;
    row.insert("updatedBy", by);
    row.insert("updatedAt", DateTime::from_millis(now_ms()));
    let Some(id) = id else {
        let kept = replies(records)
            .count_documents(doc! { "orgId": org })
            .await?;
        if kept >= MOST {
            return Err(crate::routes::refuse(
                "There are 500 canned replies already. Delete one first.",
            ));
        }
        row.insert("_id", seal::token(18));
        row.insert("orgId", org);
        replies(records).insert_one(&row).await?;
        return Ok(shown(&row));
    };
    let saved = replies(records)
        .find_one_and_update(doc! { "_id": id, "orgId": org }, doc! { "$set": row })
        .return_document(mongodb::options::ReturnDocument::After)
        .await?;
    Ok(shown(&saved.ok_or_else(gone)?))
}

pub async fn delete(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let done = replies(records)
        .delete_one(doc! { "_id": id, "orgId": org })
        .await?;
    if done.deleted_count == 0 {
        return Err(gone());
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Asked {
    q: String,
    /// Only the ones in use, for the picker.
    offered: bool,
}

async fn list_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(asked): Query<Asked>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let items = list(&state.records, &org, &asked.q, asked.offered).await?;
    Ok(Json(json!({ "items": items })))
}

async fn create_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Canned>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let made = save(&state.records, &org, None, &input, &email).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn update_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Canned>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    Ok(Json(
        save(&state.records, &org, Some(&id), &input, &email).await?,
    ))
}

async fn delete_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    person(&state, &headers, &org).await?;
    delete(&state.records, &org, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/support/canned-replies",
            get(list_route).post(create_route),
        )
        .route(
            "/o/{org}/support/canned-replies/{id}",
            put(update_route).delete(delete_route),
        )
}
