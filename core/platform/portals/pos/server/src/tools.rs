//! MCP tools for AI assistants: the same rules as the counter. A manager's PIN is asked for in the same way, so an
//! assistant cannot discount, void or refund more than a person at the till could.

use crate::activity;
use crate::after::{self, Give, Take};
use crate::asks;
use crate::counter;
use crate::desk::Desk;
use crate::devices;
use crate::holds::{self, Held};
use crate::offers::{self, NewOffer};
use crate::orders::BillOrder;
use crate::pricing::CartIn;
use crate::qr;
use crate::report;
use crate::rules::Rules;
use crate::sales::{self, NewSale};
use crate::shifts;
use crate::staff::{self, Approval};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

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

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default, rename_all = "camelCase")]
struct Priced {
    #[serde(flatten)]
    cart: CartIn,
    /// The register (id), so that a coupon of one outlet can be checked.
    register: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Open {
    register: String,
    /// The cashier's staff id and PIN.
    staff: String,
    pin: String,
    #[serde(default)]
    opening_cash: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Close {
    /// The shift's id.
    id: String,
    /// The cash counted in the drawer.
    closing_cash: f64,
    #[serde(default)]
    note: String,
    #[serde(default)]
    approval: Option<Approval>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Undo {
    /// The bill's id.
    id: String,
    /// A reason of the organization's list: wrong-bill, defective, changed-mind, overcharged or other.
    cause: String,
    #[serde(default)]
    note: String,
    /// A manager's staff id and PIN.
    approval: Approval,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GiveBack {
    /// The bill's id.
    id: String,
    /// The items that go back (the line's place on the bill from 0, and how many): their price is worked out. Leave empty to give back `amount`.
    #[serde(default)]
    items: Vec<Take>,
    #[serde(default)]
    amount: f64,
    /// The payment type it goes back as, or original: to the online payment, through the gateway.
    method: String,
    /// A reason of the organization's list: wrong-bill, defective, changed-mind, overcharged or other.
    cause: String,
    #[serde(default)]
    note: String,
    /// A manager's staff id and PIN; not needed to only ask for a refund.
    #[serde(default)]
    approval: Option<Approval>,
}

impl GiveBack {
    fn give(self) -> (String, Give, Option<Approval>) {
        let give = Give {
            items: self.items,
            amount: self.amount,
            method: self.method,
            reason: self.cause,
            note: self.note,
        };
        (self.id, give, self.approval)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Reply {
    /// The refund request's id.
    id: String,
    /// Yes gives the money back now; no declines it.
    approve: bool,
    #[serde(default)]
    note: String,
    /// A manager's staff id and PIN.
    approval: Approval,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CodeOf {
    /// A food order's id, to bill what is left of it; empty for the cart given here.
    #[serde(default)]
    order: String,
    #[serde(flatten)]
    bill: NewSale,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Code {
    /// The code's id.
    id: String,
    /// Take the code back: its payment page is closed.
    #[serde(default)]
    end: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TakeUp {
    /// The held bill's id.
    id: String,
    /// Only take it off the list.
    #[serde(default)]
    discard: bool,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default, deny_unknown_fields)]
struct Log {
    /// sales, refunds, orders, items, shifts, staff, devices or settings; empty for all.
    about: String,
    /// The email of who did it; empty for everybody.
    who: String,
    /// The `next` of the page before; 0 for the newest.
    before: i64,
}

#[derive(Deserialize, JsonSchema)]
struct SetPin {
    /// The staff member's id.
    id: String,
    pin: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Pair {
    /// What the device is called, so you know it again.
    name: String,
    /// What the device does, from the organization's list: counter, kitchen, handheld or display. Empty means counter.
    #[serde(default)]
    kind: String,
    /// The register it sells at (id); empty to let it choose.
    #[serde(default)]
    register: String,
    /// The kitchen station a kitchen display shows, from the organization's list; empty lets the screen choose.
    #[serde(default)]
    station: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Span {
    /// First day, like 2026-12-01.
    from: String,
    /// Last day, included.
    to: String,
    /// One outlet (id); empty for all.
    #[serde(default)]
    outlet: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Answer {
    /// The offer's id.
    id: String,
    /// The price, for a counter-offer or a revised offer.
    #[serde(default)]
    amount: f64,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read("pos_catalog", "What the counter sells: items on sale with prices, taxes, the payment types, registers and the shop's rules.", |c: ToolCall, _: NoArgs| async move {
            counter::catalog(&desk(&c)).await
        }),
        McpTool::read("pos_price_cart", "What a cart costs: line prices, discounts, a coupon and tax, and whether the discount needs a manager's PIN. Saves nothing.", |c: ToolCall, a: Priced| async move {
            counter::quote(&desk(&c), &a.cart, &a.register, false).await
        }),
        McpTool::write("pos_sell", "Make a bill and take payment (cash, card, UPI or split). The same clientId never makes a second bill. A discount over the shop's limit needs a manager's PIN in `approval`.", |c: ToolCall, mut a: NewSale| async move {
            if a.client_id.is_empty() {
                a.client_id = uuid::Uuid::new_v4().to_string();
            }
            sales::sell(&desk(&c), &a).await
        })
        .confirmed(),
        McpTool::read("pos_get_sale", "One bill with its lines, payments and refunds.", |c: ToolCall, a: One| async move {
            let d = desk(&c);
            let rec = d.get(sales::MODULE, &a.id).await?;
            sales::shown(&d, &rec).await
        }),
        McpTool::write("pos_void_sale", "Void a bill of an open shift, with a manager's PIN.", |c: ToolCall, a: Undo| async move {
            after::void(&desk(&c), &a.id, &a.cause, &a.note, Some(&a.approval)).await
        })
        .confirmed(),
        McpTool::write("pos_refund_sale", "Give money back for a bill, with a manager's PIN: chosen items or an amount, as a payment type or to the original online payment.", |c: ToolCall, a: GiveBack| async move {
            let (id, give, approval) = a.give();
            after::refund(&desk(&c), &id, &give, approval.as_ref()).await
        })
        .confirmed(),
        McpTool::write("pos_ask_refund", "Ask for a refund that a manager answers later. No money goes back yet.", |c: ToolCall, a: GiveBack| async move {
            let (id, give, _) = a.give();
            asks::ask(&desk(&c), &id, &give).await
        }),
        McpTool::write("pos_answer_refund", "Approve or decline a refund request, with a manager's PIN. A yes gives the money back now.", |c: ToolCall, a: Reply| async move {
            asks::answer(&desk(&c), &a.id, a.approve, &a.note, Some(&a.approval)).await
        })
        .confirmed(),
        McpTool::write("pos_show_qr", "Make a QR payment of exactly what a cart or a food order comes to. Answers an id; its state holds the page's address to show as a QR, and the bill makes itself once it is paid.", |c: ToolCall, a: CodeOf| async move {
            let d = desk(&c);
            if a.order.is_empty() {
                return qr::for_cart(&d, &a.bill).await;
            }
            let bill = BillOrder {
                register: a.bill.register,
                discount: a.bill.cart.discount,
                coupon: a.bill.cart.coupon,
                approval: a.bill.approval,
                customer: a.bill.customer,
                ..BillOrder::default()
            };
            qr::for_order(&d, &a.order, &bill).await
        })
        .confirmed(),
        McpTool::write("pos_qr_status", "How a QR payment stands (waiting, open with its address, paid with its bill, failed, ended or review), or take it back with end.", |c: ToolCall, a: Code| async move {
            let d = desk(&c);
            if a.end { qr::end(&d, &a.id).await } else { qr::state(&d, &a.id).await }
        }),
        McpTool::write("pos_hold_bill", "Put a cart aside to serve the next customer. It can be taken up at any register.", |c: ToolCall, a: Held| async move {
            holds::hold(&desk(&c), &a).await
        }),
        McpTool::read("pos_held_bills", "The bills on hold, the oldest first.", |c: ToolCall, _: NoArgs| async move {
            holds::list(&desk(&c)).await
        }),
        McpTool::write("pos_resume_bill", "Take a bill on hold up again: answers its cart, once. Or discard it.", |c: ToolCall, a: TakeUp| async move {
            holds::take(&desk(&c), &a.id, a.discard).await
        }),
        McpTool::read("pos_activity", "Who did what across the counter: bills, refunds, orders, shifts, PINs, devices and settings (owners and admins).", |c: ToolCall, a: Log| async move {
            activity::list(&desk(&c), &a.about, &a.who, a.before).await
        }),
        McpTool::write("pos_open_shift", "Open a shift on a register with the cash in the drawer; the cashier's PIN is checked.", |c: ToolCall, a: Open| async move {
            let d = desk(&c);
            let s = shifts::open(&d, &a.register, &a.staff, &a.pin, a.opening_cash).await?;
            shifts::shown(&d, &s).await
        }),
        McpTool::write("pos_close_shift", "Close a shift with the cash counted: shows what the drawer should hold and the difference.", |c: ToolCall, a: Close| async move {
            let d = desk(&c);
            let s = shifts::close(&d, &a.id, a.closing_cash, &a.note, a.approval.as_ref()).await?;
            shifts::shown(&d, &s).await
        }),
        McpTool::read("pos_current_shift", "The open shift of a register, with the cash the drawer should hold.", |c: ToolCall, a: Priced| async move {
            let d = desk(&c);
            Ok(match shifts::open_on(&d, &a.register).await? {
                Some(s) => shifts::shown(&d, &s).await?,
                None => Value::Null,
            })
        }),
        McpTool::write("pos_set_pin", "Set a staff member's PIN (owners and admins). It is kept only as a hash.", |c: ToolCall, a: SetPin| async move {
            let rec = staff::set_pin(&desk(&c), &a.id, &a.pin).await?;
            Ok(json!({ "id": rec.id, "pinSet": true }))
        })
        .confirmed(),
        McpTool::write("pos_pair_device", "Start pairing a tablet or phone: answers a one-time code to type on the device. The code is shown once.", |c: ToolCall, a: Pair| async move {
            devices::start(&desk(&c), &a.name, &a.kind, &a.register, &a.station).await
        })
        .confirmed(),
        McpTool::write("pos_revoke_device", "Revoke a paired device: its token stops working at once.", |c: ToolCall, a: One| async move {
            let rec = devices::revoke(&desk(&c), &a.id).await?;
            Ok(json!({ "id": rec.id, "status": "revoked" }))
        })
        .confirmed(),
        McpTool::read("pos_sales_report", "Takings, discounts, tax, refunds and visitors for a range of days, with tables by day, hour, cashier, item and payment type.", |c: ToolCall, a: Span| async move {
            report::build(&desk(&c), &a.from, &a.to, &a.outlet).await
        }),
        McpTool::write("pos_make_offer", "Put an offer to somebody: what it is for, who, the amount, terms and the last day it can be accepted.", |c: ToolCall, a: NewOffer| async move {
            let o = offers::make(&desk(&c), &a).await?;
            Ok(json!({ "id": o.id, "values": o.values }))
        }),
        McpTool::write("pos_counter_offer", "Record the other side's counter-offer on an open offer.", |c: ToolCall, a: Answer| async move {
            let o = offers::counter(&desk(&c), &a.id, a.amount).await?;
            Ok(json!({ "id": o.id, "values": o.values }))
        }),
        McpTool::write("pos_accept_offer", "Accept an offer at the counter-offer if there is one, else at our price. The agreement PDF is then available.", |c: ToolCall, a: One| async move {
            let o = offers::accept(&desk(&c), &a.id).await?;
            Ok(json!({ "id": o.id, "values": o.values }))
        })
        .confirmed(),
        McpTool::write("pos_decline_offer", "Decline an offer.", |c: ToolCall, a: One| async move {
            let o = offers::decline(&desk(&c), &a.id).await?;
            Ok(json!({ "id": o.id, "values": o.values }))
        })
        .confirmed(),
        McpTool::read("pos_settings", "The shop's rules: name on the bill, default tax, discount limit and the poster's link.", |c: ToolCall, _: NoArgs| async move {
            Ok(Rules::load(&desk(&c)).await?.json())
        }),
    ]
}
