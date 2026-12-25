//! MCP tools: the apps for AI apps, with the same rules as the team's page. A yes to a release stays with people.

use crate::builds::{self, NewBuild};
use crate::desk;
use crate::releases::{self, NewRelease};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("mobile_studio", "The phone apps of the business, their latest builds and releases.", |c: ToolCall, _: Nothing| async move {
            desk::overview(&c.state.records, &c.org).await
        })
        .for_members(),
        McpTool::write("mobile_build", "Make an app for Android, iPhone or both.", |c: ToolCall, n: NewBuild| async move {
            Ok::<_, portal_engine::error::ApiError>(crate::kit::listing(&builds::start(&c.state.records, &c.org, &n, &c.actor, &c.actor.email).await?))
        }),
        McpTool::write("mobile_release", "Send a build to the testers, or ask for a release to everyone. Everyone gets it only after an owner or admin says yes in the portal.", |c: ToolCall, n: NewRelease| async move {
            Ok::<_, portal_engine::error::ApiError>(releases::ask(&c.state.records, &c.org, &n, &c.actor, &c.actor.email).await?.json())
        })
        .confirmed(),
    ]
}
