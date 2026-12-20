//! Online payments and refunds through the gateway.

use super::Id;
use crate::online;
use crate::own::Find;
use portal_engine::mcp::{McpTool, ToolCall};

/// What every member may use.
pub const STAFF: [&str; 3] = [
    "list_online_payments",
    "get_online_payment",
    "check_online_payment",
];

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_online_payments",
            "Every page to pay on that was opened and every refund that went through the payment gateway, the newest first, with the gateway's numbers, state and history. `status` is open, paid, failed (also pages nobody paid on), review (money came that does not fit the order), refunds or refund-failed.",
            |c: ToolCall, a: Find| async move {
                online::list(&c.state.records, &c.org, &a).await
            },
        ),
        McpTool::read(
            "get_online_payment",
            "One online payment or refund with its history.",
            |c: ToolCall, a: Id| async move {
                online::view(&c.state.records, &c.org, &a.id).await
            },
        ),
        McpTool::write(
            "check_online_payment",
            "Asks the payment gateway how an open payment or refund stands. The answer comes a moment later: read it again.",
            |c: ToolCall, a: Id| async move {
                online::ask_again(&c.state.records, &c.org, &a.id, &c.actor).await
            },
        ),
        McpTool::write(
            "retry_online_refund",
            "Sends a refund once more that the payment gateway did not make. Real money goes back to the customer.",
            |c: ToolCall, a: Id| async move {
                online::retry(&c.state.records, &c.org, &a.id, &c.actor).await
            },
        )
        .confirmed(),
    ]
}
