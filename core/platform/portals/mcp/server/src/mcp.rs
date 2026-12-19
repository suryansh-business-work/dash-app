//! The MCP portal's own tools: an AI app shows a person their connections, calls and the tools of all portals. It can
//! end a connection, but never make one, make a token or change the organization's rules for AI apps: that takes the
//! person in the portal.

use crate::connections::{self, End, MODULE, rows, theirs};
use crate::{calls, coverage, prompts, rules, tools as catalogue};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::ListQuery;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Tools that fit in one answer.
const FOUND: usize = 25;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConnectionsArgs {
    /// true for ended connections too; without it only the ones that work now.
    ended: Option<bool>,
    /// Page, from 1; 25 connections each.
    page: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EndArgs {
    /// Id of the connection or token (see list_ai_connections).
    id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UsageArgs {
    /// Over the last 7, 30 or 90 days (default 30).
    days: Option<i64>,
    /// Only calls in this portal (its id, like crm).
    portal: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CallsArgs {
    /// true for only the calls that failed.
    failed: Option<bool>,
    /// Only calls in this portal (its id, like crm).
    portal: Option<String>,
    /// Only calls of this tool.
    tool: Option<String>,
    /// Page, from 1; 25 calls each.
    page: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    /// Words of what you want to do, like "approve leave".
    words: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PromptArgs {
    /// Id of the prompt (see list_ai_prompts).
    id: String,
    /// The values to fill in by name, like {"records": "leads"}; those with a fallback may stay out.
    values: Option<Map<String, Value>>,
}

/// The email a caller's view is limited to: a plain member sees their own, owners, admins and the operator everyone's.
fn mine(call: &ToolCall) -> Option<String> {
    call.person
        .as_ref()
        .filter(|p| !p.manages())
        .map(|p| p.user.email.clone())
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_ai_connections",
            "The AI apps and personal tokens connected to the portals: who, which portals, read or write, last used. \
             Members see their own.",
            list_connections,
        )
        .for_members(),
        McpTool::write(
            "end_ai_connection",
            "End an AI app's connection or a personal token, so it stops working in every portal. It cannot be undone: \
             the person connects again. Members may end their own.",
            end_connection,
        )
        .confirmed()
        .for_members(),
        McpTool::read(
            "ai_usage",
            "How AI apps were used: calls, errors and time per day, and by tool, person, portal and app. Members see \
             their own.",
            usage,
        )
        .for_members(),
        McpTool::read(
            "list_ai_calls",
            "The log of tool calls, newest first: who, app, portal, tool, reason, worked or the error, and how long. \
             Members see their own.",
            list_calls,
        )
        .for_members(),
        McpTool::read(
            "search_ai_tools",
            "Find the tool for a job across all portals this person may open. A tool of another portal works only when \
             that portal is connected too.",
            search_tools,
        )
        .for_members(),
        McpTool::read(
            "get_ai_rules",
            "The organization's rules for AI apps: on or off, read only, portals, tools switched off, trusted apps, who \
             may connect, calls per hour. People change them in the MCP portal.",
            |call: ToolCall, _: Nothing| async move {
                rules::shown(&call.state.records, &call.org).await
            },
        )
        .for_members(),
        McpTool::read(
            "list_ai_prompts",
            "Ready-made instructions for common jobs, the organization's own first: what each does and the values it \
             takes. Owners and admins add their own as records of the module prompts.",
            list_prompts,
        )
        .for_members(),
        McpTool::read(
            "get_ai_prompt",
            "One ready-made instruction with its values filled in. The person chose it: show it, then do it.",
            |call: ToolCall, a: PromptArgs| async move {
                let values = a.values.unwrap_or_default();
                prompts::filled(&call.state.records, &call.org, &a.id, &values).await
            },
        )
        .for_members(),
        McpTool::read(
            "ai_tool_coverage",
            "What AI apps can do in each portal: how many tools read, change or ask first, which are switched off, \
             which do not explain themselves, and portals without tools of their own.",
            |call: ToolCall, _: Nothing| async move {
                coverage::report(&call.state.records, &call.org, &portals(&call)).await
            },
        ),
    ]
}

/// The portals a caller may open: the operator every one.
fn portals(call: &ToolCall) -> Vec<String> {
    call.person.as_ref().map_or_else(
        || portal_engine::catalog::catalog().ids(),
        |p| p.access.portals.clone(),
    )
}

async fn list_prompts(call: ToolCall, _: Nothing) -> ApiResult<Value> {
    let all = prompts::all(&call.state.records, &call.org).await?;
    let items: Vec<Value> = all
        .iter()
        .map(|p| {
            json!({ "id": p.id, "name": p.name, "about": p.about, "portal": p.portal, "own": p.own,
                "values": p.values() })
        })
        .collect();
    Ok(json!({ "items": items }))
}

async fn list_connections(call: ToolCall, a: ConnectionsArgs) -> ApiResult<Value> {
    let mut q = ListQuery {
        page: a.page.unwrap_or(1),
        page_size: 25,
        owner: mine(&call),
        ..ListQuery::default()
    };
    if a.ended != Some(true) {
        q.filters.push(("status".into(), "active".into()));
    }
    let (items, total) = call.state.records.list(&call.org, MODULE, &q).await?;
    let items = rows(&call.state, &items, &call.actor.email).await?;
    Ok(json!({ "items": items, "total": total }))
}

async fn end_connection(call: ToolCall, a: EndArgs) -> ApiResult<Value> {
    let (records, email) = (&call.state.records, &call.actor.email);
    theirs(records, &call.org, &a.id, email, mine(&call).is_none()).await?;
    let how = End {
        status: "revoked",
        by: email,
        why: call.reason.as_deref().unwrap_or_default(),
    };
    connections::end(records, &call.org, &a.id, how).await?;
    Ok(json!({ "ended": a.id }))
}

async fn usage(call: ToolCall, a: UsageArgs) -> ApiResult<Value> {
    let ask = calls::Ask {
        email: mine(&call),
        portal: a.portal,
        ..calls::Ask::default()
    };
    calls::figures(
        &call.state.records,
        &call.org,
        &ask,
        calls::span(a.days.unwrap_or_default()),
    )
    .await
}

async fn list_calls(call: ToolCall, a: CallsArgs) -> ApiResult<Value> {
    let ask = calls::Ask {
        email: mine(&call),
        portal: a.portal,
        tool: a.tool,
        ok: (a.failed == Some(true)).then_some(false),
        ..calls::Ask::default()
    };
    let page = a.page.unwrap_or(1).clamp(1, calls::LAST_PAGE);
    let (items, total) = calls::page(&call.state.records, &call.org, &ask, page, 25).await?;
    Ok(json!({ "items": items, "total": total, "page": page }))
}

async fn search_tools(call: ToolCall, a: SearchArgs) -> ApiResult<Value> {
    let all = catalogue::catalogue(&call.state.records, &portals(&call)).await?;
    Ok(search(&all, &a.words))
}

/// Tools whose name or description holds the words, the best match first.
fn search(all: &Value, words: &str) -> Value {
    let words: Vec<String> = words
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(str::to_owned)
        .collect();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut found: Vec<(usize, Value)> = Vec::new();
    for p in list(&all["portals"]) {
        for t in list(&p["tools"]) {
            let lower = |k: &str| t[k].as_str().unwrap_or_default().to_lowercase();
            let (name, about) = (lower("name"), lower("description"));
            let score: usize = words
                .iter()
                .map(|w| usize::from(name.contains(w)) * 2 + usize::from(about.contains(w)))
                .sum();
            if score > 0 {
                found.push((
                    score,
                    json!({ "portal": p["id"], "name": t["name"], "description": t["description"], "kind": t["kind"],
                        "managers": t["managers"] }),
                ));
            }
        }
    }
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    let total = found.len();
    let items: Vec<Value> = found.into_iter().take(FOUND).map(|(_, t)| t).collect();
    json!({ "items": items, "total": total,
        "note": "Every portal also has list_records, get_record, create_record, update_record, delete_record and summary." })
}
