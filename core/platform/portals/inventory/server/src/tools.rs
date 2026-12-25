//! MCP tools: stock and buying for AI apps, with the same rules as the team's pages.

use crate::buying::{self, NewOrder, Receive};
use crate::stock::{self, Move, Transfer};
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::RecordView;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Where {
    /// Id of a store; empty for all together.
    #[serde(default)]
    store: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct One {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Goods {
    /// Id of the purchase order.
    id: String,
    goods: Receive,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("inventory_stock", "What is in stock: every item with how much, its worth and whether it runs low.", |c: ToolCall, w: Where| async move {
            stock::list(&c.state.records, &c.org, &w.store).await
        })
        .for_members(),
        McpTool::read("inventory_item", "One item: how much is in each store, and what happened to it lately.", |c: ToolCall, a: One| async move {
            stock::page(&c.state.records, &c.org, &a.id).await
        })
        .for_members(),
        McpTool::read("inventory_order", "A purchase order with its lines.", |c: ToolCall, a: One| async move {
            buying::page(&c.state.records, &c.org, &a.id).await
        })
        .for_members(),
        McpTool::write("inventory_move", "Write down stock that came in or went out.", |c: ToolCall, m: Move| async move {
            Ok::<Value, _>(stock::by_hand(&c.state.records, &c.org, &m, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("inventory_transfer", "Bring stock from one store to another.", |c: ToolCall, t: Transfer| async move {
            stock::transfer(&c.state.records, &c.org, &t, &c.actor).await?;
            Ok(json!({ "ok": true }))
        })
        .for_members(),
        McpTool::write("inventory_order_goods", "Make the draft of a purchase order.", |c: ToolCall, o: NewOrder| async move {
            let made = buying::create(&c.state.records, &c.org, &o, &c.actor).await?;
            buying::page(&c.state.records, &c.org, &made.id).await
        })
        .for_members(),
        McpTool::write("inventory_refill", "Make drafts of purchase orders for everything that runs low and is not on its way.", |c: ToolCall, _: Nothing| async move {
            let made = buying::refill(&c.state.records, &c.org, &c.actor).await?;
            Ok(json!({ "orders": made.iter().map(RecordView::json).collect::<Vec<_>>() }))
        })
        .for_members(),
        McpTool::write("inventory_send_order", "Send a purchase order to its supplier.", |c: ToolCall, a: One| async move {
            Ok::<Value, _>(buying::send(&c.state.records, &c.org, &a.id, &c.actor).await?.json())
        })
        .confirmed(),
        McpTool::write("inventory_receive", "Take in the goods of a purchase order.", |c: ToolCall, g: Goods| async move {
            Ok::<Value, _>(buying::receive(&c.state.records, &c.org, &g.id, &g.goods, &c.actor).await?.json())
        })
        .for_members(),
    ]
}
