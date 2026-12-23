//! MCP tools for AI assistants: the same rules and answers as the team's pages. A plain member's app may do what the
//! member may; cancelling a booking, giving money back and waiving dues stay with owners and admins.

use crate::inventory::{self, Lock};
use crate::kit::Cx;
use crate::ledger::{self, DUES, Receive};
use crate::pricing::Ask;
use crate::routes::view;
use crate::sales::{self, Act, Book};
use crate::settings::Settings;
use crate::{matching, quotes};
use portal_engine::error::ApiResult;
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
#[serde(default, deny_unknown_fields)]
struct Project {
    /// The project's id; empty for all projects.
    project: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UnitStep {
    /// The unit's id.
    id: String,
    /// hold, release, reserve, block or free.
    step: String,
    /// The buyer it is held or reserved for (id).
    #[serde(default)]
    buyer: String,
    /// How many hours a hold lasts; empty for the organization's setting.
    #[serde(default)]
    hours: i64,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
struct Sheet {
    /// The unit (id).
    unit: String,
    /// The buyer (id).
    buyer: String,
    /// The payment plan (id).
    plan: String,
    /// Whole rupees off the price.
    discount: f64,
    /// Why there is a discount.
    discount_reason: String,
    /// Optional charges left out (ids).
    leave_out: Vec<String>,
}

impl Sheet {
    fn ask(self) -> Ask {
        Ask {
            unit: self.unit,
            buyer: self.buyer,
            plan: self.plan,
            discount: self.discount,
            discount_reason: self.discount_reason,
            leave_out: self.leave_out,
        }
    }
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
struct Money {
    /// The booking (id); or a lease for rent.
    booking: String,
    /// The lease (id), for rent.
    lease: String,
    /// Rupees received.
    amount: f64,
    /// Tax deducted at source, rupees.
    tds: f64,
    /// The day it came (YYYY-MM-DD).
    received_on: String,
    /// cash, cheque, dd, upi, neft, rtgs, imps, card or loan.
    mode: String,
    /// Cheque number, UTR or transaction id.
    reference: String,
    bank: String,
    /// collection or escrow.
    account: String,
    note: String,
}

impl Money {
    fn receive(self) -> Receive {
        Receive {
            booking: self.booking,
            lease: self.lease,
            amount: self.amount,
            tds: self.tds,
            received_on: self.received_on,
            mode: self.mode,
            reference: self.reference,
            bank: self.bank,
            account: self.account,
            note: self.note,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewBooking {
    /// The approved or sent cost sheet (id) to book on.
    quote: String,
    /// The token money paid now.
    token: Money,
    /// The second applicant's name, if any.
    #[serde(default)]
    applicant2: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BookingStep {
    /// The booking's id.
    id: String,
    /// allot, agreement, register, possession, handover or brokerage-paid.
    step: String,
    /// The day it happened (YYYY-MM-DD); today when empty.
    #[serde(default)]
    on: String,
    /// The allotment or registration number.
    #[serde(default)]
    number: String,
    /// Who took the keys, for handover.
    #[serde(default)]
    keys_to: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Cancel {
    /// The booking's id.
    id: String,
    /// Why it is cancelled, for the booking and the buyer.
    why: String,
    /// Percent of the agreement value kept; empty for the project's rule.
    #[serde(default)]
    forfeit_percent: Option<f64>,
}

fn cx(call: &ToolCall) -> Cx<'_> {
    Cx {
        r: &call.state.records,
        org: &call.org,
        who: call.actor.clone(),
        boss: call.person.as_ref().is_none_or(|p| p.manages()),
    }
}

async fn booking_step(c: &ToolCall, id: &str, step: &str, a: &Act) -> ApiResult<Value> {
    let cx = cx(c);
    sales::step(&cx, id, step, a).await?;
    sales::full(&cx, id).await
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("realstate_inventory", "Every unit of a project floor by floor with its status (available, held, reserved, booked, sold, handed over, blocked), counts and worth.", |c: ToolCall, a: Project| async move {
            inventory::page(&cx(&c), &a.project).await
        }),
        McpTool::read("match_units_for_buyer", "Units that suit a buyer's budget, configuration, location, area and facing, best first with reasons.", |c: ToolCall, a: One| async move {
            matching::for_buyer(&cx(&c), &a.id).await
        }),
        McpTool::read("match_buyers_for_unit", "Open buyers a unit suits, best first with reasons.", |c: ToolCall, a: One| async move {
            matching::for_unit(&cx(&c), &a.id).await
        }),
        McpTool::read("cost_sheet_preview", "What a unit costs a buyer on a payment plan: base price, floor rise, location, charges, discounts, GST, stamp duty, registration and the installments. Saves nothing.", |c: ToolCall, a: Sheet| async move {
            quotes::preview(&cx(&c), &a.ask()).await
        }),
        McpTool::write("make_cost_sheet", "Save a cost sheet for a buyer. A discount over the organization's limit waits for an owner or admin.", |c: ToolCall, a: Sheet| async move {
            let cx = cx(&c);
            let q = quotes::make(&cx, &a.ask()).await?;
            quotes::full(&cx, &q.id).await
        }),
        McpTool::write("unit_lock", "Hold a unit for a buyer for some hours, release it, reserve it, block it or free it.", |c: ToolCall, a: UnitStep| async move {
            let lock = Lock { buyer: a.buyer, hours: a.hours, note: a.note };
            Ok(view(&inventory::step(&cx(&c), &a.id, &a.step, &lock).await?))
        }),
        McpTool::write("book_unit", "Book a unit on a cost sheet with the token money: makes the booking, its dues from the payment plan and the token receipt, and tells the buyer.", |c: ToolCall, a: NewBooking| async move {
            let cx = cx(&c);
            let b = Book { quote: a.quote, token: a.token.receive(), applicant2: a.applicant2 };
            let made = sales::book(&cx, &b).await?;
            sales::full(&cx, &made.id).await
        })
        .confirmed(),
        McpTool::read("get_booking", "Everything about one booking: unit, buyer, money, dues, receipts, loan, steps and history.", |c: ToolCall, a: One| async move {
            sales::full(&cx(&c), &a.id).await
        }),
        McpTool::write("booking_step", "Move a booking on: allot, agreement, register, possession, handover or brokerage-paid.", |c: ToolCall, a: BookingStep| async move {
            let act = Act { on: a.on, number: a.number, keys_to: a.keys_to, ..Act::default() };
            booking_step(&c, &a.id, &a.step, &act).await
        }),
        McpTool::write("cancel_booking", "Cancel a booking (owners and admins): keeps the forfeit, cancels the dues, frees the unit and works out the money to give back.", |c: ToolCall, a: Cancel| async move {
            let act = Act { reason: a.why, forfeit_percent: a.forfeit_percent, ..Act::default() };
            booking_step(&c, &a.id, "cancel", &act).await
        })
        .confirmed(),
        McpTool::write("record_receipt", "Record money received for a booking or a lease. It pays the oldest demanded dues first; the payer gets a receipt.", |c: ToolCall, a: Money| async move {
            Ok(view(&ledger::receive(&cx(&c), &a.receive()).await?))
        }),
        McpTool::write("raise_demand", "Send the demand letter of a due now.", |c: ToolCall, a: One| async move {
            let cx = cx(&c);
            let due = cx.get(DUES, &a.id).await?;
            let s = Settings::load(&cx).await?;
            Ok(view(&ledger::demand(&cx, &due, &s).await?))
        }),
        McpTool::read("realstate_collections", "Money due now, overdue by age, due in 30 days, collected this month, escrow per project and the biggest defaulters.", |c: ToolCall, a: Project| async move {
            ledger::collections(&cx(&c), &a.project).await
        }),
        McpTool::read("realstate_loans", "Home loans of bookings by status and bank, with what is sanctioned and disbursed.", |c: ToolCall, _: Project| async move {
            sales::loans(&cx(&c)).await
        }),
        McpTool::read("realstate_handover", "Units ready for possession: balance left, open snags and keys handed over.", |c: ToolCall, a: Project| async move {
            sales::handovers(&cx(&c), &a.project).await
        }),
    ]
}
