//! Projects and tasks people choose in the app.

use crate::settings;
use crate::store::text;
use crate::tickets;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::tenancy::MEMBERS;
use portal_engine::values::{FieldErrors, is_email};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The addresses in the "Who can choose it" field, one per line (commas work too).
pub fn people(field: &str) -> Vec<String> {
    field
        .split([',', ';', '\n', '\r', ' '])
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
}

pub fn values(d: &Document) -> Document {
    d.get_document("values").cloned().unwrap_or_default()
}

pub async fn open(records: &Records, org: &str, module: &str) -> ApiResult<Vec<Document>> {
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": "open" };
    let rows = records
        .coll(module)
        .find(filter)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .limit(2000)
        .await?;
    Ok(rows.try_collect().await?)
}

/// People may leave the `#` of a colour out; the app always gets it.
fn colour(typed: &str) -> String {
    match typed.trim_start_matches('#') {
        "" => String::new(),
        digits => format!("#{digits}"),
    }
}

fn may_choose(project: &Document, email: &str) -> bool {
    let only = people(&text(&values(project), "people"));
    only.is_empty() || only.iter().any(|e| e == email)
}

/// `GET /api/device/projects`: what this person may choose now, their own tasks first, and a version that changes with
/// it. Whose the other tasks are is not said.
pub async fn choices(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let mut tasks = open(records, org, "tasks").await?;
    let mine = |t: &Document| text(&values(t), "assignee").eq_ignore_ascii_case(email);
    tasks.sort_by_key(|t| !mine(t));
    let tasks_of = |id: &str| -> Vec<Value> {
        let of = tasks.iter().filter(|t| text(&values(t), "project") == id);
        of.map(|t| json!({ "id": text(t, "_id"), "title": text(&values(t), "title"), "mine": mine(t) }))
            .collect()
    };
    let row = |p: &Document| {
        let (id, v) = (text(p, "_id"), values(p));
        json!({
            "id": id, "name": text(&v, "name"), "code": text(&v, "code"), "client": text(&v, "client"),
            "color": colour(&text(&v, "color")), "tasks": tasks_of(&id),
        })
    };
    let projects = open(records, org, "projects").await?;
    let mut projects: Vec<Value> = projects
        .iter()
        .filter(|p| may_choose(p, email))
        .map(row)
        .collect();
    projects.sort_by_key(|p| {
        let name = p["name"].as_str().unwrap_or_default().to_lowercase();
        (p["tasks"][0]["mine"] != true, name)
    });
    let fallback = settings::read(records, org).await?.0.default_project;
    let fallback = Some(fallback).filter(|f| projects.iter().any(|p| p["id"] == f.as_str()));
    let mut all = json!({ "projects": projects, "defaultProject": fallback });
    all["version"] = json!(format!("p_{}", &token_hash(&all.to_string())[..12]));
    Ok(all)
}

/// What the records of a module are called, also those in the trash.
pub async fn called(
    records: &Records,
    org: &str,
    module: &str,
    title: &str,
) -> ApiResult<HashMap<String, String>> {
    let all = records.coll(module);
    let rows = all.find(doc! { "orgId": org }).limit(10_000).await?;
    let rows: Vec<Document> = rows.try_collect().await?;
    let name = |d: &Document| (text(d, "_id"), text(&values(d), title));
    Ok(rows.iter().map(name).collect())
}

/// What a session is about, kept with its names so that it reads the same after a project is gone.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub project: String,
    pub project_name: String,
    pub task: String,
    pub task_title: String,
}

async fn one(
    records: &Records,
    org: &str,
    module: &str,
    id: Option<&str>,
) -> ApiResult<Option<Document>> {
    let Some(id) = id.filter(|i| !i.is_empty()) else {
        return Ok(None);
    };
    let filter = doc! { "_id": id, "orgId": org, "deletedAt": Bson::Null, "values.status": "open" };
    Ok(records.coll(module).find_one(filter).await?)
}

/// Is it an open project of the organization?
pub async fn is_open(records: &Records, org: &str, id: &str) -> ApiResult<bool> {
    Ok(one(records, org, "projects", Some(id)).await?.is_some())
}

/// The open projects by name, for the settings.
pub async fn open_names(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let rows = open(records, org, "projects").await?;
    let row = |p: &Document| json!({ "id": text(p, "_id"), "name": text(&values(p), "name") });
    let mut all: Vec<Value> = rows.iter().map(row).collect();
    all.sort_by_key(|p| p["name"].as_str().unwrap_or_default().to_lowercase());
    Ok(all)
}

/// The chosen project and task. One that is closed, gone or not for this person leaves the time to the organization's
/// default project, or without one.
pub async fn chosen(
    records: &Records,
    org: &str,
    email: &str,
    project: Option<&str>,
    task: Option<&str>,
) -> ApiResult<Chosen> {
    let mut found = one(records, org, "projects", project).await?;
    found = found.filter(|p| may_choose(p, email));
    if found.is_none() {
        let fallback = settings::read(records, org).await?.0.default_project;
        found = one(records, org, "projects", Some(&fallback)).await?;
        found = found.filter(|p| may_choose(p, email));
    }
    let Some(p) = found else {
        return Ok(Chosen::default());
    };
    let mut out = Chosen {
        project: text(&p, "_id"),
        project_name: text(&values(&p), "name"),
        ..Chosen::default()
    };
    let task = one(records, org, "tasks", task)
        .await?
        .filter(|t| text(&values(t), "project") == out.project);
    if let Some(t) = task {
        (out.task, out.task_title) = (text(&t, "_id"), text(&values(&t), "title"));
    }
    Ok(out)
}

/// Lists everybody reads and only owners and admins change.
const SHARED: [&str; 4] = ["projects", "sprints", "milestones", "days-off"];

async fn is_member(records: &Records, org: &str, email: &str) -> ApiResult<bool> {
    let who = doc! { "org": org, "email": email.to_lowercase(), "role": "member" };
    let members = records.db.collection::<Document>(MEMBERS);
    Ok(members.find_one(who).await?.is_some())
}

/// Plain members work on the tasks of the projects they may choose; owners and admins on all of them.
pub async fn may_work(records: &Records, org: &str, project: &str, email: &str) -> ApiResult<bool> {
    let found = doc! { "_id": project, "orgId": org };
    let p = records.coll("projects").find_one(found).await?;
    Ok(p.is_some_and(|p| may_choose(&p, &email.to_lowercase()))
        || !is_member(records, org, email).await?)
}

/// Keeps plain members from changing the lists of the whole organization, and checks who may choose a project.
pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    let person = matches!(draft.via, Via::Api | Via::Workflow);
    if person
        && SHARED.contains(&draft.module.as_str())
        && is_member(records, &draft.org, &draft.actor).await?
    {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can change this list.",
        ));
    }
    if draft.module == "tasks" && matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        let who = draft.text("assignee").trim().to_lowercase();
        let found = doc! { "_id": draft.text("project"), "orgId": &draft.org };
        let project = records.coll("projects").find_one(found).await?;
        if !who.is_empty() && project.is_some_and(|p| !may_choose(&p, &who)) {
            let mut fields = FieldErrors::new();
            let why = "This project is not for them. Add them to its “Who can choose it” first.";
            fields.insert("assignee".into(), why.into());
            return Err(ApiError::invalid(fields));
        }
    }
    if draft.module == "projects" && matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        let wrong = people(draft.text("people"))
            .into_iter()
            .find(|e| !is_email(e));
        if let Some(wrong) = wrong {
            let mut fields = FieldErrors::new();
            fields.insert(
                "people".into(),
                format!("“{wrong}” is not an email address."),
            );
            return Err(ApiError::invalid(fields));
        }
    }
    if matches!(draft.module.as_str(), "tasks" | "sprints" | "comments") {
        tickets::before_write(records, draft, person).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_always_has_its_hash_sign() {
        assert_eq!(
            [colour("#1565c0"), colour("1565c0"), colour("")],
            ["#1565c0", "#1565c0", ""]
        );
    }

    #[test]
    fn reads_addresses_however_they_are_parted() {
        assert_eq!(
            people("A@x.test\nb@x.test, c@x.test;\r\n"),
            ["a@x.test", "b@x.test", "c@x.test"]
        );
        assert!(people(" \n").is_empty());
    }
}
