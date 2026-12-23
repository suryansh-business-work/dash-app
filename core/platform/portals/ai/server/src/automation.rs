//! Automation flows at work: checking a drawn flow, saving it, switching it on and walking it against a sample
//! message. What a flow may hold and how it runs is in `flows`.

use crate::desk::{Desk, bad_field, now_iso, obj, refuse};
use crate::flows::{self, Graph, TestInput};
use crate::util::{num, text, text_or};
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct GraphInput {
    pub graph: Graph,
    #[serde(default)]
    pub trigger: Option<String>,
}

fn channel_of(flow: &RecordView) -> String {
    text(&flow.values, "channel").unwrap_or_else(|| "whatsapp".into())
}

fn issues_of(flow: &RecordView, graph: &Graph) -> Vec<flows::Issue> {
    flows::validate(&channel_of(flow), &text_or(&flow.values, "trigger"), graph)
}

pub fn graph_of(flow: &RecordView) -> ApiResult<Graph> {
    Graph::parse(&text_or(&flow.values, "graph")).map_err(refuse)
}

impl Desk {
    async fn flow(&self) -> ApiResult<RecordView> {
        self.one("flows", "flow").await
    }

    pub async fn check_flow(&self) -> ApiResult<Value> {
        let flow = self.flow().await?;
        let channel = channel_of(&flow);
        let graph = graph_of(&flow)?;
        Ok(json!({
            "issues": issues_of(&flow, &graph),
            "live": flows::live_issues(&graph),
            "kinds": flows::kinds_for(&channel),
            "triggers": flows::triggers_for(&channel),
        }))
    }

    /// Save a drawn graph with its issue count. A flow that is on and now has issues is paused, so it never runs
    /// broken.
    pub async fn save_graph(&self, input: GraphInput) -> ApiResult<Value> {
        let flow = self.flow().await?;
        if input.graph.nodes.len() > flows::MAX_NODES {
            return Err(refuse("A flow has at most 60 steps"));
        }
        let mut values =
            obj(json!({ "graph": serde_json::to_string(&input.graph).unwrap_or_default() }));
        if let Some(t) = input.trigger {
            values.insert("trigger".into(), t.into());
        }
        let mut probe = flow.clone();
        probe.values.extend(values.clone());
        let issues = issues_of(&probe, &input.graph);
        values.insert("issues".into(), issues.len().into());
        if !issues.is_empty() && text_or(&flow.values, "status") == "active" {
            values.insert("status".into(), "paused".into());
        }
        let saved = self.patch("flows", &flow, values).await?;
        Ok(json!({ "flow": saved.json(), "issues": issues }))
    }

    pub async fn set_flow_status(&self, status: &str) -> ApiResult<RecordView> {
        if !["draft", "active", "paused"].contains(&status) {
            return Err(bad_field("status", "Pick draft, active or paused."));
        }
        let flow = self.flow().await?;
        let issues = issues_of(&flow, &graph_of(&flow)?);
        if status == "active" && !issues.is_empty() {
            let mut e = refuse("Fix the flow's problems before you switch it on.");
            e.extra = Some(("issues", json!(issues)));
            return Err(e);
        }
        let mut change = obj(json!({ "status": status, "issues": issues.len() }));
        if status == "active" {
            change.insert("runsAs".into(), self.email.clone().into());
        }
        self.patch("flows", &flow, change).await
    }

    /// A test run: walks the flow against a sample message and keeps the transcript as a test run record. Nothing is
    /// sent and no model is called.
    /// What the flow builder offers in its lists: templates, numbers, mailboxes and library prompts.
    pub async fn flow_options(&self) -> ApiResult<Value> {
        crate::inbound::options(&self.records, &self.org).await
    }

    pub async fn test_flow(&self, input: &TestInput) -> ApiResult<Value> {
        if input.text.trim().is_empty() {
            return Err(bad_field("text", "Write the test message."));
        }
        let flow = self.flow().await?;
        let run = flows::simulate(&graph_of(&flow)?, input);
        let now = now_iso();
        let filled = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
        let (name, phone, email) = (
            filled(&input.contact_name),
            filled(&input.contact_phone),
            filled(&input.contact_email),
        );
        let contact = name
            .as_deref()
            .or(phone.as_deref())
            .or(email.as_deref())
            .unwrap_or("test contact");
        let values = obj(json!({
            "title": format!("Test: {} with {contact}", text_or(&flow.values, "name")),
            "flow": flow.id,
            "mode": "test",
            "status": run.status,
            "channel": text(&flow.values, "channel"),
            "contactName": name,
            "contactEmail": email,
            "contactPhone": phone,
            "message": input.text.trim(),
            "steps": run.steps.len(),
            "transcript": serde_json::to_string(&run.steps).unwrap_or_default(),
            "error": run.error,
            "finishedAt": (run.status != "waiting-reply").then_some(&now),
        }));
        let saved = self.create("flow-runs", &values).await?;
        let runs = num(&flow.values, "runCount").unwrap_or(0.0) + 1.0;
        let change = json!({ "runCount": runs, "lastRunAt": now });
        self.patch("flows", &flow, obj(change)).await?;
        Ok(json!({ "run": run, "record": saved.json() }))
    }
}
