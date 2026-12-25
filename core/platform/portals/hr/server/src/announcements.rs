//! Announcements HR writes for everyone, one department or the people it names (`_hr_announcements`). Unlike a notice
//! (`notify.rs`) an announcement stays: it can be a draft, start later, be pinned, end on a day, be changed and be taken
//! down. The Employee portal shows it to whom it is for (`hr.announcements.created`, `.updated` and `.deleted`).

use crate::notify::KINDS;
use crate::routes::desk_user;
use crate::rules::input::Check;
use crate::rules::now;
use crate::store::{self, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, Records};
use portal_engine::seal::token;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const STORE: &str = "_hr_announcements";
const SHOWN: i64 = 300;
const GONE: &str = "Announcement not found";

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct AnnouncementInput {
    pub title: String,
    pub body: String,
    /// general, reminder, event, policy or urgent.
    pub category: String,
    /// all, department or people.
    pub audience: String,
    pub department: String,
    /// Employee record ids, for `people`.
    pub employees: Vec<String>,
    pub pinned: bool,
    /// The first day it shows, YYYY-MM-DD; blank is today.
    pub publish_date: String,
    /// The last day it shows; blank is until it is taken down.
    pub expires_on: String,
    /// draft or published.
    pub status: String,
    /// The version it was read at, for a change.
    pub version: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    #[serde(flatten)]
    said: AnnouncementInput,
    created_by: String,
    created_at: String,
    edited_by: String,
    edited_at: String,
}

impl Row {
    fn view(&self) -> Value {
        let mut out = json!(self);
        if let Some(m) = out.as_object_mut() {
            m.remove("_id");
            m.remove("orgId");
            m.insert("id".into(), json!(self.id));
        }
        out
    }
}

fn rows(records: &Records) -> Collection<Row> {
    records.db.collection(STORE)
}

fn check(i: &AnnouncementInput) -> Check {
    let mut c = Check::default();
    c.required("title", &i.title, "A title", 200);
    c.required("body", &i.body, "A message", 5000);
    c.one_of("category", &i.category, &KINDS, "Choose what it is about");
    c.one_of(
        "status",
        &i.status,
        &["draft", "published"],
        "Save it as a draft or publish it",
    );
    let audiences = ["all", "department", "people"];
    c.one_of("audience", &i.audience, &audiences, "Choose who sees it");
    if i.audience == "department" {
        c.required("department", &i.department, "A department", 80);
    }
    if i.audience == "people" && i.employees.is_empty() {
        c.fail("employees", "Choose at least one person");
    }
    c.opt_date("publishDate", Some(&i.publish_date), "The first day");
    c.opt_date("expiresOn", Some(&i.expires_on), "The last day");
    let ends = i.expires_on.trim();
    if c.ok("expiresOn") && !ends.is_empty() && ends < i.publish_date.trim() {
        c.fail("expiresOn", "The last day cannot be before the first one");
    }
    c
}

/// The input as it is kept: trimmed, with nothing left of an audience that was not chosen.
fn tidy(mut i: AnnouncementInput, today: &str) -> AnnouncementInput {
    for text in [
        &mut i.title,
        &mut i.body,
        &mut i.department,
        &mut i.publish_date,
        &mut i.expires_on,
    ] {
        *text = text.trim().to_owned();
    }
    if i.audience != "department" {
        i.department.clear();
    }
    if i.audience != "people" {
        i.employees.clear();
    }
    if i.status == "published" && i.publish_date.is_empty() {
        today.clone_into(&mut i.publish_date);
    }
    i
}

/// The work emails of the chosen people; an id nobody has is refused.
async fn emails(records: &Records, org: &str, i: &AnnouncementInput) -> ApiResult<Vec<String>> {
    if i.employees.is_empty() {
        return Ok(Vec::new());
    }
    let people = records.all(org, "employees", &Map::new()).await?;
    let of = |id: &String| people.iter().find(|p| p.id == *id);
    let mut c = Check::default();
    if i.employees.iter().any(|id| of(id).is_none()) {
        c.fail("employees", "Choose people from the list");
    }
    c.done()?;
    let found = i.employees.iter().filter_map(of);
    Ok(found.map(|p| s(&p.values, "email").to_owned()).collect())
}

/// What the Employee portal hears. `to` is only there for chosen people.
async fn tell(
    records: &Records,
    actor: &Actor,
    row: &Row,
    to: &[String],
    what: &str,
) -> ApiResult<()> {
    let i = &row.said;
    let audience = if i.audience == "all" {
        "employees"
    } else {
        &i.audience
    };
    let data = json!({
        "id": row.id, "title": i.title, "source": null, "changed": [],
        "values": {
            "title": i.title, "body": i.body, "category": i.category, "audience": audience,
            "department": i.department, "to": to, "pinned": i.pinned, "status": i.status,
            "publishDate": i.publish_date, "expiresOn": i.expires_on, "author": "HR",
        },
    });
    let kind = format!("hr.announcements.{what}");
    store::tell(records, &row.org_id, &kind, data, actor).await
}

async fn one(records: &Records, org: &str, id: &str) -> ApiResult<Row> {
    let found = rows(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?;
    found.ok_or_else(|| ApiError::not_found(GONE))
}

/// Writes an announcement, or changes the one with `id`.
pub async fn write(
    records: &Records,
    org: &str,
    actor: &Actor,
    id: Option<&str>,
    input: AnnouncementInput,
) -> ApiResult<Value> {
    check(&input).done()?;
    let mut said = tidy(input, &store::today(records, org).await);
    let to = emails(records, org, &said).await?;
    let (by, at) = (actor.email.clone(), now());
    let row = match id {
        None => {
            said.version = Some(1);
            let row = Row {
                id: token(12),
                org_id: org.to_owned(),
                said,
                created_by: by.clone(),
                created_at: at.clone(),
                edited_by: by,
                edited_at: at,
            };
            rows(records).insert_one(&row).await?;
            row
        }
        Some(id) => {
            let before = one(records, org, id).await?;
            let version = said.version.or(before.said.version).unwrap_or(1);
            said.version = Some(version + 1);
            let row = Row {
                said,
                edited_by: by,
                edited_at: at,
                ..before
            };
            let same = doc! { "_id": id, "orgId": org, "version": version };
            let saved = rows(records).replace_one(same, &row).await?;
            if saved.matched_count == 0 {
                return Err(store::changed_under_you());
            }
            row
        }
    };
    let what = if id.is_none() { "created" } else { "updated" };
    tell(records, actor, &row, &to, what).await?;
    Ok(row.view())
}

/// Takes an announcement down for good.
pub async fn erase(records: &Records, org: &str, actor: &Actor, id: &str) -> ApiResult<Value> {
    let row = one(records, org, id).await?;
    rows(records)
        .delete_one(doc! { "_id": id, "orgId": org })
        .await?;
    tell(records, actor, &row, &[], "deleted").await?;
    Ok(json!({ "deleted": row.said.title }))
}

/// Every announcement, the newest first.
pub async fn all(records: &Records, org: &str) -> ApiResult<Value> {
    let found: Vec<Row> = rows(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "createdAt": -1, "_id": 1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    Ok(json!({ "items": found.iter().map(Row::view).collect::<Vec<_>>() }))
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let by_org = mongodb::IndexModel::builder()
        .keys(doc! { "orgId": 1, "createdAt": -1 })
        .build();
    let store = records.db.collection::<Document>(STORE);
    store.create_index(by_org).await.map(|_| ())
}

// ---- Routes ----

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    all(&st.records, &org).await.map(Json)
}

pub async fn add(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<AnnouncementInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let made = write(&st.records, &org, &actor, None, input).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

pub async fn change(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<AnnouncementInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let saved = write(&st.records, &org, &actor, Some(&id), input).await?;
    Ok(Json(saved))
}

pub async fn remove(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    erase(&st.records, &org, &actor, &id).await.map(Json)
}
