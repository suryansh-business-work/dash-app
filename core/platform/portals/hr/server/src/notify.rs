//! A notice HR sends to everyone, to a department or to the people it names. The Employee portal puts it into their
//! notices (`hr.notices.created`); what was sent is kept here (`_notices`).

use crate::routes::desk_user;
use crate::rules::input::{Check, is_link};
use crate::rules::now;
use crate::store::{self, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::bson::{self, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Records};
use portal_engine::seal::token;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const STORE: &str = "_notices";
pub const KINDS: [&str; 5] = ["general", "reminder", "event", "policy", "urgent"];
const SHOWN: i64 = 100;

#[derive(Debug, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct NoticeInput {
    pub kind: String,
    pub title: String,
    pub text: String,
    pub link: String,
    /// all, department or people
    pub audience: String,
    pub department: String,
    /// Employee record ids, for `people`.
    pub employees: Vec<String>,
}

fn check(i: &NoticeInput) -> Check {
    let mut c = Check::default();
    c.one_of("kind", &i.kind, &KINDS, "Choose what it is about");
    c.required("title", &i.title, "A title", 120);
    c.max("text", &i.text, 2000);
    if !i.link.trim().is_empty() && !is_link(i.link.trim()) {
        c.fail("link", "Enter a link starting with https://");
    }
    c.one_of(
        "audience",
        &i.audience,
        &["all", "department", "people"],
        "Choose who gets it",
    );
    if i.audience == "department" {
        c.required("department", &i.department, "A department", 80);
    }
    if i.audience == "people" && i.employees.is_empty() {
        c.fail("employees", "Choose at least one person");
    }
    c
}

/// Sends a notice to the people of its audience who work here; answers how many.
pub async fn send_notice(
    records: &Records,
    org: &str,
    actor: &Actor,
    i: &NoticeInput,
) -> ApiResult<Value> {
    check(i).done()?;
    let mut people = records.all(org, "employees", &Map::new()).await?;
    people.retain(|p| match i.audience.as_str() {
        _ if s(&p.values, "status") == "exited" => false,
        "department" => s(&p.values, "department").eq_ignore_ascii_case(i.department.trim()),
        "people" => i.employees.contains(&p.id),
        _ => true,
    });
    if people.is_empty() {
        return Err(store::conflict("Nobody who works here would get this"));
    }
    let to: Vec<&str> = people.iter().map(|p| s(&p.values, "email")).collect();
    let id = token(12);
    let (title, text, link) = (i.title.trim(), i.text.trim(), i.link.trim());
    let sent = json!({
        "id": id, "kind": i.kind, "title": title, "text": text, "link": link, "audience": i.audience,
        "department": i.department.trim(), "sent": to.len(), "by": actor.email, "at": now(),
    });
    let mut row = bson::to_document(&sent).map_err(|e| ApiError::internal(&e))?;
    row.remove("id");
    row.insert("_id", &id);
    row.insert("orgId", org);
    let rows = records.db.collection::<Document>(STORE);
    rows.insert_one(row).await?;
    let data = json!({
        "id": id, "title": title, "source": null, "changed": [],
        "values": { "kind": i.kind, "title": title, "text": text, "link": link, "to": to },
    });
    store::tell(records, org, "hr.notices.created", data, actor).await?;
    Ok(sent)
}

/// The notices sent last, newest first.
pub async fn sent(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(STORE)
        .find(doc! { "orgId": org })
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|mut d| {
            let id = d.remove("_id");
            d.remove("orgId");
            d.insert("id", id);
            json!(d)
        })
        .collect();
    Ok(json!({ "items": items }))
}

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    sent(&st.records, &org).await.map(Json)
}

pub async fn send(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<NoticeInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let made = send_notice(&st.records, &org, &actor, &input).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}
