//! MCP tools: the counter, the kitchen and the tables for AI apps, with the same rules and answers as the team's pages.

use crate::menu::Pick;
use crate::orders::{self, From, Money, NewOrder, Step};
use crate::reserve::{self, NewReservation};
use crate::{floor, kitchen, menu};
use portal_engine::kit::{patch, vals};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct One {
    /// The record's id.
    id: String,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, default)]
struct Where {
    /// Id of a restaurant; empty for all.
    branch: String,
    /// A kitchen station; empty for all.
    station: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Free {
    /// Id of the restaurant.
    branch: String,
    /// The day, YYYY-MM-DD.
    day: String,
    guests: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct More {
    /// Id of the order.
    id: String,
    lines: Vec<Pick>,
}

/// A record and what to do with it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct With<T> {
    /// Id of the record.
    id: String,
    /// What to do.
    with: T,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Say {
    /// Id of the record.
    id: String,
    /// The new status.
    status: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Offer {
    /// Id of the dish.
    id: String,
    available: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Off {
    /// Id of the order.
    id: String,
    amount: f64,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("dine_menu", "Every dish with its price, whether it is available, what it costs to make and what is left.", |c: ToolCall, _: Where| async move {
            menu::page(&c.state.records, &c.org).await
        })
        .for_members(),
        McpTool::write("dine_dish_available", "Say that a dish is out, or back on the menu.", |c: ToolCall, o: Offer| async move {
            let v = vals(json!({ "available": o.available }));
            Ok::<Value, _>(patch(&c.state.records, &c.org, "dishes", &o.id, &v, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::read("dine_orders", "Open orders and those closed in the last twelve hours.", |c: ToolCall, a: Where| async move {
            orders::board(&c.state.records, &c.org, &a.branch).await
        })
        .for_members(),
        McpTool::read("dine_order", "An order with its lines, kitchen tickets and payments.", |c: ToolCall, a: One| async move {
            orders::page(&c.state.records, &c.org, &a.id).await
        })
        .for_members(),
        McpTool::read("dine_quote", "What an order would come to, with tax and fees.", |c: ToolCall, n: NewOrder| async move {
            orders::quote(&c.state.records, &c.org, &n, true).await
        })
        .for_members(),
        McpTool::write("dine_order_food", "Take an order at a table, to take away or to deliver; it goes to the kitchen at once.", |c: ToolCall, n: NewOrder| async move {
            Ok::<Value, _>(orders::open(&c.state.records, &c.org, &n, From::Team, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("dine_accept_order", "Say yes to an order from the app or a table QR and send it to the kitchen.", |c: ToolCall, a: One| async move {
            Ok::<Value, _>(orders::accept(&c.state.records, &c.org, &a.id, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("dine_add_to_order", "Put more dishes on an open order.", |c: ToolCall, m: More| async move {
            Ok::<Value, _>(orders::add(&c.state.records, &c.org, &m.id, &m.lines, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("dine_order_status", "Say that an order is served, on its way, completed or cancelled.", |c: ToolCall, s: With<Step>| async move {
            Ok::<Value, _>(orders::step(&c.state.records, &c.org, &s.id, &s.with, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("dine_pay", "Write down money received for an order.", |c: ToolCall, m: With<Money>| async move {
            Ok::<Value, _>(orders::pay(&c.state.records, &c.org, &m.id, &m.with, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("dine_give_back", "Write down money given back for an order.", |c: ToolCall, m: With<Money>| async move {
            Ok::<Value, _>(orders::give_back(&c.state.records, &c.org, &m.id, &m.with, &c.actor).await?.json())
        })
        .confirmed(),
        McpTool::write("dine_discount", "Give an amount off an order.", |c: ToolCall, d: Off| async move {
            Ok::<Value, _>(orders::discount(&c.state.records, &c.org, &d.id, d.amount, &c.actor).await?.json())
        }),
        McpTool::read("dine_kitchen", "The kitchen tickets that are not handed over yet.", |c: ToolCall, a: Where| async move {
            kitchen::board(&c.state.records, &c.org, &a.branch, &a.station).await
        })
        .for_members(),
        McpTool::write("dine_ticket_on", "Move a kitchen ticket on: being made, ready, handed over.", |c: ToolCall, a: One| async move {
            Ok::<Value, _>(kitchen::bump(&c.state.records, &c.org, &a.id, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::read("dine_tables", "The tables with their orders, what guests ask for and who comes next.", |c: ToolCall, a: Where| async move {
            floor::floor(&c.state.records, &c.org, &a.branch).await
        })
        .for_members(),
        McpTool::write("dine_table_status", "Say that a table is free, busy or to be cleaned (cleaning), or that its guests got what they asked for (answered).", |c: ToolCall, s: Say| async move {
            let r = &c.state.records;
            let after = match s.status.as_str() {
                "answered" => floor::call(r, &c.org, &s.id, "", &c.actor).await?,
                status => floor::set(r, &c.org, &s.id, status, &c.actor).await?,
            };
            Ok::<Value, _>(after.json())
        })
        .for_members(),
        McpTool::read("dine_free_times", "The times of a day at which a table is free.", |c: ToolCall, f: Free| async move {
            reserve::free(&c.state.records, &c.org, &f.branch, &f.day, f.guests).await
        })
        .for_members(),
        McpTool::write("dine_reserve", "Keep a table for guests.", |c: ToolCall, n: NewReservation| async move {
            Ok::<Value, _>(reserve::book(&c.state.records, &c.org, &n, None, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("dine_reservation_status", "Say that the guests of a reservation are seated, cancelled or did not come (no-show).", |c: ToolCall, s: Say| async move {
            Ok::<Value, _>(reserve::step(&c.state.records, &c.org, &s.id, &s.status, &c.actor).await?.json())
        })
        .for_members(),
    ]
}
