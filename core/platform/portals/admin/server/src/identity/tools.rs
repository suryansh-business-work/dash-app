//! The MCP tools of identity documents. None gives a number, a name on a document or a file: those are only opened in
//! the portal, where the log says who did.

use super::documents::{self, Act, Ask, Which, for_tool};
use super::log::{self, LogQuery};
use super::settings::{self, Settings};
use crate::people::Caller;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct IdArgs {
    /// The document's id.
    id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Review {
    /// The document's id.
    id: String,
    #[serde(flatten)]
    act: Act,
}

/// Every document under `key`, as an AI app may see it.
fn covered(mut page: Value, key: &str) -> Value {
    for item in page["items"].as_array_mut().into_iter().flatten() {
        let one = if key.is_empty() { item } else { &mut item[key] };
        *one = for_tool(one.take());
    }
    page
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "my_identity_documents",
            "Which identity documents the organization asks of the caller and where each stands. Sending one needs the portal.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let mine = documents::mine(&call.state.records, &call.org, &who.email).await?;
                Ok(covered(mine, "document"))
            },
        )
        .for_members(),
        McpTool::read(
            "list_identity_documents",
            "Identity documents people were asked for or sent, by state, kind and person. Numbers and files are only shown in the portal.",
            |call: ToolCall, a: Which| async move {
                let who = Caller::of_tool(&call).await?;
                let page = documents::list(&call.state.records, &call.org, &who, &a).await?;
                Ok(covered(page, ""))
            },
        ),
        McpTool::read(
            "get_identity_document",
            "Where one identity document stands, with its history and who opened it.",
            |call: ToolCall, a: IdArgs| async move {
                let who = Caller::of_tool(&call).await?;
                let one = documents::detail(&call.state.records, &call.org, &who, &a.id).await?;
                Ok(for_tool(one))
            },
        ),
        McpTool::write(
            "ask_identity_documents",
            "Ask people for identity documents. Each gets one email. What was sent or approved already is skipped.",
            |call: ToolCall, a: Ask| async move {
                let who = Caller::of_tool(&call).await?;
                documents::ask(&call.state.records, &call.org, &who, &a).await
            },
        ),
        McpTool::write(
            "review_identity_document",
            "Approve, reject, ask again for, or erase (for good) a document somebody sent. The person gets an email. \
             Somebody has to have looked at it in the portal first.",
            |call: ToolCall, a: Review| async move {
                let who = Caller::of_tool(&call).await?;
                let one = documents::act(&call.state.records, &call.org, &who, &a.id, &a.act).await?;
                Ok(for_tool(one))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_identity_log",
            "Every step of the identity checks, and who opened a number or a file, newest first.",
            |call: ToolCall, a: LogQuery| async move {
                let who = Caller::of_tool(&call).await?;
                log::lines(&call.state.records, &call.org, &who, &a).await
            },
        ),
        McpTool::read(
            "get_identity_settings",
            "Which kinds of document are asked for, what is kept of each, and how many a person may send a day.",
            |call: ToolCall, _: NoArgs| async move {
                let who = Caller::of_tool(&call).await?;
                settings::read(&call.state.records, &call.org, &who).await
            },
        ),
        McpTool::write(
            "set_identity_settings",
            "Change them: read them first and send all of them back, with their version.",
            |call: ToolCall, a: Settings| async move {
                let who = Caller::of_tool(&call).await?;
                settings::save(&call.state.records, &call.org, &who, a).await.map(|s| json!(s))
            },
        )
        .confirmed(),
    ]
}
