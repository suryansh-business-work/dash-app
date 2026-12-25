//! MCP tools: customers, points, segments and feedback for AI apps, with the same rules and answers as the team's pages.

use crate::feedback::{self, Answer, Said};
use crate::kit::must;
use crate::people::{self, Seen};
use crate::points::{self, Give};
use crate::segments::{self, Offer};
use crate::{hear, settings};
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

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Phone {
    /// Their phone number, typed in any way.
    phone: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewPerson {
    name: String,
    /// Their phone number.
    phone: String,
    #[serde(default)]
    email: String,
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
struct Note {
    /// Id of the customer.
    id: String,
    /// Up to 200 letters.
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Redeem {
    /// Id of the customer.
    id: String,
    /// Id of the reward.
    reward: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Voucher {
    /// The code on the voucher.
    code: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Merge {
    /// Id of the customer that stays.
    id: String,
    /// Id of the same person's other record, which ends.
    from: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("customers_find", "The customer with a phone number, with their timeline, points, vouchers and feedback.", |c: ToolCall, a: Phone| async move {
            let key = people::phone_key(&a.phone).unwrap_or_default();
            match people::by_key(&c.state.records, &c.org, &key).await? {
                Some(p) if !key.is_empty() => people::page(&c.state.records, &c.org, &p.id).await,
                _ => Ok(json!({ "customer": null })),
            }
        })
        .for_members(),
        McpTool::read("customers_page", "A customer with their timeline, points, vouchers and feedback.", |c: ToolCall, a: One| async move {
            people::page(&c.state.records, &c.org, &a.id).await
        })
        .for_members(),
        McpTool::write("customers_add", "Add a customer, or find the one who has this phone already.", |c: ToolCall, p: NewPerson| async move {
            let who = Seen { name: p.name, phone: p.phone, email: p.email };
            let found = people::know(&c.state.records, &c.org, &who, &c.actor).await?;
            Ok(json!({ "customer": found.map(|f| f.json()) }))
        })
        .for_members(),
        McpTool::write("customers_note", "Write a note on a customer's timeline.", |c: ToolCall, n: Note| async move {
            hear::note(&c.state.records, &c.org, &n.id, &n.text, &c.actor).await
        })
        .for_members(),
        McpTool::write("customers_points", "Give a customer points, or take some, with the reason they see.", |c: ToolCall, g: With<Give>| async move {
            let rules = settings::load(&c.state.records, &c.org).await?;
            Ok::<Value, _>(points::give(&c.state.records, &c.org, &g.id, &g.with, &rules, &c.actor).await?.json())
        }),
        McpTool::write("customers_redeem", "Turn a customer's points into a reward: a voucher with a code.", |c: ToolCall, r: Redeem| async move {
            Ok::<Value, _>(points::redeem(&c.state.records, &c.org, &r.id, &r.reward, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("customers_use_voucher", "Mark a voucher used when the customer shows its code.", |c: ToolCall, v: Voucher| async move {
            let rules = settings::load(&c.state.records, &c.org).await?;
            Ok::<Value, _>(points::settle(&c.state.records, &c.org, &v.code, "used", &rules, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("customers_merge", "Join two records of the same person: everything of one goes to the other.", |c: ToolCall, m: Merge| async move {
            Ok::<Value, _>(people::merge(&c.state.records, &c.org, &m.id, &m.from, &c.actor).await?.json())
        })
        .confirmed(),
        McpTool::read("customers_segment", "The customers of a segment, counted now.", |c: ToolCall, a: One| async move {
            segments::page(&c.state.records, &c.org, &a.id, &c.actor).await
        })
        .for_members(),
        McpTool::write("customers_message_segment", "Send a message to the customers of a segment who may get offers.", |c: ToolCall, o: With<Offer>| async move {
            segments::message(&c.state.records, &c.org, &o.id, &o.with).await
        })
        .confirmed(),
        McpTool::write("customers_take_feedback", "Write down what a customer said, with a rating of 1 to 5.", |c: ToolCall, s: With<Said>| async move {
            let who = must(&c.state.records, &c.org, "customers", &s.id).await?;
            Ok::<Value, _>(feedback::take(&c.state.records, &c.org, &who, &s.with, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("customers_answer_feedback", "Answer a customer's feedback (they get the words), or close it with none.", |c: ToolCall, a: With<Answer>| async move {
            Ok::<Value, _>(feedback::answer(&c.state.records, &c.org, &a.id, &a.with, &c.actor).await?.json())
        })
        .for_members(),
    ]
}
