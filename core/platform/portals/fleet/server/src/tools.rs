//! MCP tools: dispatch for AI apps, with the same rules and answers as the team's pages.

use crate::jobs::{self, NewJob, Source};
use crate::ride::{self, By, Proof};
use crate::{dispatch, public};
use portal_engine::kit::must;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct None_ {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct One {
    /// Id of the job.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Assign {
    /// Id of the job.
    id: String,
    /// Id of the rider; empty takes the job back.
    #[serde(default)]
    rider: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Finish {
    /// Id of the stop.
    id: String,
    proof: Proof,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settle {
    /// Id of the rider.
    rider: String,
    /// Cash the rider hands in now.
    cash_in: f64,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("fleet_board", "Deliveries under way, those closed in the last twelve hours, and riders with what they do.", |c: ToolCall, _: None_| async move {
            jobs::board(&c.state.records, &c.org).await
        })
        .for_members(),
        McpTool::read("fleet_job", "A delivery with its stops and offers.", |c: ToolCall, a: One| async move {
            jobs::page(&c.state.records, &c.org, &a.id, false).await
        })
        .for_members(),
        McpTool::read("fleet_track", "How a delivery stands, as its customer sees it.", |c: ToolCall, a: One| async move {
            let job = must(&c.state.records, &c.org, "jobs", &a.id).await?;
            public::shown(&c.state.records, &c.org, &job).await
        })
        .for_members(),
        McpTool::read("fleet_quote", "What a delivery would cost and how long it takes.", |c: ToolCall, j: NewJob| async move {
            jobs::quote(&c.state.records, &c.org, &j).await
        })
        .for_members(),
        McpTool::write("fleet_deliver", "Make a delivery job: a pickup, then one drop or more.", |c: ToolCall, j: NewJob| async move {
            let job = jobs::create(&c.state.records, &c.org, &j, Source::default(), &c.actor).await?;
            jobs::page(&c.state.records, &c.org, &job.id, false).await
        })
        .for_members(),
        McpTool::write("fleet_assign", "Give a job to a rider, or take it back.", |c: ToolCall, a: Assign| async move {
            Ok::<Value, _>(dispatch::assign(&c.state.records, &c.org, &a.id, &a.rider, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("fleet_cancel", "Call a delivery off, before the rider has the goods.", |c: ToolCall, a: One| async move {
            let why = c.reason.clone().unwrap_or_default().chars().take(200).collect::<String>();
            Ok::<Value, _>(jobs::cancel(&c.state.records, &c.org, &a.id, &why, false, &c.actor).await?.json())
        })
        .for_members()
        .confirmed(),
        McpTool::write("fleet_again", "Send a delivery that failed out again.", |c: ToolCall, a: One| async move {
            Ok::<Value, _>(jobs::again(&c.state.records, &c.org, &a.id, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("fleet_finish_stop", "Say for the rider that a stop is done or failed.", |c: ToolCall, f: Finish| async move {
            Ok::<Value, _>(ride::finish(&c.state.records, &c.org, &f.id, &f.proof, By::Team, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("fleet_settle", "Settle with a rider: what they earned is to be paid, and the cash they hand in is taken off.", |c: ToolCall, s: Settle| async move {
            Ok::<Value, _>(ride::settle(&c.state.records, &c.org, &s.rider, s.cash_in, &c.actor).await?.json())
        })
        .confirmed(),
    ]
}
