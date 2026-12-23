//! MCP tools: the counter, the plant, delivery and the office for AI apps, with the same rules and answers as the
//! team's pages. Scanning, quoting, reading an order or a tag and the workload are open to every member; taking orders
//! in, planning trips, reporting problems and packages are for owners and admins (and the operator); settling a claim
//! and approving wages need a confirmation.

use crate::ai::{self, Care};
use crate::flow::{self, Scan};
use crate::kit::{find, listing};
use crate::orders::{self, Intake, Pay};
use crate::plant;
use crate::quality::{self, Report, Settle};
use crate::subs::{self, Subscribe};
use crate::transfers::{self, Send};
use crate::trips::{self, Plan};
use crate::wages::{self, Period};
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
struct Tag {
    /// The tag printed on the piece, such as AND1024-03.
    tag: String,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, default)]
struct Branch {
    /// Id of a branch; empty for every branch.
    branch: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Settling {
    /// Id of the issue.
    id: String,
    #[serde(flatten)]
    settle: Settle,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Paying {
    /// Id of the order.
    id: String,
    #[serde(flatten)]
    pay: Pay,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Find {
    /// The customer's phone or the order number.
    q: String,
}

fn who(c: &ToolCall) -> String {
    c.actor.email.clone()
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("laundry_quote", "Price an order before taking it in: per piece, per kg or by fabric, with express, the customer's monthly package and a discount.", |c: ToolCall, i: Intake| async move {
            orders::quote(&c.state.records, &c.org, &i).await
        })
        .for_members(),
        McpTool::write("laundry_take_in", "Take an order in at a branch: prices it, numbers it, tags every piece, uses the customer's package and tells the customer.", |c: ToolCall, i: Intake| async move {
            if i.discount > 0.0 && c.person.as_ref().is_some_and(|p| !p.manages()) {
                return Err(crate::kit::refused("Only an owner or admin may give a discount."));
            }
            orders::take_in(&c.state.records, &c.org, &i, &c.actor).await
        })
        .for_members(),
        McpTool::read("laundry_order", "An order with its pieces (tags, stages, prices) and payments.", |c: ToolCall, a: One| async move {
            orders::page(&c.state.records, &c.org, &a.id).await
        })
        .for_members(),
        McpTool::read("laundry_find_orders", "Orders of a customer (by phone) or with a number.", |c: ToolCall, a: Find| async move {
            let q = a.q.trim().to_uppercase();
            let mut all = find(&c.state.records, &c.org, "orders", json!({ "number": q })).await?;
            if all.is_empty() {
                all = find(&c.state.records, &c.org, "orders", json!({ "phone": a.q.trim() })).await?;
            }
            Ok(listing(&all))
        })
        .for_members(),
        McpTool::write("laundry_pay", "Record money received for an order (cash, upi, card, online or other).", |c: ToolCall, a: Paying| async move {
            Ok::<Value, _>(orders::pay(&c.state.records, &c.org, &a.id, &a.pay, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::read("laundry_tag", "Where a piece is and everything that happened to it, by its tag.", |c: ToolCall, a: Tag| async move {
            let item = flow::by_tag(&c.state.records, &c.org, &a.tag).await?;
            let history = flow::history(&c.state.records, &c.org, &item.id).await?;
            Ok::<Value, _>(json!({ "item": item.json(), "history": history }))
        })
        .for_members(),
        McpTool::write("laundry_scan", "Scan a piece: done (moves it to its next stage), rework, hold, resume or missing.", |c: ToolCall, s: Scan| async move {
            flow::scan(&c.state.records, &c.org, &who(&c), &s).await
        })
        .for_members(),
        McpTool::read("laundry_workload", "Pieces waiting at each stage, machine hours needed, overdue orders and pieces due by tomorrow against capacity.", |c: ToolCall, b: Branch| async move {
            plant::load(&c.state.records, &c.org, &b.branch).await
        })
        .for_members(),
        McpTool::write("laundry_report_issue", "Report a damaged, missing or badly finished piece by its tag.", |c: ToolCall, r: Report| async move {
            quality::report(&c.state.records, &c.org, &r, &c.actor).await
        })
        .for_members(),
        McpTool::write("laundry_settle_issue", "Decide a quality issue: what the customer is paid and what is taken from the responsible worker's wages.", |c: ToolCall, a: Settling| async move {
            Ok::<Value, _>(quality::settle(&c.state.records, &c.org, &a.id, &a.settle, &c.actor).await?.json())
        })
        .confirmed(),
        McpTool::write("laundry_plan_trips", "Plan a day's pickups and deliveries of a branch: shares the stops among riders and orders each round shortest.", |c: ToolCall, p: Plan| async move {
            trips::plan(&c.state.records, &c.org, &p, &c.actor).await
        })
        .for_members(),
        McpTool::write("laundry_send_transfer", "Send pieces from one branch to another.", |c: ToolCall, s: Send| async move {
            Ok::<Value, _>(transfers::send(&c.state.records, &c.org, &s, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("laundry_subscribe", "Give a customer a monthly package.", |c: ToolCall, s: Subscribe| async move {
            Ok::<Value, _>(subs::subscribe(&c.state.records, &c.org, &s, &c.actor).await?.json())
        })
        .for_members(),
        McpTool::write("laundry_run_wages", "Work out the piece wages of a period as draft sheets.", |c: ToolCall, p: Period| async move {
            wages::run(&c.state.records, &c.org, &p, &c.actor).await
        }),
        McpTool::write("laundry_approve_wages", "Approve a draft wage sheet: it goes to Finance to be paid.", |c: ToolCall, a: One| async move {
            Ok::<Value, _>(wages::approve(&c.state.records, &c.org, &a.id, &c.actor).await?.json())
        })
        .confirmed(),
        McpTool::read("laundry_care_advice", "AI advice on how to treat one garment safely, from its fabric and what was noticed at intake.", |c: ToolCall, a: Care| async move {
            ai::care(&c.state.records, &c.org, &a, &who(&c)).await
        })
        .for_members(),
        McpTool::read("laundry_daily_figures", "The plant's figures of today: stages, machine hours, late orders, machines down, low stock and open claims.", |c: ToolCall, _: Branch| async move {
            ai::figures(&c.state.records, &c.org).await
        })
        .for_members(),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_unique_and_snake_case() {
        let tools = super::tools();
        let mut names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert!(
            names
                .iter()
                .all(|n| n.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        );
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n);
        assert!(tools.iter().filter(|t| t.confirm).count() == 2);
    }
}
