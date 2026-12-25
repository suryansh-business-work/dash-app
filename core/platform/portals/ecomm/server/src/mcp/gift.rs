//! Tools for a courier that takes gift cards on paper to somebody.

use super::Id;
use crate::giftcards::desk;
use crate::parcels::gift::{self, Send};
use crate::parcels::{Act, Book};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

/// The tools every member of the shop's staff may use.
pub const STAFF: [&str; 4] = [
    "ask_gift_parcel_prices",
    "book_gift_parcel",
    "follow_gift_parcel",
    "cancel_gift_parcel",
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Prices {
    /// The number of the gift card order, like GIFT-1001.
    id: String,
    send: Send,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Booking {
    /// The number of the gift card order, like GIFT-1001.
    id: String,
    #[serde(default)]
    book: Book,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Follow {
    /// The number of the gift card order, like GIFT-1001.
    id: String,
    /// Asks for the label instead of where the parcel is.
    #[serde(default)]
    label: bool,
}

async fn now(c: &ToolCall, id: &str) -> ApiResult<Value> {
    desk::view(&c.state.records, &c.org, id).await
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "ask_gift_parcel_prices",
            "Asks the couriers what they want for taking the gift cards on paper of an order to an address. Every card has to be paid first. Nothing is booked. The answer comes a moment later: read the order with get_gift_card_order until `parcel.waiting` is null, then `parcel.prices` has the couriers.",
            |c: ToolCall, a: Prices| async move {
                gift::rates(&c.state.records, &c.org, &a.id, &a.send, &c.actor).await?;
                now(&c, &a.id).await
            },
        ),
        McpTool::write(
            "book_gift_parcel",
            "Books a courier for gift cards on paper, which costs money: tell the person the courier and the price first. Ask for the prices before.",
            |c: ToolCall, a: Booking| async move {
                gift::book(&c.state.records, &c.org, &a.id, &a.book, &c.actor).await?;
                now(&c, &a.id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "follow_gift_parcel",
            "Asks the courier where a parcel of gift cards is, or for its label; `parcel` of the gift card order has it a moment later.",
            |c: ToolCall, a: Follow| async move {
                let what = if a.label { Act::Label } else { Act::Track };
                gift::act(&c.state.records, &c.org, &a.id, what, &c.actor).await?;
                now(&c, &a.id).await
            },
        ),
        McpTool::write(
            "cancel_gift_parcel",
            "Calls the courier back before a parcel of gift cards was fetched. The cards stay as they are and can be sent again.",
            |c: ToolCall, a: Id| async move {
                gift::act(&c.state.records, &c.org, &a.id, Act::Cancel, &c.actor).await?;
                now(&c, &a.id).await
            },
        )
        .confirmed(),
    ]
}
