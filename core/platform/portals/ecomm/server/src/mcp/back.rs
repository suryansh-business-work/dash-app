//! Tools for a courier that fetches a return from the customer.

use super::{Id, return_view};
use crate::parcels::back::{self, Fetch};
use crate::parcels::{Act, Book};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

/// The tools every member of the shop's staff may use.
pub const STAFF: [&str; 5] = [
    "ask_return_pickup_prices",
    "book_return_pickup",
    "get_return_pickup_label",
    "track_return_pickup",
    "cancel_return_pickup",
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Prices {
    /// The return's record id.
    id: String,
    #[serde(default)]
    fetch: Fetch,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Booking {
    /// The return's record id.
    id: String,
    #[serde(default)]
    book: Book,
}

async fn act(c: ToolCall, a: Id, what: Act) -> ApiResult<Value> {
    let r = back::act(&c.state.records, &c.org, &a.id, what, &c.actor).await?;
    return_view(&c, &r).await
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "ask_return_pickup_prices",
            "Asks the couriers what they want for fetching an approved return from the customer. Nothing is booked. The answer comes a moment later: read the return until `parcel.waiting` is null, then `parcel.prices` has the couriers.",
            |c: ToolCall, a: Prices| async move {
                let r = back::rates(&c.state.records, &c.org, &a.id, &a.fetch, &c.actor).await?;
                return_view(&c, &r).await
            },
        ),
        McpTool::write(
            "book_return_pickup",
            "Books a courier that fetches a return, which costs money: tell the person the courier and the price first. Ask for the prices before. The customer gets an email once it is booked. When it is back (`parcel.status` is delivered) somebody looks at the goods and takes them in.",
            |c: ToolCall, a: Booking| async move {
                let r = back::book(&c.state.records, &c.org, &a.id, &a.book, &c.actor).await?;
                return_view(&c, &r).await
            },
        )
        .confirmed(),
        McpTool::write(
            "get_return_pickup_label",
            "Asks the courier for the label of a return; `parcel.labelUrl` has it a moment later.",
            |c: ToolCall, a: Id| act(c, a, Act::Label),
        ),
        McpTool::write(
            "track_return_pickup",
            "Asks the courier where a return is now; `parcel.status` and `parcel.steps` have it a moment later.",
            |c: ToolCall, a: Id| act(c, a, Act::Track),
        ),
        McpTool::write(
            "cancel_return_pickup",
            "Calls the courier back before it fetched the return. The return stays and can be booked again.",
            |c: ToolCall, a: Id| act(c, a, Act::Cancel),
        )
        .confirmed(),
    ]
}
