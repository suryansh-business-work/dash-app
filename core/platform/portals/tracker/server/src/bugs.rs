//! A ticket out of a bug of the Tests portal. Tests asks (`tests.ticket-requests.created`) and names the bug; the board
//! of the project of the same name gets a ticket of the type Bug, and a project is made when there is none. The ticket
//! keeps the bug in its `source`, so the ordinary events of tasks tell Tests its key and when it is done.

use crate::projects;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

pub const WANTED: &str = "tests.ticket-requests.created";

/// The first letters of a text, as many as a field holds.
fn cut(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

fn priority(severity: &str) -> &'static str {
    match severity {
        "critical" => "highest",
        "high" => "high",
        "low" => "low",
        _ => "medium",
    }
}

/// The open project of this name, made when there is none.
async fn project_of(records: &Records, org: &str, name: &str, by: &Actor) -> ApiResult<String> {
    let name = match name.trim() {
        "" => "Bugs".to_owned(),
        named => cut(named, 180),
    };
    for p in projects::open_names(records, org).await? {
        let same = p["name"].as_str().map(str::to_lowercase) == Some(name.to_lowercase());
        if let Some(id) = p["id"].as_str().filter(|_| same) {
            return Ok(id.to_owned());
        }
    }
    let values = json!({ "name": name, "status": "open" });
    let values = values.as_object().cloned().unwrap_or_default();
    Ok(records.create(org, "projects", &values, None, by).await?.id)
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let source = ev.data["source"].as_str().unwrap_or_default();
    let bug = &ev.data["values"];
    let said = |k: &str| bug[k].as_str().unwrap_or_default();
    if ev.source != "tests" || !source.starts_with("tests.bugs:") || said("title").is_empty() {
        return Ok(());
    }
    if records
        .find_by_source(org, "tasks", source)
        .await?
        .is_some()
    {
        return Ok(()); // one bug has one ticket, however often it is asked for
    }
    let by = Actor {
        email: ev.actor.clone(),
        hops: ev.hops + 1,
    };
    let project = project_of(records, org, said("project"), &by).await?;
    let mut title = cut(said("title"), 170);
    let twin = json!({ "project": project, "title": title });
    let twin: Map<String, Value> = twin.as_object().cloned().unwrap_or_default();
    if !records.all(org, "tasks", &twin).await?.is_empty() {
        // A board has no two tickets of one name.
        let end: String = source.chars().skip(source.chars().count() - 6).collect();
        title = format!("{title} ({end})");
    }
    let values = json!({
        "title": title, "project": project, "status": "open", "type": "bug", "priority": priority(said("severity")),
        "assignee": said("assignee"), "link": said("link"), "notes": cut(said("description"), 4500),
    });
    let values = values.as_object().cloned().unwrap_or_default();
    let mut draft = Draft {
        org: org.to_owned(),
        module: "tasks".into(),
        via: Via::Reaction,
        kind: WriteKind::Create,
        actor: by.email.clone(),
        current: None,
        values: values.clone(),
    };
    if projects::before_write(records, &mut draft).await.is_err() {
        // Whoever has the bug may not be on the project's list: the ticket comes without them.
        draft.values = values;
        draft.values.remove("assignee");
        projects::before_write(records, &mut draft).await?;
    }
    let source = Some(source.to_owned());
    records
        .create(org, "tasks", &draft.values, source, &by)
        .await?;
    Ok(())
}
