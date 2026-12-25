//! Invoices of suppliers: filed against an order by the supplier, approved or rejected by an owner or admin, paid in Finance.
//!
//! Money is booked once. Finance books an order when all of it came (`booked: order`), unless an invoice of it was approved
//! before: then its invoices are booked, each by itself (`booked: invoices`). An invoice that is approved after the goods were
//! booked takes that expense over: Finance gets the invoiced amount for it, and the invoice is paid when the expense is.

use crate::buying::{currency_in, key, rate_of};
use crate::contacts::{Signed, app};
use crate::kit::{
    Get, Values, conflict, find, invalid, locked, must, notice, now_ms, patch, rupees, stamp, vals,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use portal_engine::calendar::day_number;
use portal_engine::error::ApiResult;
use portal_engine::files;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

pub const MODULE: &str = "supplier-invoices";
/// How many invoices one order may have.
const MOST: usize = 20;

pub async fn of_order(records: &Records, org: &str, order: &str) -> ApiResult<Vec<RecordView>> {
    find(records, org, MODULE, json!({ "order": order })).await
}

/// The file as a browser reads it: its name and its content in base64.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Sent {
    pub name: String,
    pub data: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewInvoice {
    pub number: String,
    /// With tax, in the currency of the order.
    pub amount: f64,
    pub tax: Option<f64>,
    pub date: String,
    /// The day it should be paid by; empty for none.
    pub due_on: String,
    pub note: String,
    pub file: Sent,
}

impl NewInvoice {
    fn check(&self) -> ApiResult<()> {
        let number = self.number.trim().chars().count();
        if number == 0 || number > 60 {
            return Err(invalid("number", "Write the number of the invoice."));
        }
        if rupees(self.amount) <= 0.0 || self.amount > 1e9 {
            return Err(invalid("amount", "Write the amount, above zero."));
        }
        let tax = self.tax.unwrap_or(0.0);
        if !(0.0..self.amount).contains(&tax) {
            return Err(invalid("tax", "The tax is part of the amount."));
        }
        let day =
            day_number(&self.date).ok_or_else(|| invalid("date", "Enter the invoice date."))?;
        if !self.due_on.is_empty() && day_number(&self.due_on).is_none_or(|due| due < day) {
            let why = "Enter a day on or after the invoice date.";
            return Err(invalid("dueOn", why));
        }
        if self.note.chars().count() > 2000 {
            return Err(invalid("note", "Use up to 2000 letters."));
        }
        Ok(())
    }
}

/// Keeps the file when it is a PDF or a picture that is small enough.
async fn keep(records: &Records, org: &str, by: &str, sent: &Sent) -> ApiResult<Value> {
    let field = records.module(MODULE)?.field("file");
    let most = field.map_or(0, |f| f.max_bytes());
    let bytes = STANDARD.decode(&sent.data).unwrap_or_default();
    if bytes.is_empty() {
        return Err(invalid("file", "Add the invoice as a file."));
    }
    if bytes.len() as u64 > most {
        return Err(invalid("file", "Use a file of at most 10 MB."));
    }
    let name = files::clean_name(&sent.name);
    let kind = files::sniff(&bytes, &name).filter(|m| field.is_some_and(|f| f.accepts(m)));
    let kind = kind.ok_or_else(|| invalid("file", "Use a PDF or a picture."))?;
    let saved = files::save(records, org, by, &name, kind, &bytes).await?;
    Ok(saved.json())
}

/// The supplier files an invoice. A number is used once by each supplier; only a rejected invoice may come again under its
/// number, and then takes the place of the old one.
pub async fn file(
    records: &Records,
    org: &str,
    s: &Signed,
    order: &str,
    n: &NewInvoice,
) -> ApiResult<RecordView> {
    n.check()?;
    // Written the same way always, so that `inv-7` and `INV-7` are one invoice.
    let number = n.number.trim().to_uppercase();
    let supplier = &s.supplier;
    locked(records, org, &format!("supplier:{}", supplier.id), async {
        let o = must(records, org, "purchase-orders", order).await?;
        if !["sent", "partly", "received"].contains(&o.s("status")) {
            return Err(conflict("This order takes no invoice."));
        }
        let same = json!({ "supplier": supplier.id, "number": number });
        let before = find(records, org, MODULE, same).await?.into_iter().next();
        if before.as_ref().is_some_and(|b| b.s("status") != "rejected") {
            return Err(invalid("number", "You sent an invoice with this number already."));
        }
        if before.is_none() && of_order(records, org, order).await?.len() >= MOST {
            return Err(conflict("This order has too many invoices."));
        }
        let kept = keep(records, org, &app().email, &n.file).await?;
        let v = vals(json!({
            "label": format!("Invoice {number} for {}", o.s("number")), "number": number, "supplier": supplier.id, "supplierName": supplier.s("name"),
            "order": o.id, "status": "submitted", "amount": rupees(n.amount), "tax": rupees(n.tax.unwrap_or(0.0)), "currency": currency_in(records, org, &o),
            "worth": rupees(n.amount * rate_of(&o)), "date": n.date, "dueOn": n.due_on, "file": kept, "note": n.note.trim(),
            "sentBy": s.contact.s("name"), "sentEmail": s.contact.s("email"), "sentAt": stamp(now_ms()),
        }));
        match before {
            Some(b) => {
                let mut again = v;
                again.extend(vals(json!({ "decidedBy": null, "decidedAt": null, "reason": null })));
                patch(records, org, MODULE, &b.id, &again, &app()).await
            }
            None => records.create(org, MODULE, &v, None, &app()).await,
        }
    })
    .await
}

fn waiting(i: &RecordView) -> ApiResult<()> {
    if i.s("status") == "submitted" {
        Ok(())
    } else {
        Err(conflict("This invoice was decided already."))
    }
}

/// Whether Finance booked the goods of the order, as this portal told it.
fn goods_booked(o: &RecordView) -> bool {
    let before = o.s("booked").is_empty() && o.s("status") == "received" && o.f("received") > 0.0;
    o.s("booked") == "order" || before
}

/// The invoice goes to Finance to be paid, without booking the goods a second time.
pub async fn approve(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let order = must(records, org, MODULE, id).await?.s("order").to_owned();
    locked(records, org, &key(&order), async {
        let i = must(records, org, MODULE, id).await?;
        waiting(&i)?;
        let o = must(records, org, "purchase-orders", &order).await?;
        if o.s("status") == "cancelled" {
            return Err(conflict("The order is cancelled. Reject the invoice."));
        }
        let worth = i.f("worth");
        let mut mine = vals(json!({ "status": "approved", "decidedBy": who.email, "decidedAt": stamp(now_ms()) }));
        let mut theirs = Values::new();
        let paid = !o.s("paidOn").is_empty();
        // What Finance paid for the goods and no invoice stands for yet.
        let open = o.f("paid") - o.f("billed");
        if goods_booked(&o) && (!paid || open >= 1.0) {
            if paid && worth > open + 1.0 {
                return Err(conflict(format!(
                    "Finance paid {} for these goods already, less than this invoice. Reject it and ask for one with that amount.",
                    rupees(open)
                )));
            }
            mine.insert("booked".into(), json!("order"));
            if paid {
                mine.extend(vals(json!({ "status": "paid", "paidOn": o.s("paidOn") })));
            }
            theirs.extend(vals(json!({ "booked": "order", "billed": rupees(o.f("billed") + worth) })));
        } else {
            mine.insert("booked".into(), json!("invoice"));
            if !goods_booked(&o) {
                theirs.insert("booked".into(), json!("invoices"));
            }
        }
        if o.s("bill").is_empty() {
            theirs.insert("bill".into(), json!(i.s("number")));
        }
        // The order first: should the second write fail, the goods are not booked twice when they come.
        patch(records, org, "purchase-orders", &order, &theirs, who).await?;
        patch(records, org, MODULE, id, &mine, who).await
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct No {
    pub reason: String,
}

pub async fn reject(
    records: &Records,
    org: &str,
    id: &str,
    n: &No,
    who: &Actor,
) -> ApiResult<RecordView> {
    let reason = n.reason.trim();
    if reason.is_empty() || reason.chars().count() > 1000 {
        let why = "Say why, in up to 1000 letters: the supplier reads this.";
        return Err(invalid("reason", why));
    }
    let i = must(records, org, MODULE, id).await?;
    let after = locked(records, org, &key(i.s("order")), async {
        waiting(&must(records, org, MODULE, id).await?)?;
        let v = json!({ "status": "rejected", "reason": reason, "decidedBy": who.email, "decidedAt": stamp(now_ms()) });
        patch(records, org, MODULE, id, &vals(v), who).await
    })
    .await?;
    let subject = format!("{} was not accepted", after.s("label"));
    let body = format!(
        "{reason}\n\nYou can send it again: {}",
        crate::contacts::link(org)
    );
    let more = json!({ "order": after.s("order") });
    let to = ("email", after.s("sentEmail"));
    notice(records, org, to, "invoice", (&subject, &body), more).await?;
    Ok(after)
}

/// Finance paid an expense: the invoice it stands for, or those that took over the expense of an order.
pub async fn paid(records: &Records, org: &str, source: &str, v: &Values) -> ApiResult<()> {
    if v.s("status") != "paid" {
        return Ok(());
    }
    let who = Actor::person("finance@inventory");
    let done = vals(
        json!({ "status": "paid", "paidOn": v.s("paidOn"), "reference": v.s("paymentReference") }),
    );
    if let Some(id) = source.strip_prefix("inventory.supplier-invoices:") {
        let i = records.get(org, MODULE, id).await?;
        if i.is_some_and(|i| i.s("status") == "approved") {
            patch(records, org, MODULE, id, &done, &who).await?;
        }
        return Ok(());
    }
    let Some(order) = source.strip_prefix("inventory.purchase-orders:") else {
        return Ok(());
    };
    locked(records, org, &key(order), async {
        let o = records.get(org, "purchase-orders", order).await?;
        if !o.is_some_and(|o| o.deleted_at.is_none() && o.s("paidOn").is_empty()) {
            return Ok(());
        }
        let settled = vals(json!({ "paid": v.f("amount"), "paidOn": v.s("paidOn") }));
        patch(records, org, "purchase-orders", order, &settled, &who).await?;
        for i in of_order(records, org, order).await? {
            if i.s("status") == "approved" && i.s("booked") == "order" {
                patch(records, org, MODULE, &i.id, &done, &who).await?;
            }
        }
        Ok(())
    })
    .await
}
