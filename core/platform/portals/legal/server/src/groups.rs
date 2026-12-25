//! Named groups of papers ("Joining papers"): contracts, policies and documents that are handed to somebody at once.
//! A group only names the papers; asking goes through [`signing::ask`] for each of them, with its rules. HR reads the
//! groups from this portal's events and hands them to employees.

use crate::from_hr::said;
use crate::routes::{find, manager, remove, viewer};
use crate::rules::text;
use crate::signing::{self, AskInput, Person};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const GROUPS: &str = "paper-groups";
/// What a group can hold, and what one of them is called.
const HOLDS: [(&str, &str); 3] = [
    ("documents", "document"),
    ("contracts", "contract"),
    ("policies", "policy"),
];
const PAPERS_MAX: usize = 30;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/legal/paper-groups", get(list).post(create))
        .route(
            "/o/{org}/legal/paper-groups/{id}",
            put(change).delete(remove_group),
        )
        .route("/o/{org}/legal/paper-groups/{id}/hand", post(hand))
}

/// The papers somebody can still be asked to sign or accept: `{ id, module, kind, title }`.
async fn papers(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for (module, kind) in HOLDS {
        for r in records.all(org, module, &Map::new()).await? {
            let status = text(&r.values, "status").unwrap_or_default();
            let ended = matches!(
                status.as_str(),
                "retired" | "archived" | "terminated" | "expired"
            );
            if ended || r.values.get("active") == Some(&json!(false)) {
                continue;
            }
            let title = text(&r.values, "title").unwrap_or_default();
            out.push(json!({ "id": r.id, "module": module, "kind": kind, "title": title }));
        }
    }
    out.sort_by_key(|p| p["title"].as_str().unwrap_or_default().to_lowercase());
    Ok(out)
}

fn ids(r: &RecordView) -> Vec<String> {
    let all = r.values.get("papers").and_then(Value::as_array);
    let each = all.into_iter().flatten().filter_map(Value::as_str);
    each.map(str::to_owned).collect()
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GroupInput {
    name: String,
    description: String,
    /// The papers, by their record ids.
    papers: Vec<String>,
    version: Option<i64>,
}

impl GroupInput {
    async fn values(&self, records: &Records, org: &str) -> ApiResult<Map<String, Value>> {
        let name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut e = FieldErrors::new();
        if name.is_empty() || name.chars().count() > 80 {
            e.insert(
                "name".into(),
                "Give it a name of up to 80 characters".into(),
            );
        }
        if self.description.chars().count() > 500 {
            e.insert("description".into(), "Keep it under 500 characters".into());
        }
        let known = papers(records, org).await?;
        if self.papers.is_empty() {
            e.insert("papers".into(), "Choose at least one paper".into());
        } else if self.papers.len() > PAPERS_MAX {
            e.insert("papers".into(), "Keep at most 30 papers in a group".into());
        } else if !self
            .papers
            .iter()
            .all(|id| known.iter().any(|p| p["id"] == *id))
        {
            e.insert("papers".into(), "Choose papers that are in use".into());
        }
        if !e.is_empty() {
            return Err(ApiError::invalid(e));
        }
        Ok(Map::from_iter([
            ("name".to_owned(), json!(name)),
            ("description".to_owned(), json!(self.description.trim())),
            ("papers".to_owned(), json!(self.papers)),
        ]))
    }
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let offered = papers(records, &org).await?;
    let mut groups = records.all(&org, GROUPS, &Map::new()).await?;
    groups.sort_by_key(|g| text(&g.values, "name").unwrap_or_default().to_lowercase());
    let groups: Vec<Value> = groups
        .iter()
        .map(|g| {
            let own = ids(g);
            let here: Vec<&Value> = offered
                .iter()
                .filter(|p| own.iter().any(|id| p["id"] == **id))
                .collect();
            json!({ "id": g.id, "version": g.version, "name": g.values.get("name"), "description": g.values.get("description"),
                "papers": here })
        })
        .collect();
    Ok(Json(json!({ "groups": groups, "papers": offered })))
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<GroupInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = manager(&state, &headers, &org).await?;
    let values = input.values(&state.records, &org).await?;
    let actor = Actor::person(&by);
    let made = state
        .records
        .create(&org, GROUPS, &values, None, &actor)
        .await?;
    Ok((StatusCode::CREATED, Json(made.json())))
}

async fn change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<GroupInput>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let old = find(&state.records, &org, GROUPS, &id).await?;
    let values = input.values(&state.records, &org).await?;
    let version = input.version.unwrap_or(old.version);
    let done = state
        .records
        .update(&org, GROUPS, &id, &values, version, &Actor::person(&by))
        .await?;
    match done {
        Outcome::Done(r) => Ok(Json(r.json())),
        Outcome::Conflict(now) => Err(ApiError::conflict(now.json())),
        Outcome::NotFound => Err(ApiError::not_found("Group not found")),
    }
}

async fn remove_group(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let by = manager(&state, &headers, &org).await?;
    let old = find(&state.records, &org, GROUPS, &id).await?;
    remove(&state.records, &org, &by, GROUPS, &old, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct HandInput {
    person: Person,
    message: String,
}

/// Asks one person to sign or accept every paper of the group. A paper that cannot be asked for says why and stops no
/// other one.
async fn hand(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<HandInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = manager(&state, &headers, &org).await?;
    let records = &state.records;
    let group = find(records, &org, GROUPS, &id).await?;
    let own = ids(&group);
    let asked = AskInput {
        people: vec![input.person],
        message: input.message,
        ..AskInput::default()
    };
    signing::check_people(&asked, true)?;
    let (mut done, mut left) = (Vec::new(), Vec::new());
    for paper in papers(records, &org).await? {
        let (module, title) = (paper["module"].as_str(), &paper["title"]);
        let Some(id) = own.iter().find(|id| paper["id"] == **id) else {
            continue;
        };
        match signing::ask(records, &org, &by, module.unwrap_or_default(), id, &asked).await {
            Ok(v) if v["asked"] == 0 => left.push(
                json!({ "title": title, "why": "This person has already accepted it or is being asked" }),
            ),
            Ok(_) => done.push(title.clone()),
            Err(e) if e.status.is_client_error() => {
                left.push(json!({ "title": title, "why": said(&e) }));
            }
            Err(e) => return Err(e),
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(json!({ "asked": done, "left": left })),
    ))
}
