//! Deleting what tracking kept about one person, when they ask for it: their events and visits, those of their
//! devices while signed out, and their name, email and phone number. First a count of what would go, then the deletion, with its reason in the audit trail.

use crate::access::{Right, holder};
use crate::audit;
use crate::known;
use crate::product;
use crate::routes::person_filter;
use crate::store::{self, EVENTS, SESSIONS};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::Database;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};

/// What the right to delete lets somebody do, for a refusal.
const WHAT: &str = "deleting somebody’s tracking data";
const MIN_REASON: usize = 3;
const MAX_REASON: usize = 500;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/person-data", get(preview))
        .route("/o/{org}/analytics/person-data/delete", post(delete))
}

/// Everything that is this person's: what they did signed in, and what their own devices did signed out. A device
/// someone else signed in on last is that person's, so its signed-out visits stay.
async fn theirs(db: &Database, org: &str, person: &str) -> ApiResult<Document> {
    if product::is_visitor(person) {
        let mut f = doc! { "orgId": org };
        f.extend(person_filter(person));
        return Ok(f);
    }
    let used: Vec<String> = store::coll(db, SESSIONS)
        .distinct("deviceId", doc! { "orgId": org, "userId": person })
        .await?
        .into_iter()
        .filter_map(|b| match b {
            Bson::String(d) => Some(d),
            _ => None,
        })
        .collect();
    let owners = store::device_owners(db, org, &used).await?;
    let own: Vec<&String> = used
        .iter()
        .filter(|d| owners.get(*d).is_some_and(|o| o == person))
        .collect();
    Ok(
        doc! { "orgId": org, "$or": [{ "userId": person }, { "userId": Bson::Null, "deviceId": { "$in": own } }] },
    )
}

/// How much there is about a person; nothing is deleted.
pub async fn count_of(db: &Database, org: &str, person: &str) -> ApiResult<Value> {
    let person = person.trim();
    if person.is_empty() {
        let mut e = FieldErrors::new();
        e.insert("person".into(), "Name the person.".into());
        return Err(ApiError::invalid(e));
    }
    let f = theirs(db, org, person).await?;
    let events = store::coll(db, EVENTS).count_documents(f.clone()).await?;
    let sessions = store::coll(db, SESSIONS).count_documents(f.clone()).await?;
    let devices = store::coll(db, SESSIONS).distinct("deviceId", f).await?;
    Ok(
        json!({ "person": person, "events": events, "sessions": sessions, "devices": devices.len(), "named": known::count(db, org, person).await? > 0 }),
    )
}

/// Deletes it for good, and says so in the audit trail.
pub async fn erase(
    records: &Records,
    org: &str,
    by: &str,
    person: &str,
    reason: &str,
) -> ApiResult<Value> {
    let (person, reason) = (person.trim(), reason.trim());
    let mut e = FieldErrors::new();
    if person.is_empty() {
        e.insert("person".into(), "Name the person.".into());
    }
    if !(MIN_REASON..=MAX_REASON).contains(&reason.chars().count()) {
        e.insert(
            "reason".into(),
            format!("Say why, in {MIN_REASON} to {MAX_REASON} characters."),
        );
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let db = &records.db;
    let f = theirs(db, org, person).await?;
    let events = store::coll(db, EVENTS)
        .delete_many(f.clone())
        .await?
        .deleted_count;
    let sessions = store::coll(db, SESSIONS)
        .delete_many(f)
        .await?
        .deleted_count;
    let named = known::forget(db, org, person).await?;
    if events + sessions + named == 0 {
        return Err(ApiError::not_found("Nobody by that id has been seen."));
    }
    let gone = json!({ "person": person, "events": events, "sessions": sessions });
    let mut told = gone.clone();
    told["reason"] = json!(reason);
    let about = (person, "Tracking data of one person");
    audit::publish(records, org, by, "tracking-data.deleted", about, told).await;
    Ok(gone)
}

#[derive(Deserialize, Default)]
struct PersonQuery {
    #[serde(default)]
    person: String,
}

async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PersonQuery>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::Delete, WHAT).await?;
    Ok(Json(count_of(&state.records.db, &org, &q.person).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EraseBody {
    #[serde(default)]
    person: String,
    #[serde(default)]
    reason: String,
}

async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<EraseBody>,
) -> ApiResult<Json<Value>> {
    let user = holder(&state, &headers, &org, Right::Delete, WHAT).await?;
    Ok(Json(
        erase(&state.records, &org, &user.email, &b.person, &b.reason).await?,
    ))
}
