//! Tasks as work on a board: a key of their own (`WEB-14`), columns each project names itself, sprints, comments, and
//! the emails about them. Owners and admins keep the plan (columns, sprints, milestones); everybody works on the tasks of
//! the projects they may choose.

use crate::health;
use crate::mail::{self, Letter};
use crate::people::{self, Viewer};
use crate::projects::{may_work, open, values};
use crate::store::{SENT, TASK_KEYS, coll, insert_once, key, now, text};
use crate::zone;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::schedule;
use portal_engine::values::{FieldErrors, is_email};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

pub const TASKS: &str = "tracker.tasks.*";
pub const COMMENTS: &str = "tracker.comments.created";
/// The most tasks a board shows, columns it has and people a task is shared with at once.
const MOST: i64 = 2000;
const COLUMNS: usize = 20;
const SHARE: usize = 20;
/// The hour of a person's morning in which they are reminded.
const MORNING: i64 = 8;
const FIRST: [(&str, bool); 3] = [("To do", false), ("In progress", false), ("Done", true)];

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/board", get(board))
        .route("/o/{org}/board/move", post(shift))
        .route("/o/{org}/board/columns", post(columns_save))
        .route("/o/{org}/board/health", get(portfolio))
        .route("/o/{org}/tickets/{key}", get(ticket))
        .route("/o/{org}/tickets/{key}/share", post(share))
        .route("/o/{org}/sprints/{id}/start", post(sprint_start))
        .route("/o/{org}/sprints/{id}/complete", post(sprint_complete))
}

fn say(values: &Map<String, Value>, k: &str) -> String {
    let v = values.get(k).and_then(Value::as_str);
    v.unwrap_or_default().to_owned()
}

fn number(values: &Map<String, Value>, k: &str) -> f64 {
    values.get(k).and_then(Value::as_f64).unwrap_or_default()
}

fn wrong(field: &str, why: &str) -> ApiError {
    let mut fields = FieldErrors::new();
    fields.insert(field.into(), why.into());
    ApiError::invalid(fields)
}

fn clash(why: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, why)
}

fn matching(pairs: &[(&str, &str)]) -> Map<String, Value> {
    let pair = |(k, v): &(&str, &str)| ((*k).to_owned(), json!(v));
    pairs.iter().map(pair).collect()
}

/// Saves a changed record; somebody else was faster: they look again first.
async fn save(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
    values: &Map<String, Value>,
    by: &Actor,
) -> ApiResult<RecordView> {
    let done = records.update(org, module, &r.id, values, r.version, by);
    match done.await? {
        Outcome::Done(view) => Ok(view),
        Outcome::Conflict(_) => Err(clash(
            "Somebody changed this at the same time. Open the page again.",
        )),
        Outcome::NotFound => Err(ApiError::not_found("This does not exist any more.")),
    }
}

async fn live(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<RecordView> {
    let found = records.get(org, module, id).await?;
    found
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("This does not exist any more."))
}

// ── Keys ─────────────────────────────────────────────────────────────────────────────────────────────────────────────

/// The letters of a project's keys: its short name, or the first letters of its name.
fn prefix(name: &str, code: &str) -> String {
    let plain = |s: &str| -> String {
        let kept = s.chars().filter(char::is_ascii_alphanumeric);
        kept.collect::<String>().to_uppercase()
    };
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .map(plain)
        .filter(|w| !w.is_empty())
        .collect();
    let of_name = match words.as_slice() {
        [] => "T".to_owned(),
        [one] => one.chars().take(4).collect(),
        many => many
            .iter()
            .filter_map(|w| w.chars().next())
            .take(4)
            .collect(),
    };
    Some(plain(code))
        .filter(|c| !c.is_empty())
        .unwrap_or(of_name)
}

async fn next_key(records: &Records, org: &str, project: &RecordView) -> ApiResult<String> {
    let id = key(org, &project.id, "");
    let rows = coll(&records.db, TASK_KEYS);
    let next = async || {
        let up = doc! { "$inc": { "n": 1_i64 } };
        rows.find_one_and_update(doc! { "_id": &id }, up)
            .return_document(ReturnDocument::After)
            .await
    };
    let base = prefix(&say(&project.values, "name"), &say(&project.values, "code"));
    let mut found = next().await?;
    // Two projects never share their letters: the second one gets a number behind them.
    for n in 1..100 {
        if found.is_some() {
            break;
        }
        let letters = if n == 1 {
            base.clone()
        } else {
            format!("{base}{n}")
        };
        let row = doc! { "_id": &id, "org": org, "prefix": letters, "n": 0_i64 };
        insert_once(&records.db, TASK_KEYS, row).await?;
        found = next().await?;
    }
    let row = found.unwrap_or_default();
    Ok(format!(
        "{}-{}",
        text(&row, "prefix"),
        crate::store::int(&row, "n")
    ))
}

// ── Columns ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/// The columns of a project from left to right; a project without any gets the usual three.
async fn columns(
    records: &Records,
    org: &str,
    project: &str,
    by: &str,
) -> ApiResult<Vec<RecordView>> {
    let of = matching(&[("project", project)]);
    let mut all = records.all(org, "columns", &of).await?;
    if all.is_empty() {
        let actor = Actor::person(by);
        for (i, (name, done)) in FIRST.iter().enumerate() {
            let values =
                json!({ "name": name, "project": project, "position": i + 1, "done": done });
            let values = values.as_object().cloned().unwrap_or_default();
            let made = records.create(org, "columns", &values, None, &actor);
            // Somebody else opened the board in the same moment: theirs are as good.
            if let Err(e) = made.await {
                tracing::debug!(error = %e.message, "a first column was there already");
            }
        }
        all = records.all(org, "columns", &of).await?;
    }
    all.sort_by(|a, b| number(&a.values, "position").total_cmp(&number(&b.values, "position")));
    Ok(all)
}

fn is_done(column: &RecordView) -> bool {
    column.values.get("done") == Some(&Value::Bool(true))
}

/// Where a task stands: in the column it names, else in the first one that means the same as its status.
fn stands<'a>(all: &'a [RecordView], column: &str, status: &str) -> Option<&'a RecordView> {
    let named = all.iter().find(|c| c.id == column);
    named.or_else(|| all.iter().find(|c| is_done(c) == (status == "done")))
}

/// Column and status say the same: moving a task into a column that means done finishes it, and finishing it moves it.
fn agree(values: &mut Map<String, Value>, was: Option<&Map<String, Value>>, all: &[RecordView]) {
    let (column, status) = (say(values, "column"), say(values, "status"));
    let same = |k: &str| was.is_some_and(|w| say(w, k) == say(values, k));
    let named = all.iter().find(|c| c.id == column);
    let fits = named.is_some_and(|c| is_done(c) == (status == "done"));
    // Only the status was changed (or a new task names no column): the column follows. Otherwise the status does.
    let to = if !fits && same("column") {
        stands(all, "", &status)
    } else {
        stands(all, &column, &status)
    };
    if let Some(c) = to {
        values.insert("column".into(), json!(c.id));
        let status = if is_done(c) { "done" } else { "open" };
        values.insert("status".into(), json!(status));
    }
}

// ── Rules of a write ─────────────────────────────────────────────────────────────────────────────────────────────────

async fn task_rules(records: &Records, d: &mut Draft, person: bool) -> ApiResult<()> {
    let project = d.text("project").to_owned();
    let was = d.was("project").to_owned();
    if person {
        for p in [&project, &was] {
            if !p.is_empty() && !may_work(records, &d.org, p, &d.actor).await? {
                return Err(ApiError::forbidden(
                    "This project is not for you. Ask an owner or admin to add you to it.",
                ));
            }
        }
    }
    if matches!(d.kind, WriteKind::Delete | WriteKind::Restore) {
        return Ok(());
    }
    let Some(p) = records.get(&d.org, "projects", &project).await? else {
        return Ok(());
    };
    if d.current.is_none() && d.text("reporter").trim().is_empty() && is_email(&d.actor) {
        d.values.insert("reporter".into(), json!(d.actor));
    }
    let all = columns(records, &d.org, &project, &d.actor).await?;
    agree(&mut d.values, d.current.as_ref().map(|c| &c.values), &all);
    for (field, module, why) in [
        ("sprint", "sprints", "This sprint is of another project."),
        (
            "milestone",
            "milestones",
            "This milestone is of another project.",
        ),
        ("epic", "tasks", "This epic is of another project."),
    ] {
        let id = d.text(field).to_owned();
        let Some(r) = records.get(&d.org, module, &id).await? else {
            continue;
        };
        if say(&r.values, "project") != project {
            return Err(wrong(field, why));
        }
        if field == "epic" {
            let itself = d.current.as_ref().is_some_and(|c| c.id == r.id);
            if itself || say(&r.values, "type") != "epic" || d.text("type") == "epic" {
                return Err(wrong(
                    field,
                    "Choose a task of the type Epic. An epic has none.",
                ));
            }
        }
    }
    // Last, so that a task that is refused takes no number.
    let kept = d.was("key").to_owned();
    let named = if kept.is_empty() || was != project {
        next_key(records, &d.org, &p).await?
    } else {
        kept
    };
    d.values.insert("key".into(), json!(named));
    Ok(())
}

async fn comment_rules(records: &Records, d: &mut Draft, person: bool) -> ApiResult<()> {
    let author = d.was("author").to_owned();
    if person && d.current.is_some() && !author.eq_ignore_ascii_case(&d.actor) {
        let theirs = d.kind != WriteKind::Update && {
            let who = doc! { "org": &d.org, "email": d.actor.to_lowercase(), "role": "member" };
            let members = records
                .db
                .collection::<Document>(portal_engine::tenancy::MEMBERS);
            members.find_one(who).await?.is_none()
        };
        if !theirs {
            return Err(ApiError::forbidden("This comment is somebody else's."));
        }
    }
    if matches!(d.kind, WriteKind::Delete | WriteKind::Restore) {
        return Ok(());
    }
    let task = if d.current.is_some() {
        d.was("task")
    } else {
        d.text("task")
    }
    .to_owned();
    let on = live(records, &d.org, "tasks", &task).await?;
    let project = say(&on.values, "project");
    if person && !may_work(records, &d.org, &project, &d.actor).await? {
        return Err(ApiError::forbidden("This project is not for you."));
    }
    let author = if d.current.is_some() {
        author
    } else {
        d.actor.to_lowercase()
    };
    let known = Some(author).filter(|a| is_email(a));
    d.values.insert("task".into(), json!(task));
    d.values
        .insert("about".into(), json!(say(&on.values, "key")));
    d.values.insert("author".into(), json!(known));
    Ok(())
}

pub async fn before_write(records: &Records, d: &mut Draft, person: bool) -> ApiResult<()> {
    match d.module.as_str() {
        "tasks" => task_rules(records, d, person).await,
        "comments" => comment_rules(records, d, person).await,
        _ => {
            let was = d.was("status").to_owned();
            let was = if was.is_empty() {
                "planned".into()
            } else {
                was
            };
            let writes = matches!(d.kind, WriteKind::Create | WriteKind::Update);
            if writes && d.text("status") != was && !d.text("status").is_empty() {
                return Err(wrong(
                    "status",
                    "Start and complete a sprint on the page Sprints.",
                ));
            }
            Ok(())
        }
    }
}

// ── The board ────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Tasks from before the board have no key and no column yet. They get both as they are, without an event each.
async fn prepare(
    records: &Records,
    org: &str,
    project: &RecordView,
    all: &[RecordView],
) -> ApiResult<()> {
    let bare = doc! { "orgId": org, "values.project": &project.id, "deletedAt": Bson::Null, "values.key": Bson::Null };
    let rows: Vec<Document> = records
        .coll("tasks")
        .find(bare)
        .sort(doc! { "createdAt": 1 })
        .limit(MOST)
        .await?
        .try_collect()
        .await?;
    for row in rows {
        let status = text(&values(&row), "status");
        let mut set = doc! { "values.key": next_key(records, org, project).await? };
        if let Some(c) = stands(all, "", &status) {
            set.insert("values.column", &c.id);
        }
        for (k, usual) in [("type", "task"), ("priority", "medium")] {
            set.insert(format!("values.{k}"), usual);
        }
        let this = doc! { "_id": text(&row, "_id"), "values.key": Bson::Null };
        records
            .coll("tasks")
            .update_one(this, doc! { "$set": set })
            .await?;
    }
    Ok(())
}

/// What a card shows.
fn card(r: &RecordView, all: &[RecordView]) -> Value {
    let mut out = json!({ "id": r.id, "version": r.version });
    for k in [
        "key",
        "title",
        "type",
        "priority",
        "assignee",
        "points",
        "dueDate",
        "labels",
        "sprint",
        "milestone",
        "epic",
        "status",
        "estimateHours",
    ] {
        out[k] = r.values.get(k).cloned().unwrap_or_default();
    }
    let at = stands(all, &say(&r.values, "column"), &say(&r.values, "status"));
    out["column"] = json!(at.map(|c| &c.id));
    out
}

fn plain(r: &RecordView) -> Value {
    let mut out = Value::Object(r.values.clone());
    out["id"] = json!(r.id);
    out
}

#[derive(Deserialize)]
struct BoardQuery {
    #[serde(default)]
    project: String,
}

/// The projects somebody may open, then the board of one of them: the one asked for, else the first.
async fn board(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<BoardQuery>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    let records = &s.records;
    let mut projects = Vec::new();
    for status in ["open", "planning", "on-hold", "completed", "closed"] {
        for p in records
            .all(&org, "projects", &matching(&[("status", status)]))
            .await?
        {
            if v.all || may_work(records, &org, &p.id, &v.email).await? {
                projects.push(p);
            }
        }
    }
    let names: Vec<Value> = projects
        .iter()
        .map(|p| json!({ "id": p.id, "name": p.values["name"], "status": p.values["status"] }))
        .collect();
    let asked = projects.iter().find(|p| p.id == q.project);
    let Some(p) = asked.or(projects.first()) else {
        return Ok(Json(
            json!({ "projects": names, "mayPlan": v.all, "board": null }),
        ));
    };
    let all = columns(records, &org, &p.id, &v.email).await?;
    prepare(records, &org, p, &all).await?;
    let of = matching(&[("project", &p.id)]);
    let mut tasks = records.all(&org, "tasks", &of).await?;
    let rank = |r: &RecordView| {
        let order = ["highest", "high", "medium", "low", "lowest"];
        let mine = say(&r.values, "priority");
        order.iter().position(|o| *o == mine)
    };
    tasks.sort_by_key(rank);
    let column =
        |c: &RecordView| json!({ "id": c.id, "name": c.values["name"], "done": is_done(c) });
    let list = async |module: &str| -> ApiResult<Vec<Value>> {
        let rows = records.all(&org, module, &of).await?;
        Ok(rows.iter().map(plain).collect())
    };
    Ok(Json(json!({
        "projects": names, "mayPlan": v.all,
        "board": {
            "project": p.id, "columns": all.iter().map(column).collect::<Vec<_>>(), "sprints": list("sprints").await?,
            "milestones": list("milestones").await?, "tasks": tasks.iter().map(|t| card(t, &all)).collect::<Vec<_>>(),
        },
    })))
}

/// Runs a change of a person through the same rules as the generic pages, then saves it.
async fn change(
    records: &Records,
    v: &Viewer,
    task: &RecordView,
    set: &[(&str, Value)],
) -> ApiResult<RecordView> {
    let mut d = Draft {
        org: v.org.clone(),
        module: "tasks".into(),
        via: Via::Api,
        kind: WriteKind::Update,
        actor: v.email.clone(),
        current: Some(task.clone()),
        values: task.values.clone(),
    };
    for (k, to) in set {
        d.values.insert((*k).into(), to.clone());
    }
    task_rules(records, &mut d, true).await?;
    let by = Actor::person(&v.email);
    save(records, &v.org, "tasks", task, &d.values, &by).await
}

#[derive(Deserialize)]
struct Shift {
    task: String,
    column: String,
}

async fn shift(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Shift>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    let task = live(&s.records, &org, "tasks", &input.task).await?;
    let to = live(&s.records, &org, "columns", &input.column).await?;
    if to.values.get("project") != task.values.get("project") {
        return Err(ApiError::bad_request("This column is of another project."));
    }
    let done = change(&s.records, &v, &task, &[("column", json!(to.id))]).await?;
    Ok(Json(json!({ "task": card(&done, &[to]) })))
}

#[derive(Deserialize)]
struct ColumnInput {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default)]
    done: bool,
}

#[derive(Deserialize)]
struct ColumnsInput {
    project: String,
    columns: Vec<ColumnInput>,
}

/// Names, order and meaning of all columns at once. The tasks of a column that is gone move to the first one that means
/// the same.
async fn columns_save(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(mut input): Json<ColumnsInput>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    v.must_own()?;
    let records = &s.records;
    live(records, &org, "projects", &input.project).await?;
    for c in &mut input.columns {
        c.name = c.name.trim().to_owned();
    }
    let given = &input.columns;
    let mut names: Vec<String> = given.iter().map(|c| c.name.to_lowercase()).collect();
    names.sort();
    names.dedup();
    if names.len() != given.len() || names.iter().any(String::is_empty) || given.len() > COLUMNS {
        return Err(ApiError::bad_request(
            "Give every column its own name, and at most 20 of them.",
        ));
    }
    if !given.iter().any(|c| c.done) || given.iter().all(|c| c.done) {
        return Err(ApiError::bad_request(
            "A board needs a column that means done and one that does not.",
        ));
    }
    let by = Actor::person(&v.email);
    let old = columns(records, &org, &input.project, &v.email).await?;
    for c in old.iter().filter(|c| given.iter().all(|g| g.id != c.id)) {
        let gone = records.set_deleted(&org, "columns", &c.id, true, None, &by);
        gone.await?;
    }
    // Two steps, so that two columns can swap their names.
    for c in old.iter().filter(|c| {
        given
            .iter()
            .any(|g| g.id == c.id && g.name != say(&c.values, "name"))
    }) {
        let mut values = c.values.clone();
        values.insert("name".into(), json!(format!("~{}", c.id)));
        save(records, &org, "columns", c, &values, &by).await?;
    }
    for (i, c) in given.iter().enumerate() {
        let values =
            json!({ "name": c.name, "project": input.project, "position": i + 1, "done": c.done });
        let values = values.as_object().cloned().unwrap_or_default();
        if old.iter().any(|o| o.id == c.id) {
            let now = live(records, &org, "columns", &c.id).await?;
            if now.values != values {
                save(records, &org, "columns", &now, &values, &by).await?;
            }
        } else {
            records.create(&org, "columns", &values, None, &by).await?;
        }
    }
    let all = columns(records, &org, &input.project, &v.email).await?;
    let of = matching(&[("project", &input.project)]);
    for t in records.all(&org, "tasks", &of).await? {
        let at = stands(&all, &say(&t.values, "column"), &say(&t.values, "status"));
        let Some(at) = at else { continue };
        let status = if is_done(at) { "done" } else { "open" };
        if say(&t.values, "column") != at.id || say(&t.values, "status") != status {
            change(
                records,
                &v,
                &t,
                &[("column", json!(at.id)), ("status", json!(status))],
            )
            .await?;
        }
    }
    Ok(Json(json!({ "saved": true })))
}

async fn portfolio(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    v.must_own()?;
    Ok(Json(
        json!({ "projects": health::all(&s.records, &org).await? }),
    ))
}

// ── One task ─────────────────────────────────────────────────────────────────────────────────────────────────────────

async fn by_key(records: &Records, v: &Viewer, named: &str) -> ApiResult<RecordView> {
    let named = named.trim().to_uppercase();
    let of = matching(&[("key", &named)]);
    let found = records.all(&v.org, "tasks", &of);
    let missing = || ApiError::not_found("There is no task with this key, or it is not for you.");
    let task = found.await?.into_iter().next().ok_or_else(missing)?;
    let project = say(&task.values, "project");
    if v.all || may_work(records, &v.org, &project, &v.email).await? {
        Ok(task)
    } else {
        Err(missing())
    }
}

async fn ticket(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, named)): Path<(String, String)>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    let records = &s.records;
    let mut task = by_key(records, &v, &named).await?;
    let project = say(&task.values, "project");
    let all = columns(records, &org, &project, &v.email).await?;
    let of = |k: &str| matching(&[(k, &task.id)]);
    let parts = records.all(&org, "tasks", &of("epic")).await?;
    let comments = records.all(&org, "comments", &of("task")).await?;
    let mut said = Vec::new();
    for c in &comments {
        let name = records.staff().name_of(&say(&c.values, "author")).await?;
        let mut one = c.json();
        one["name"] = json!(name);
        said.push(one);
    }
    let module = records.module("tasks")?;
    let one = std::slice::from_mut(&mut task);
    records.with_refs(&org, module, one).await?;
    Ok(Json(json!({
        "task": task.json(), "comments": said, "parts": parts.iter().map(|t| card(t, &all)).collect::<Vec<_>>(),
        "columns": all.iter().map(|c| json!({ "id": c.id, "name": c.values["name"], "done": is_done(c) })).collect::<Vec<_>>(),
        "mayPlan": v.all,
    })))
}

#[derive(Deserialize)]
struct ShareInput {
    to: Vec<String>,
    #[serde(default)]
    note: String,
}

fn address(org: &str, named: &str) -> String {
    format!("{}/o/{org}/board/{named}", portal_url("tracker"))
}

/// An email about a task to colleagues, once each. Somebody outside the organization gets none.
async fn tell(
    records: &Records,
    org: &str,
    task: &Map<String, Value>,
    to: &[String],
    lines: (&str, Vec<String>),
    by: &str,
) -> ApiResult<usize> {
    let (subject, lines) = lines;
    let mut told: Vec<&String> = Vec::new();
    for email in to {
        if told.contains(&email) || !records.staff().is_staff(org, email).await? {
            continue;
        }
        told.push(email);
        let letter = Letter {
            kind: "task",
            to: email.clone(),
            name: records.staff().name_of(email).await?,
            subject: format!("{}: {subject}", say(task, "key")),
            lines: lines.clone(),
            button: Some(("Open the task", address(org, &say(task, "key")))),
            ..Letter::default()
        };
        mail::send(records, org, letter, by).await?;
    }
    Ok(told.len())
}

async fn share(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, named)): Path<(String, String)>,
    Json(input): Json<ShareInput>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    let task = by_key(&s.records, &v, &named).await?;
    let to: Vec<String> = input.to.iter().map(|e| e.trim().to_lowercase()).collect();
    if to.is_empty() || to.len() > SHARE || input.note.chars().count() > 1000 {
        return Err(ApiError::bad_request(
            "Choose up to 20 colleagues, and write at most 1,000 characters.",
        ));
    }
    let title = say(&task.values, "title");
    let mut lines = vec![format!("{} shares the task “{title}” with you.", v.name)];
    lines.extend(Some(input.note.trim().to_owned()).filter(|n| !n.is_empty()));
    let said = (title.as_str(), lines);
    let sent = tell(&s.records, &org, &task.values, &to, said, &v.email).await?;
    Ok(Json(json!({ "sent": sent })))
}

// ── Sprints ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Today where the organization is.
async fn today(records: &Records, org: &str) -> ApiResult<String> {
    let zone = zone::of_org(&records.db, org).await?;
    let zone = zone::first_known(&records.db, &[&zone]).await?;
    Ok(zone::local(&records.db, &zone, now()).await?.day)
}

async fn sprint_start(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    v.must_own()?;
    let sprint = live(&s.records, &org, "sprints", &id).await?;
    let project = say(&sprint.values, "project");
    let active = matching(&[("project", &project), ("status", "active")]);
    if say(&sprint.values, "status") != "planned"
        || !s.records.all(&org, "sprints", &active).await?.is_empty()
    {
        return Err(clash(
            "Complete the active sprint of this project first. A completed sprint does not start again.",
        ));
    }
    let mut values = sprint.values.clone();
    values.insert("status".into(), json!("active"));
    if say(&values, "startDate").is_empty() {
        values.insert("startDate".into(), json!(today(&s.records, &org).await?));
    }
    let by = Actor::person(&v.email);
    let done = save(&s.records, &org, "sprints", &sprint, &values, &by).await?;
    Ok(Json(json!({ "sprint": plain(&done) })))
}

#[derive(Deserialize)]
struct CompleteInput {
    /// Where unfinished tasks go: a planned sprint of the project, or nothing for the backlog.
    #[serde(default)]
    to: String,
}

async fn sprint_complete(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<CompleteInput>,
) -> Answer {
    let v = Viewer::of(&s, &headers, &org).await?;
    v.must_own()?;
    let records = &s.records;
    let sprint = live(records, &org, "sprints", &id).await?;
    if say(&sprint.values, "status") != "active" {
        return Err(clash("Only the active sprint can be completed."));
    }
    let to = if input.to.is_empty() {
        Value::Null
    } else {
        let next = live(records, &org, "sprints", &input.to).await?;
        let fits = next.values.get("project") == sprint.values.get("project");
        if !fits || say(&next.values, "status") != "planned" {
            return Err(wrong("to", "Choose a planned sprint of the same project."));
        }
        json!(next.id)
    };
    let of = matching(&[("sprint", &id)]);
    let tasks = records.all(&org, "tasks", &of).await?;
    let (done, left): (Vec<_>, Vec<_>) = tasks
        .iter()
        .partition(|t| say(&t.values, "status") == "done");
    let points = |all: &[&RecordView]| all.iter().map(|t| number(&t.values, "points")).sum::<f64>();
    let mut values = sprint.values.clone();
    values.insert("status".into(), json!("completed"));
    values.insert("pointsDone".into(), json!(points(&done)));
    values.insert("pointsPlanned".into(), json!(points(&done) + points(&left)));
    let by = Actor::person(&v.email);
    save(records, &org, "sprints", &sprint, &values, &by).await?;
    for t in &left {
        change(records, &v, t, &[("sprint", to.clone())]).await?;
    }
    Ok(Json(json!({ "moved": left.len(), "done": done.len() })))
}

// ── Emails ───────────────────────────────────────────────────────────────────────────────────────────────────────────

pub fn hears(kind: &str) -> bool {
    kind == COMMENTS || matches!(kind, "tracker.tasks.created" | "tracker.tasks.updated")
}

fn others(all: &[String], actor: &str) -> Vec<String> {
    let kept = all.iter().map(|e| e.trim().to_lowercase());
    kept.filter(|e| !e.is_empty() && !e.eq_ignore_ascii_case(actor))
        .collect()
}

/// The portal's own events: a task has a new person, is done, or somebody wrote under it.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let values = ev.data["values"].as_object().cloned().unwrap_or_default();
    let who = records.staff().name_of(&ev.actor).await?;
    if ev.kind == COMMENTS {
        let Some(task) = records.get(org, "tasks", &say(&values, "task")).await? else {
            return Ok(());
        };
        let mut to = vec![say(&task.values, "assignee"), say(&task.values, "reporter")];
        let of = matching(&[("task", &task.id)]);
        let before = records.all(org, "comments", &of).await?;
        to.extend(before.iter().map(|c| say(&c.values, "author")));
        let title = say(&task.values, "title");
        let words: String = say(&values, "text").chars().take(500).collect();
        let lines = (title.as_str(), vec![format!("{who} wrote:"), words]);
        tell(
            records,
            org,
            &task.values,
            &others(&to, &ev.actor),
            lines,
            &ev.actor,
        )
        .await?;
        return Ok(());
    }
    let changed = |k: &str| {
        let all = ev.data["changed"].as_array();
        all.is_some_and(|a| a.iter().any(|c| c == k))
    };
    let title = say(&values, "title");
    if changed("assignee") {
        let to = others(&[say(&values, "assignee")], &ev.actor);
        let lines = (
            title.as_str(),
            vec![format!("{who} gave you the task “{title}”.")],
        );
        tell(records, org, &values, &to, lines, &ev.actor).await?;
    }
    if ev.kind.ends_with("updated") && changed("status") && say(&values, "status") == "done" {
        let to = [say(&values, "assignee"), say(&values, "reporter")];
        let lines = (
            title.as_str(),
            vec![format!("{who} finished the task “{title}”.")],
        );
        tell(
            records,
            org,
            &values,
            &others(&to, &ev.actor),
            lines,
            &ev.actor,
        )
        .await?;
    }
    Ok(())
}

/// One email a morning to everybody with open tasks that are due today or late.
async fn remind_org(records: &Records, org: &str) -> ApiResult<()> {
    let running: Vec<String> = open(records, org, "projects")
        .await?
        .iter()
        .map(|p| text(p, "_id"))
        .collect();
    let usual = zone::of_org(&records.db, org).await?;
    let mut theirs: BTreeMap<String, Vec<Document>> = BTreeMap::new();
    for t in open(records, org, "tasks").await? {
        let v = values(&t);
        let who = text(&v, "assignee").to_lowercase();
        if !who.is_empty()
            && !text(&v, "dueDate").is_empty()
            && running.contains(&text(&v, "project"))
        {
            theirs.entry(who).or_default().push(v);
        }
    }
    let mut zones: HashMap<String, zone::Local> = HashMap::new();
    for (who, mut tasks) in theirs {
        let own = people::find(records, org, &who).await?.map(|g| g.zone);
        let own = own.filter(|z| z != "UTC").unwrap_or_else(|| usual.clone());
        let at = zone::first_known(&records.db, &[&own]).await?;
        if !zones.contains_key(&at) {
            let local = zone::local(&records.db, &at, now()).await?;
            zones.insert(at.clone(), local);
        }
        let Some(local) = zones.get(&at).filter(|l| l.hour() >= MORNING) else {
            continue;
        };
        tasks.retain(|v| text(v, "dueDate") <= local.day);
        if tasks.is_empty() || !records.staff().is_staff(org, &who).await? {
            continue;
        }
        let once = doc! { "_id": key(org, &who, &format!("due|{}", local.day)), "org": org, "at": DateTime::now() };
        if !insert_once(&records.db, SENT, once).await? {
            continue;
        }
        tasks.sort_by_key(|v| text(v, "dueDate"));
        let rows: Vec<Vec<String>> = tasks
            .iter()
            .map(|v| {
                vec![
                    format!("{} {}", text(v, "key"), text(v, "title")),
                    text(v, "dueDate"),
                ]
            })
            .collect();
        let letter = Letter {
            kind: "task",
            to: who.clone(),
            name: records.staff().name_of(&who).await?,
            subject: format!("{} of your tasks are due", rows.len()),
            lines: vec!["These tasks of yours are due today or late:".into()],
            table: mail::table(&["Task", "Due"], &rows),
            button: Some((
                "Open the board",
                format!("{}/o/{org}/board", portal_url("tracker")),
            )),
        };
        mail::send(records, org, letter, &who).await?;
    }
    Ok(())
}

pub async fn remind(records: &Records) -> Result<(), String> {
    for org in schedule::orgs(records).await? {
        if let Err(e) = remind_org(records, &org).await {
            tracing::warn!(org, error = %e.message, "reminders of due tasks not sent");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_has_letters_for_its_keys() {
        assert_eq!(prefix("Website", ""), "WEBS");
        assert_eq!(prefix("New web shop for Acme Ltd", ""), "NWSF");
        assert_eq!(prefix("Website", "web-1"), "WEB1");
        assert_eq!(prefix("वेबसाइट", ""), "T");
    }
}
