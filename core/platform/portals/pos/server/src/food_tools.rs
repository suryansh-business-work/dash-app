//! MCP tools of table service: the menu, the floor, orders from opening to the bill, the kitchen, calls and tasks, the
//! live desk, the opening checks and sending an offer to answer. The same rules as the pages.

use crate::desk::Desk;
use crate::moves::{self, VoidLine};
use crate::orders::{self, BillOrder, NewOrder, Part};
use crate::pricing::LineIn;
use crate::{checks, kitchen, live, menu, offers, service};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

fn desk(c: &ToolCall) -> Desk<'_> {
    Desk {
        r: &c.state.records,
        org: &c.org,
        who: c.actor.clone(),
        boss: c.person.as_ref().is_none_or(|p| p.manages()),
    }
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct One {
    /// The record's id.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddLines {
    /// The order's id.
    id: String,
    /// Items with a quantity, and a size (variant), extras (modifiers) and a note for the kitchen where needed.
    lines: Vec<LineIn>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetStatus {
    /// The order's id.
    id: String,
    /// ready, served or cancelled.
    status: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Split {
    /// The order's id.
    id: String,
    /// The lines (and how many of each) that go on a new order, to be billed apart.
    parts: Vec<Part>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Merge {
    /// The order that stays.
    id: String,
    /// The order whose lines move onto it; it is cancelled.
    from: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Bill {
    /// The order's id.
    id: String,
    #[serde(flatten)]
    bill: BillOrder,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Move {
    /// The order's id.
    id: String,
    /// The table (id) it moves to.
    table: String,
}

#[derive(Deserialize, JsonSchema)]
struct TakeOff {
    /// The order's id.
    id: String,
    /// The line's id.
    line: String,
    #[serde(flatten)]
    off: VoidLine,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stock {
    /// The item's id.
    id: String,
    sold_out: bool,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
struct Station {
    /// A station of the organization's list (kitchen, drinks ...); empty for all.
    station: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Call {
    /// The table's id.
    table: String,
    /// A kind of the organization's list: waiter, bill, water, clear or other.
    kind: String,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Table {
    /// The table's id.
    id: String,
    /// free, busy, reserved or cleaning.
    #[serde(default)]
    status: String,
    /// Make the QR link anew: the old one stops working.
    #[serde(default)]
    renew: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Opening {
    /// The register's id.
    register: String,
    /// The cash in the drawer.
    #[serde(default)]
    cash: f64,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("pos_menu", "The menu: items by category with photo, sizes, extras, station and the hours they are served.", |c: ToolCall, _: NoArgs| async move {
            menu::menu(&desk(&c), false).await
        }),
        McpTool::read("pos_floor", "The floor: every table with its status, open orders, what is due, the guests' calls and since when it is busy.", |c: ToolCall, _: NoArgs| async move {
            service::floor(&desk(&c)).await
        }),
        McpTool::write("pos_set_table", "Set a table's status (free ends its visit), or get its QR link; renew makes a new link and stops the old one.", |c: ToolCall, a: Table| async move {
            let d = desk(&c);
            if !a.status.is_empty() {
                service::set_status(&d, &a.id, &a.status).await?;
            }
            service::qr(&d, &a.id, a.renew).await
        }),
        McpTool::write("pos_open_order", "Open a food order: dine-in at a table, takeaway or delivery, with its lines (item, qty, variant, modifiers, note).", |c: ToolCall, a: NewOrder| async move {
            Ok(orders::open(&desk(&c), &a, "counter").await?.json())
        }),
        McpTool::read("pos_get_order", "One order with its lines, what went to the kitchen and what is billed.", |c: ToolCall, a: One| async move {
            Ok(orders::load(&desk(&c), &a.id).await?.json())
        }),
        McpTool::write("pos_add_to_order", "Add lines to an open order.", |c: ToolCall, a: AddLines| async move {
            Ok(orders::add(&desk(&c), &a.id, &a.lines).await?.json())
        }),
        McpTool::write("pos_send_to_kitchen", "Send the lines not sent yet to the kitchen: one ticket for each station.", |c: ToolCall, a: One| async move {
            Ok(orders::send(&desk(&c), &a.id).await?.json())
        }),
        McpTool::write("pos_order_status", "Mark an order ready or served, or cancel it (nothing billed yet).", |c: ToolCall, a: SetStatus| async move {
            Ok(orders::set_status(&desk(&c), &a.id, &a.status).await?.json())
        }),
        McpTool::write("pos_answer_qr_order", "Accept (it goes to the kitchen) or decline a guest's order from the table QR. Set status to accept or decline.", |c: ToolCall, a: SetStatus| async move {
            let d = desk(&c);
            let o = if a.status == "decline" { orders::decline(&d, &a.id).await? } else { orders::accept(&d, &a.id).await? };
            Ok(o.json())
        }),
        McpTool::write("pos_split_order", "Split an order by items between guests: the chosen lines move to a new order of the same table.", |c: ToolCall, a: Split| async move {
            let (this, other) = orders::split(&desk(&c), &a.id, &a.parts).await?;
            Ok(json!({ "order": this.json(), "other": other.json() }))
        }),
        McpTool::write("pos_merge_orders", "Merge two orders: what is not billed of one moves onto the other.", |c: ToolCall, a: Merge| async move {
            Ok(orders::merge(&desk(&c), &a.id, &a.from).await?.json())
        }),
        McpTool::write("pos_move_order", "Move an open dine-in order, with its kitchen tickets, to another table.", |c: ToolCall, a: Move| async move {
            Ok(moves::to_table(&desk(&c), &a.id, &a.table).await?.json())
        }),
        McpTool::write("pos_void_item", "Take an item (or some of it) that went to the kitchen off the order, with a manager's PIN. It stays on record.", |c: ToolCall, a: TakeOff| async move {
            Ok(moves::void_line(&desk(&c), &a.id, &a.line, &a.off).await?.json())
        })
        .confirmed(),
        McpTool::write("pos_sold_out", "Mark an item sold out, so nobody can order it, or back in stock.", |c: ToolCall, a: Stock| async move {
            menu::sold_out(&desk(&c), &a.id, a.sold_out).await
        }),
        McpTool::write("pos_bill_order", "Bill what is left of an order at a register, with payments; a big discount needs a manager's PIN.", |c: ToolCall, mut a: Bill| async move {
            if a.bill.client_id.is_empty() {
                a.bill.client_id = uuid::Uuid::new_v4().to_string();
            }
            orders::bill(&desk(&c), &a.id, &a.bill).await
        })
        .confirmed(),
        McpTool::read("pos_kitchen", "The kitchen screen: tickets of a station still to make, oldest first, with their minutes, and the last done.", |c: ToolCall, a: Station| async move {
            kitchen::board(&desk(&c), &a.station).await
        }),
        McpTool::write("pos_bump_ticket", "Move a kitchen ticket on: new, being made, ready, done.", |c: ToolCall, a: One| async move {
            let t = kitchen::bump(&desk(&c), &a.id).await?;
            Ok(json!({ "id": t.id, "values": t.values }))
        }),
        McpTool::write("pos_recall_ticket", "Take a ready or done kitchen ticket back to being made.", |c: ToolCall, a: One| async move {
            let t = kitchen::recall(&desk(&c), &a.id).await?;
            Ok(json!({ "id": t.id, "values": t.values }))
        }),
        McpTool::write("pos_table_call", "Call for a table or set a task (a table to clear).", |c: ToolCall, a: Call| async move {
            let r = service::call(&desk(&c), &a.table, &a.kind, &a.note, "staff").await?;
            Ok(json!({ "id": r.id, "values": r.values }))
        }),
        McpTool::write("pos_call_done", "Mark a call or task done; a table cleared is free again.", |c: ToolCall, a: One| async move {
            let r = service::done(&desk(&c), &a.id).await?;
            Ok(json!({ "id": r.id, "values": r.values }))
        }),
        McpTool::read("pos_live_desk", "The live desk: busy tables, today's bills and takings by hour, orders waiting in the kitchen, calls and today's orders.", |c: ToolCall, _: NoArgs| async move {
            live::board(&desk(&c)).await
        }),
        McpTool::read("pos_opening_checks", "The checks before a shift opens: register, device, printer, cash and settings, each OK or what is wrong.", |c: ToolCall, a: Opening| async move {
            let found = checks::run(&desk(&c), &a.register, a.cash).await?;
            Ok(json!({ "checks": found, "summary": checks::summary(&found) }))
        }),
        McpTool::write("pos_send_offer", "Email an offer's party a one-time link to accept or decline it without an account.", |c: ToolCall, a: One| async move {
            offers::send(&desk(&c), &a.id).await
        })
        .confirmed(),
    ]
}
