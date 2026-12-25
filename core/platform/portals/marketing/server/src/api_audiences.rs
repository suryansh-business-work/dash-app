//! Audiences: previewing a segment, who is in a list, adding and removing people by hand, saving a fixed copy, and
//! keeping each list's count fresh.

use crate::audiences::{self, Clock, Definition, Mark, Subject};
use crate::common::{MEMBERS, every, fields, live, refuse, save, viewer};
use crate::facts;
use crate::util::{instant, now_ms, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub const PAGE: usize = 25;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/audiences/preview", post(preview))
        .route(
            "/o/{org}/audiences/{id}/members",
            get(members).post(change_members),
        )
        .route("/o/{org}/audiences/{id}/candidates", get(candidates))
        .route("/o/{org}/audiences/{id}/refresh", post(refresh_route))
        .route("/o/{org}/audiences/{id}/duplicate", post(duplicate))
}

/// The definition of a saved list.
pub fn definition_of(list: &RecordView) -> Definition {
    audiences::parse(
        text(&list.values, "rules").as_deref(),
        text(&list.values, "search").as_deref(),
        text(&list.values, "match").as_deref(),
    )
}

pub async fn marks(records: &Records, org: &str, list: &str) -> ApiResult<HashMap<String, Mark>> {
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(MEMBERS)
        .find(doc! { "orgId": org, "list": list })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .filter_map(|d| {
            Some((
                d.get_str("contact").ok()?.to_owned(),
                Mark::parse(d.get_str("mark").ok()?)?,
            ))
        })
        .collect())
}

pub async fn set_mark(
    records: &Records,
    org: &str,
    list: &str,
    contact: &str,
    mark: Mark,
) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(MEMBERS)
        .update_one(
            doc! { "_id": format!("{org}:{list}:{contact}") },
            doc! { "$set": { "orgId": org, "list": list, "contact": contact, "mark": mark.as_str() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

pub fn clock(offset_minutes: Option<i64>) -> Clock {
    Clock {
        now: now_ms(),
        offset_minutes: offset_minutes.unwrap_or(0).clamp(-840, 840),
    }
}

/// Does a contact match the list's filters (in the list's scope)?
pub fn matches(kind: &str, def: &Definition, c: &RecordView, clock: Clock) -> bool {
    audiences::in_scope(kind, &c.values)
        && audiences::matches(
            def,
            &Subject {
                values: &c.values,
                created_at: &c.created_at,
            },
            clock,
        )
}

/// Everyone in a list, of `contacts`.
pub fn resolve<'a>(
    list: &RecordView,
    contacts: &'a [RecordView],
    marks: &HashMap<String, Mark>,
    clock: Clock,
) -> Vec<&'a RecordView> {
    let kind = text(&list.values, "kind").unwrap_or_else(|| "segment".into());
    let mode = text(&list.values, "mode").unwrap_or_else(|| "live".into());
    let def = definition_of(list);
    contacts
        .iter()
        .filter(|c| {
            let mark = marks.get(&c.id).copied();
            // Filters only matter where they can change the answer.
            let matched = mode == "live"
                && kind != "list"
                && mark.is_none()
                && matches(&kind, &def, c, clock);
            audiences::is_member(&kind, &mode, matched, mark)
        })
        .collect()
}

/// The list's members now.
pub async fn members_of(
    records: &Records,
    org: &str,
    list: &RecordView,
    clock: Clock,
) -> ApiResult<Vec<RecordView>> {
    let contacts = facts::contacts(records, org, &[definition_of(list)]).await?;
    let m = marks(records, org, &list.id).await?;
    Ok(resolve(list, &contacts, &m, clock)
        .into_iter()
        .cloned()
        .collect())
}

/// Saves who matches now for fixed (on first count) and live add-only lists, then stores the count.
pub async fn refresh(
    records: &Records,
    org: &str,
    list: &RecordView,
    actor: &str,
    clock: Clock,
) -> ApiResult<RecordView> {
    let mode = text(&list.values, "mode").unwrap_or_else(|| "live".into());
    let kind = text(&list.values, "kind").unwrap_or_else(|| "segment".into());
    let snapshot =
        (mode == "fixed" && text(&list.values, "syncedAt").is_none()) || mode == "growing";
    if snapshot && kind != "list" {
        let def = definition_of(list);
        let m = marks(records, org, &list.id).await?;
        for c in facts::contacts(records, org, std::slice::from_ref(&def)).await? {
            if !m.contains_key(&c.id) && matches(&kind, &def, &c, clock) {
                set_mark(records, org, &list.id, &c.id, Mark::Stored).await?;
            }
        }
    }
    let count = members_of(records, org, list, clock).await?.len();
    let mut set = Map::new();
    set.insert("memberCount".into(), json!(count));
    set.insert("syncedAt".into(), json!(instant(clock.now)));
    save(records, org, "audiences", list, set, actor).await
}

fn page_of(items: &[&RecordView], page: usize, marks: &HashMap<String, Mark>) -> Value {
    let rows: Vec<Value> = items
        .iter()
        .skip(page.saturating_sub(1) * PAGE)
        .take(PAGE)
        .map(|c| {
            let mut v = c.json();
            v["mark"] = json!(marks.get(&c.id).map(|m| m.as_str()));
            v
        })
        .collect();
    json!({ "items": rows, "total": items.len(), "page": page.max(1), "pageSize": PAGE })
}

fn searched<'a>(items: Vec<&'a RecordView>, q: Option<&str>) -> Vec<&'a RecordView> {
    let q = q.unwrap_or_default().trim().to_lowercase();
    let mut out: Vec<&RecordView> = items
        .into_iter()
        .filter(|c| {
            q.is_empty()
                || ["name", "email", "phone", "company"]
                    .iter()
                    .any(|f| text(&c.values, f).is_some_and(|v| v.to_lowercase().contains(&q)))
        })
        .collect();
    out.sort_by_key(|c| text(&c.values, "name").unwrap_or_default().to_lowercase());
    out
}

#[derive(Deserialize)]
struct ListQuery {
    q: Option<String>,
    page: Option<usize>,
    tz: Option<i64>,
}

/// What the people of an audience are read from: the list itself, every contact and the marks of its members.
async fn shown_list(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    id: &str,
) -> ApiResult<(RecordView, Vec<RecordView>, HashMap<String, Mark>)> {
    viewer(state, headers, org).await?;
    let list = live(&state.records, org, "audiences", id).await?;
    let contacts = facts::contacts(&state.records, org, &[definition_of(&list)]).await?;
    let m = marks(&state.records, org, id).await?;
    Ok((list, contacts, m))
}

async fn members(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let (list, contacts, m) = shown_list(&state, &headers, &org, &id).await?;
    let all = resolve(&list, &contacts, &m, clock(q.tz));
    let counts = audiences::counts(all.iter().map(|c| &c.values));
    let mut out = page_of(&searched(all, q.q.as_deref()), q.page.unwrap_or(1), &m);
    out["counts"] = json!(counts);
    out["list"] = list.json();
    Ok(Json(out))
}

async fn candidates(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let (list, contacts, m) = shown_list(&state, &headers, &org, &id).await?;
    let inside: HashSet<&str> = resolve(&list, &contacts, &m, clock(q.tz))
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    let kind = text(&list.values, "kind").unwrap_or_default();
    let rest: Vec<&RecordView> = contacts
        .iter()
        .filter(|c| !inside.contains(c.id.as_str()) && audiences::in_scope(&kind, &c.values))
        .collect();
    Ok(Json(page_of(
        &searched(rest, q.q.as_deref()),
        q.page.unwrap_or(1),
        &m,
    )))
}

#[derive(Deserialize)]
struct ChangeInput {
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
    tz: Option<i64>,
}

async fn change_members(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ChangeInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let list = live(records, &org, "audiences", &id).await?;
    if text(&list.values, "mode").as_deref() == Some("fixed") {
        return Err(refuse(
            "A fixed list never changes: nobody can be added or removed",
        ));
    }
    if input.add.is_empty() && input.remove.is_empty() {
        return Err(refuse("Select at least one person to add"));
    }
    let contacts: HashSet<String> = every(records, &org, "contacts")
        .await?
        .into_iter()
        .map(|c| c.id)
        .collect();
    let add: Vec<&String> = input.add.iter().filter(|c| contacts.contains(*c)).collect();
    if !input.add.is_empty() && add.is_empty() {
        return Err(refuse("None of those contacts exist any more"));
    }
    for c in add {
        set_mark(records, &org, &id, c, Mark::Manual).await?;
    }
    // Removing someone the list never held still succeeds.
    for c in &input.remove {
        set_mark(records, &org, &id, c, Mark::Excluded).await?;
    }
    let list = refresh(records, &org, &list, &who.email, clock(input.tz)).await?;
    Ok(Json(json!({ "list": list.json() })))
}

#[derive(Deserialize)]
struct TzInput {
    tz: Option<i64>,
}

async fn refresh_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    body: Option<Json<TzInput>>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let list = live(&state.records, &org, "audiences", &id).await?;
    let tz = body.and_then(|b| b.0.tz);
    let list = refresh(&state.records, &org, &list, &who.email, clock(tz)).await?;
    Ok(Json(json!({ "list": list.json() })))
}

#[derive(Deserialize)]
struct DuplicateInput {
    name: String,
    tz: Option<i64>,
}

/// A fixed copy: the people in the list now, kept as they are; the filters stay only as a record.
async fn duplicate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<DuplicateInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let list = live(records, &org, "audiences", &id).await?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err(fields(&[("name", "Give the copy a name")]));
    }
    if name.chars().count() > 120 {
        return Err(fields(&[("name", "Keep the name under 120 characters")]));
    }
    let c = clock(input.tz);
    let people = members_of(records, &org, &list, c).await?;
    let mut values = list.values.clone();
    values.insert("name".into(), json!(name));
    values.insert("mode".into(), json!("fixed"));
    values.insert("memberCount".into(), json!(people.len()));
    values.insert("syncedAt".into(), json!(instant(c.now)));
    values.insert("owner".into(), json!(who.email));
    let copy = records
        .create(&org, "audiences", &values, None, &Actor::person(&who.email))
        .await?;
    for p in &people {
        set_mark(records, &org, &copy.id, &p.id, Mark::Stored).await?;
    }
    Ok(Json(json!({ "list": copy.json() })))
}

#[derive(Deserialize)]
struct PreviewInput {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    rules: Value,
    #[serde(default)]
    search: String,
    #[serde(default)]
    r#match: String,
    tz: Option<i64>,
}

async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<PreviewInput>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let groups = match &input.rules {
        Value::String(s) if !s.trim().is_empty() => {
            serde_json::from_str(s).map_err(|_| refuse("The filters could not be read."))?
        }
        Value::Array(_) => serde_json::from_value(input.rules.clone())
            .map_err(|_| refuse("The filters could not be read."))?,
        _ => Vec::new(),
    };
    let def = Definition {
        search: input.search.clone(),
        r#match: if input.r#match.is_empty() {
            "all".into()
        } else {
            input.r#match.clone()
        },
        groups,
    };
    audiences::check(&def).map_err(refuse)?;
    let kind = if input.kind.is_empty() {
        "segment".to_owned()
    } else {
        input.kind.clone()
    };
    let contacts = facts::contacts(&state.records, &org, std::slice::from_ref(&def)).await?;
    let c = clock(input.tz);
    let hits: Vec<&RecordView> = if kind == "list" {
        Vec::new()
    } else {
        contacts
            .iter()
            .filter(|x| matches(&kind, &def, x, c))
            .collect()
    };
    let counts = audiences::counts(hits.iter().map(|x| &x.values));
    let sample: Vec<Value> = searched(hits, None)
        .iter()
        .take(PAGE)
        .map(|x| x.json())
        .collect();
    Ok(Json(json!({ "counts": counts, "sample": sample })))
}
