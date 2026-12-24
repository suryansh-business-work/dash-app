//! MCP tools: the diary, the till and the office for AI apps, with the same rules and answers as the team's pages.

use crate::commission::{self, Period};
use crate::desk;
use crate::diary::{self, Ask, Book, Move, Status};
use crate::plans::{self, MEMBERSHIP, PACKAGE, Sell};
use crate::till::{self, Bill, Paid};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct One {
    /// The record's id.
    id: String,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, default)]
struct Day {
    /// The day, YYYY-MM-DD; today when empty.
    day: String,
    /// Id of a branch; empty for every branch.
    branch: String,
}

/// An appointment and what to do with it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct With<T> {
    /// Id of the appointment.
    id: String,
    /// What to do.
    with: T,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("salon_day", "A day of the diary: who works and every appointment with its services.", |c: ToolCall, a: Day| async move {
            diary::day(&c.state.records, &c.org, &a.branch, &a.day).await
        })
        .for_members(),
        McpTool::read("salon_free_times", "Free times of a day for one or more services, with the price and who would do them.", |c: ToolCall, a: Ask| async move {
            diary::slots(&c.state.records, &c.org, &a).await
        })
        .for_members(),
        McpTool::write("salon_book", "Book an appointment with one or more services, or take a walk-in.", |c: ToolCall, b: Book| async move {
            diary::book(&c.state.records, &c.org, &b, &c.actor).await
        })
        .for_members(),
        McpTool::read("salon_appointment", "An appointment with its services and payments.", |c: ToolCall, a: One| async move {
            diary::page(&c.state.records, &c.org, &a.id).await
        })
        .for_members(),
        McpTool::write("salon_move", "Move an appointment to another time, or give its services to other people.", |c: ToolCall, m: With<Move>| async move {
            diary::shift(&c.state.records, &c.org, &m.id, &m.with, &c.actor).await
        })
        .for_members(),
        McpTool::write("salon_set_status", "Say that a client confirmed, arrived, is in service, cancelled or did not come.", |c: ToolCall, s: With<Status>| async move {
            diary::status(&c.state.records, &c.org, &s.id, &s.with, &c.actor).await
        })
        .for_members(),
        McpTool::read("salon_quote", "What the bill of an appointment would be with the client's packages and membership.", |c: ToolCall, b: With<Bill>| async move {
            till::quote(&c.state.records, &c.org, &b.id, &b.with).await
        })
        .for_members(),
        McpTool::write("salon_checkout", "Finish a visit with its bill: uses package sessions, works commission out and records the payments.", |c: ToolCall, b: With<Bill>| async move {
            desk::may_discount(&b.with, c.person.as_ref().is_none_or(|p| p.manages()))?;
            till::checkout(&c.state.records, &c.org, &b.id, &b.with, &c.actor).await
        })
        .for_members(),
        McpTool::write("salon_pay", "Record money received for a finished visit that is not fully paid.", |c: ToolCall, p: With<Paid>| async move {
            till::pay(&c.state.records, &c.org, &p.id, &p.with, &c.actor).await
        })
        .for_members(),
        McpTool::read("salon_client", "A client with their visits, packages and memberships.", |c: ToolCall, a: One| async move {
            desk::history(&c.state.records, &c.org, &a.id).await
        }),
        McpTool::write("salon_sell_package", "Sell a client a package of sessions.", |c: ToolCall, s: Sell| async move {
            Ok::<Value, _>(plans::sell(&c.state.records, &c.org, PACKAGE, &s, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("salon_sell_membership", "Sell a client a membership.", |c: ToolCall, s: Sell| async move {
            Ok::<Value, _>(plans::sell(&c.state.records, &c.org, MEMBERSHIP, &s, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("salon_run_commission", "Work out everyone's commission and tips of a period as draft sheets.", |c: ToolCall, p: Period| async move {
            commission::run(&c.state.records, &c.org, &p, &c.actor).await
        }),
        McpTool::write("salon_approve_commission", "Approve a draft commission sheet: it goes to Finance to be paid.", |c: ToolCall, a: One| async move {
            Ok::<Value, _>(commission::approve(&c.state.records, &c.org, &a.id, &c.actor).await?.json())
        })
        .confirmed(),
    ]
}
