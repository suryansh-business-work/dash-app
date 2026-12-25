//! MCP tools of caller ID, phone (SIM) calls, incoming calls, calling from the browser, AI calls and call workflows.
//! Placing an AI call reaches a real person, so it also needs `confirm: true`.

use crate::leads::ai_calls::{self, StartAiCall};
use crate::leads::answering;
use crate::leads::call_workflows::{self, WorkflowInput};
use crate::leads::calling::{self, DeviceCall};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NumberArgs {
    /// A phone number, written any way.
    pub number: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutcomeArgs {
    /// The incoming call's log id.
    pub id: String,
    /// ANSWERED or MISSED.
    pub outcome: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Id {
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveArgs {
    /// The workflow to change; none: a new one.
    pub id: Option<String>,
    pub workflow: WorkflowInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewArgs {
    /// The workflow.
    pub id: String,
    /// The lead whose live data it reads.
    pub lead: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "crm_caller_lookup",
            "Caller ID: the leads (at most five, newest first) that have a phone number, with status, city, type and assignee.",
            |call: ToolCall, a: NumberArgs| async move { calling::lookup(&call.state.records, &call.org, &a.number).await },
        ),
        McpTool::write(
            "crm_log_phone_call",
            "Logs a call made or taken on the agent's own phone (SIM) on the lead that has the number (or the lead given), once per clientCallId.",
            |call: ToolCall, a: DeviceCall| async move {
                calling::log_device(&call.state.records, &call.org, &a, &call.actor.email).await
            },
        ),
        McpTool::write(
            "crm_incoming_call_outcome",
            "Says what became of an incoming call that rang: ANSWERED or MISSED.",
            |call: ToolCall, a: OutcomeArgs| async move {
                calling::incoming_outcome(&call.state.records, &call.org, &a.id, &a.outcome, &call.actor.email).await
            },
        ),
        McpTool::read(
            "crm_browser_calling",
            "Whether the caller can talk from the browser now (calling switched on for them in Integrations), and why not.",
            |call: ToolCall, _: NoArgs| async move {
                let mut v = calling::browser_token(&call.state.records, &call.org, &call.actor.email).await;
                v["token"] = serde_json::Value::Null;
                Ok::<_, portal_engine::error::ApiError>(v)
            },
        ),
        McpTool::write(
            "crm_start_ai_call",
            "Places an AI voice call to a lead through the organization's AI voice agent connection: the goal and/or a call prompt, and the active workflows. Ask the user first.",
            |call: ToolCall, a: StartAiCall| async move {
                ai_calls::start(&call.state.records, &call.org, &a, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_refresh_ai_call",
            "Asks how an AI call is going and writes its status, recording link, transcript and summary on the log.",
            |call: ToolCall, a: Id| async move { ai_calls::refresh(&call.state.records, &call.org, &a.id, &call.actor.email).await },
        ),
        McpTool::read(
            "crm_get_ai_answering",
            "When the AI agent takes the organization's incoming calls (never, unanswered, always), what it says, the number that rings it and the revision.",
            |call: ToolCall, _: NoArgs| async move { answering::view(&call.state.records, &call.org).await },
        ),
        McpTool::write(
            "crm_save_ai_answering",
            "Chooses when the AI agent takes incoming calls and what it says. With always no person's phone rings, so ask first. Owners and admins only.",
            |call: ToolCall, a: answering::Choice| async move {
                if call.person.as_ref().is_some_and(|p| !p.manages()) {
                    return Err(portal_engine::error::ApiError::forbidden("Only the organization's owners and admins can change CRM settings."));
                }
                answering::save(&call.state.records, &call.org, &a, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::read(
            "crm_call_workflows",
            "Every AI call workflow with its steps and branches, active first.",
            |call: ToolCall, _: NoArgs| async move { call_workflows::list(&call.state.records, &call.org).await },
        ),
        McpTool::write(
            "crm_save_call_workflow",
            "Creates or changes an AI call workflow (steps: start, say, ask, data, condition, action, end; branches with conditions).",
            |call: ToolCall, a: SaveArgs| async move {
                let (r, org, by) = (&call.state.records, &call.org, &call.actor.email);
                match a.id.as_deref() {
                    Some(id) => call_workflows::update(r, org, id, &a.workflow, by).await,
                    None => call_workflows::create(r, org, &a.workflow, by).await,
                }
            },
        ),
        McpTool::write(
            "crm_delete_call_workflow",
            "Deletes an AI call workflow.",
            |call: ToolCall, a: Id| async move { call_workflows::delete(&call.state.records, &call.org, &a.id).await },
        )
        .confirmed(),
        McpTool::read(
            "crm_preview_call_workflow",
            "What the AI reads about a workflow on a call with this lead, with the lead's live data.",
            |call: ToolCall, a: PreviewArgs| async move {
                call_workflows::preview(&call.state.records, &call.org, &a.id, &a.lead, &call.actor.email).await
            },
        ),
    ]
}
