//! Workflow steps in a call's timeline. When a workflow run that was started for a call ends, each of its steps and its
//! outcome become lines of that call's events. The run says which call it is about in `call`: the call's id, the id Integrations
//! gave it, or the carrier's reference. A workflow can also write a `workflow` line itself with a record action.

use crate::routes;
use crate::rules::text;
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};

pub const EVENT: &str = "workflows.runs.updated";

/// What a finished run says, with how bad it is: (line, level). A run still going says nothing.
pub fn line(values: &Map<String, Value>) -> Option<(String, &'static str)> {
    let name = Some(text(values, "name"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "A workflow".into());
    let steps = values.get("steps").and_then(Value::as_u64).unwrap_or(0);
    let of = |n: u64| {
        if n == 1 {
            "1 step".to_owned()
        } else {
            format!("{n} steps")
        }
    };
    match text(values, "status").as_str() {
        "succeeded" => Some((
            format!("Workflow “{name}” finished ({})", of(steps)),
            "info",
        )),
        "failed" => {
            let why = text(values, "error");
            let why = if why.is_empty() {
                "no reason given".to_owned()
            } else {
                why
            };
            Some((
                format!("Workflow “{name}” failed: {why}")
                    .chars()
                    .take(200)
                    .collect(),
                "error",
            ))
        }
        _ => None,
    }
}

/// What one step of a run did; one that is not over says nothing.
fn step_line(step: &Value) -> Option<(String, &'static str)> {
    let t = |k: &str| step[k].as_str().unwrap_or_default().trim();
    let name = [t("title"), t("key")].into_iter().find(|n| !n.is_empty())?;
    let (said, level) = match (t("status"), t("error")) {
        ("succeeded", _) => (format!("Step “{name}” done"), "info"),
        ("failed", "") => (format!("Step “{name}” failed"), "warn"),
        ("failed", why) => (format!("Step “{name}” failed: {why}"), "warn"),
        _ => return None,
    };
    Some((said.chars().take(200).collect(), level))
}

async fn call_of(records: &Records, org: &str, who: &str) -> ApiResult<Option<RecordView>> {
    if let Some(call) = records.get(org, "calls", who).await? {
        return Ok(Some(call));
    }
    if let Some(call) = records
        .find_by_source(org, "calls", &format!("integrations.deliveries:{who}"))
        .await?
    {
        return Ok(Some(call));
    }
    let found = records
        .coll("calls")
        .find_one(doc! { "orgId": org, "deletedAt": Bson::Null, "values.reference": who })
        .await?;
    Ok(found.as_ref().map(RecordView::from_doc))
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let values = ev.data["values"].as_object().unwrap_or(&empty);
    let who = text(values, "call");
    let Some((message, level)) = line(values).filter(|_| !who.is_empty()) else {
        return Ok(());
    };
    let Some(call) = call_of(records, &ev.org_id, &who).await? else {
        return Ok(());
    };
    let run = ev.data["id"].as_str().unwrap_or_default();
    let status = text(values, "status");
    let mut lines: Vec<(String, String, &str, Value)> = Vec::new();
    for step in values
        .get("path")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let t = |k: &str| step[k].as_str().unwrap_or_default();
        lines.extend(step_line(step).map(|(message, level)| {
            let about = json!({ "status": t("status"), "step": t("key"), "error": t("error") });
            (format!("step:{}", t("key")), message, level, about)
        }));
    }
    let about =
        json!({ "status": status, "steps": values.get("steps"), "error": text(values, "error") });
    lines.push((status, message, level, about));
    let actor = Actor::person("workflows@communications");
    for (what, message, level, about) in lines {
        let source = format!("workflows.runs:{run}:{what}");
        let known = records.find_by_source(&ev.org_id, "call-events", &source);
        if known.await?.is_some() {
            continue;
        }
        let line = json!({
            "message": message, "call": call.id, "kind": "workflow", "level": level, "workflow": text(values, "workflow"), "run": run,
            "data": about.to_string().chars().take(routes::BODY_MAX).collect::<String>(),
        });
        let line = line.as_object().unwrap_or(&empty);
        records
            .create(&ev.org_id, "call-events", line, Some(source), &actor)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_run_makes_a_line_and_a_running_one_none() {
        let run = |v: Value| v.as_object().cloned().unwrap();
        assert_eq!(
            line(&run(
                json!({ "name": "Follow up", "status": "succeeded", "steps": 3 })
            )),
            Some(("Workflow “Follow up” finished (3 steps)".into(), "info"))
        );
        assert_eq!(
            line(&run(json!({ "status": "succeeded", "steps": 1 }))),
            Some(("Workflow “A workflow” finished (1 step)".into(), "info"))
        );
        assert_eq!(
            line(&run(json!({ "name": "X", "status": "failed" }))),
            Some(("Workflow “X” failed: no reason given".into(), "error"))
        );
        assert_eq!(
            line(&run(
                json!({ "name": "X", "status": "failed", "error": "No answer" })
            ))
            .unwrap()
            .0,
            "Workflow “X” failed: No answer"
        );
        assert_eq!(
            line(&run(json!({ "name": "X", "status": "running" }))),
            None
        );
    }
}
