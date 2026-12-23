//! Workflow steps in a call's timeline. When a workflow run that was started for a call ends, its outcome becomes a
//! line of that call's events. The run says which call it is about in `call`: the call's id, the id Integrations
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
    let source = format!("workflows.runs:{run}:{status}");
    if records
        .find_by_source(&ev.org_id, "call-events", &source)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let line = json!({
        "message": message, "call": call.id, "kind": "workflow", "level": level, "workflow": text(values, "workflow"), "run": run,
        "data": json!({ "status": status, "steps": values.get("steps"), "error": text(values, "error") }).to_string().chars().take(routes::BODY_MAX).collect::<String>(),
    });
    let actor = Actor::person("workflows@communications");
    records
        .create(
            &ev.org_id,
            "call-events",
            line.as_object().unwrap_or(&empty),
            Some(source),
            &actor,
        )
        .await?;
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
