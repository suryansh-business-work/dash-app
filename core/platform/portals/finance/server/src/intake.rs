//! Money customers pay in other portals, kept in the payment log without typing it in: payments on the Client portal's
//! invoices, and what the shop writes into its own money log (payments and refunds of orders). Every event carries the
//! other portal's record, so the same event again changes nothing, and a payment Finance already refunded or matched
//! to an invoice is never moved back.

use crate::billing::{major, minor};
use crate::gateway_news;
use crate::invoices::{MONEY_LOCK, matches_of};
use crate::locks::hold;
use crate::orders;
use crate::payments::refunded_values;
use crate::reconcile;
use crate::routes::{obj, save, status_of};
use crate::rules::{number, text};
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};

/// What other portals say about money customers paid.
pub const EVENTS: [&str; 13] = [
    "bookings.payments.created",
    "client.invoices.created",
    "client.invoices.updated",
    "client.payments.created",
    "client.payments.updated",
    "ecomm.orders.created",
    "ecomm.orders.updated",
    "ecomm.payments.created",
    "ecomm.returns.created",
    "ecomm.returns.updated",
    "ecomm.vendor-payouts.created",
    "dine.payments.created",
    "pos.sales.created",
];
/// Who a payment belongs to, as its invoice or order says: a payment's own event carries only the id of it.
const ABOUT: &str = "_intake_about";
/// Who wrote a payment that came by event.
pub const BY: &str = "finance@events";
pub const SHOP: &str = "Shop";

/// A portal that takes money for its orders and writes its own money log.
struct Till {
    portal: &'static str,
    /// The gateway its payments carry here.
    name: &'static str,
    prefix: &'static str,
    /// The field with the number of what was paid, and what people call it.
    number: &'static str,
    noun: &'static str,
    /// The kind of refund (an option of `refunds.kind`).
    kind: &'static str,
}

const SHOP_TILL: Till = Till {
    portal: "ecomm",
    name: SHOP,
    prefix: "SHOP",
    number: "orderNumber",
    noun: "order",
    kind: "order",
};
const BOOKINGS_TILL: Till = Till {
    portal: "bookings",
    name: "Bookings",
    prefix: "BOOK",
    number: "bookingNumber",
    noun: "booking",
    kind: "cancellation",
};

impl Till {
    fn of(portal: &str) -> &'static Self {
        if portal == BOOKINGS_TILL.portal {
            &BOOKINGS_TILL
        } else {
            &SHOP_TILL
        }
    }

    /// What the log of a refund says.
    fn said(&self) -> &'static str {
        if self.portal == BOOKINGS_TILL.portal {
            "refunded by the booking desk"
        } else {
            "refunded in the shop"
        }
    }

    fn source(&self, id: &str) -> String {
        format!("{}.payments:{id}", self.portal)
    }
}
const ONLINE: &str = "Razorpay";

pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !EVENTS.contains(&ev.kind.as_str()) {
        return Ok(());
    }
    let Some(v) = ev.data["values"].as_object() else {
        return Ok(());
    };
    let id = ev.data["id"].as_str().unwrap_or_default();
    match ev.kind.as_str() {
        "client.payments.created" | "client.payments.updated" => {
            reconcile::remember_payment(records, ev, id, v).await?;
            client(records, ev, id, v).await
        }
        "ecomm.returns.created" | "ecomm.returns.updated" => {
            orders::remember(records, ev, id, v).await
        }
        "ecomm.payments.created" | "bookings.payments.created" => {
            let till = Till::of(&ev.source);
            if text(v, "kind").as_deref() == Some("refund") {
                till_refund(records, till, ev, id, v).await
            } else {
                till_payment(records, till, ev, id, v).await
            }
        }
        "dine.payments.created" | "pos.sales.created" => at_the_table(records, ev, id, v).await,
        "ecomm.vendor-payouts.created" => seller_payout(records, ev, id, v).await,
        _ => {
            remember(records, ev, id, v).await?;
            if ev.source != "ecomm" {
                return reconcile::remember_invoice(records, ev, id, v).await;
            }
            orders::remember(records, ev, id, v).await?;
            orders::failed(records, ev, id, v).await
        }
    }
}

/// Keeps an invoice's or order's number and customer for the payments that come for it.
async fn remember(
    records: &Records,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let number = text(v, "number").unwrap_or_default();
    let email = text(v, "email").unwrap_or_default();
    let what = text(v, "title").unwrap_or_default();
    let about: Collection<Document> = records.db.collection(ABOUT);
    about
        .update_one(
            doc! { "_id": format!("{org}|{}|{id}", ev.source) },
            doc! { "$set": { "orgId": org, "number": &number, "email": &email, "what": &what } },
        )
        .upsert(true)
        .await?;
    if ev.source != "ecomm" || number.is_empty() || email.is_empty() {
        return Ok(());
    }
    // The order may arrive after its payment.
    let mine = obj(json!({ "gateway": SHOP, "gatewayOrderId": number, "customerEmail": null }));
    for p in records.all(org, "payments", &mine).await? {
        let set = obj(json!({ "customerEmail": email }));
        save(records, org, "payments", &p, set, BY).await?;
    }
    Ok(())
}

async fn about_of(records: &Records, org: &str, portal: &str, id: &str) -> ApiResult<Document> {
    let about: Collection<Document> = records.db.collection(ABOUT);
    Ok(about
        .find_one(doc! { "_id": format!("{org}|{portal}|{id}") })
        .await?
        .unwrap_or_default())
}

/// The id of the record a `ref` field links to (an event carries the id itself).
fn linked(v: &Map<String, Value>, key: &str) -> String {
    text(v, key).unwrap_or_default()
}

/// A short, unique payment number for money that came from another portal.
pub fn numbered(prefix: &str, id: &str) -> String {
    let tail: String = id.chars().filter(char::is_ascii_alphanumeric).collect();
    let from = tail.len().saturating_sub(12);
    format!("{prefix}-{}", tail[from..].to_uppercase())
}

/// Saves a payment, or moves the one this source made on. Once Finance used the money its record stays as it is.
async fn put(
    records: &Records,
    org: &str,
    source: &str,
    values: Map<String, Value>,
) -> ApiResult<()> {
    hold(records, org, MONEY_LOCK, async {
        let Some(now) = records.find_by_source(org, "payments", source).await? else {
            if gateway_news::adopt(records, org, source, &values).await? {
                return Ok(());
            }
            records
                .create(
                    org,
                    "payments",
                    &crate::rules::stamped("payments", values, None),
                    Some(source.to_owned()),
                    &Actor::person(BY),
                )
                .await?;
            return Ok(());
        };
        let used = number(&now.values, "refundedAmount") > 0.0
            || !matches_of(records, org, "payment", &now.id)
                .await?
                .is_empty();
        let back =
            text(&values, "status").as_deref() == Some("pending") && status_of(&now) != "pending";
        let mut set = values;
        set.remove("reference");
        let same = set.iter().all(|(k, v)| {
            now.values.get(k) == Some(v)
                || (v.is_null() && now.values.get(k).is_none_or(Value::is_null))
        });
        if !used && !back && !same {
            save(records, org, "payments", &now, set, BY).await?;
        }
        Ok(())
    })
    .await
}

/// A restaurant's order or a counter's bill that was paid online. The gateway tells of the same money, so it is known by its
/// id; everything else of these two portals comes by the reactions in `portal.json`.
async fn at_the_table(
    records: &Records,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let Some(payment) = text(v, "gatewayPayment") else {
        return Ok(());
    };
    let counter = ev.source == "pos";
    let pick = |pos: &str, dine: &str| text(v, if counter { pos } else { dine });
    let total = number(v, if counter { "total" } else { "amount" });
    let values = obj(json!({
        "reference": pick("number", "label"),
        "customer": text(v, "customerName"),
        "method": known_method(&pick("paymentType", "method").unwrap_or_default()),
        "gatewayPaymentId": payment,
        "total": major(minor(total)),
        "status": "success",
        "paidAt": pick("soldAt", "at"),
        "notes": if counter { "Counter POS bill" } else { "Dine" },
    }));
    let source = format!("{}:{id}", ev.kind.trim_end_matches(".created"));
    put(records, &ev.org_id, &source, values).await
}

/// A payment on a Client portal invoice: waiting while the team checks it, received once confirmed, failed when the
/// team turned it down.
async fn client(
    records: &Records,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let status = match text(v, "status").as_deref() {
        Some("submitted") => "pending",
        Some("confirmed") => "success",
        Some("rejected") => "failed",
        _ => return Ok(()),
    };
    let about = about_of(records, org, "client", &linked(v, "invoice")).await?;
    let word = |k: &str| about.get_str(k).unwrap_or_default().trim().to_owned();
    let method = text(v, "method").unwrap_or_default();
    let online = method == "razorpay";
    let reference = text(v, "reference");
    let by = text(v, "submittedBy").filter(|_| !online);
    let invoice = match (word("number"), word("what")) {
        (n, w) if n.is_empty() => w,
        (n, w) if w.is_empty() => format!("Invoice {n}"),
        (n, w) => format!("Invoice {n}: {w}"),
    };
    let day = text(v, "paidOn").map(|d| format!("{d}T00:00:00Z"));
    let values = obj(json!({
        "reference": numbered("CLIENT", id),
        "customer": by.clone().unwrap_or_else(|| "Client".into()),
        "customerEmail": by,
        "description": if invoice.is_empty() { "Client invoice".into() } else { invoice },
        "method": known_method(&method),
        "gateway": if online { json!(ONLINE) } else { Value::Null },
        "gatewayPaymentId": if online { json!(reference) } else { Value::Null },
        "bankReference": if online { Value::Null } else { json!(reference) },
        "total": major(minor(number(v, "amount"))),
        "status": status,
        "paidAt": if status == "success" { json!(day) } else { Value::Null },
        "error": if status == "failed" {
            json!(text(v, "decisionNote").unwrap_or_else(|| "The payment was not found.".into()))
        } else {
            Value::Null
        },
    }));
    put(records, org, &format!("client.payments:{id}"), values).await
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// A payment method of another portal as one of Finance's own.
pub fn known_method(given: &str) -> &'static str {
    match given {
        "upi" => "upi",
        "card" => "card",
        "cash" => "cash",
        "bank-transfer" => "bank-transfer",
        "wallet" => "wallet",
        "netbanking" => "netbanking",
        _ => "other",
    }
}

/// Money a shop or the booking desk took.
async fn till_payment(
    records: &Records,
    till: &Till,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let order = text(v, till.number).unwrap_or_default();
    let about = about_of(records, org, till.portal, &linked(v, "order")).await?;
    let told = text(v, "email");
    let email = about
        .get_str("email")
        .ok()
        .or(told.as_deref())
        .filter(|e| !e.is_empty());
    let values = obj(json!({
        "reference": numbered(till.prefix, id),
        "customer": text(v, "customerName").unwrap_or_else(|| "Customer".into()),
        "customerEmail": email,
        "description": capital(&format!("{} {order}", till.noun)).trim(),
        "method": known_method(&text(v, "method").unwrap_or_default()),
        "gateway": till.name, "gatewayOrderId": order, "bankReference": text(v, "reference"),
        "total": major(minor(number(v, "amount"))),
        "status": "success", "paidAt": ev.occurred_at, "notes": text(v, "note"),
    }));
    put(records, org, &till.source(id), values).await
}

/// A payout the shop owes one of its sellers: a payout record waiting for review, once however often it is told. The
/// shop hears what becomes of it from this record's own events, whose source names the shop's payout.
async fn seller_payout(
    records: &Records,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let source = format!("ecomm.vendor-payouts:{id}");
    if records
        .find_by_source(org, "payouts", &source)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let seq = text(v, "number").unwrap_or_default();
    let values = obj(json!({
        "payee": text(v, "payee").unwrap_or_else(|| "Seller".into()), "payeeEmail": text(v, "payeeEmail"), "kind": "partner",
        "description": text(v, "description"), "periodStart": text(v, "periodStart"), "periodEnd": text(v, "periodEnd"),
        "collected": number_of(v, "gross"), "gross": number_of(v, "gross"), "commission": major(minor(number(v, "commission")) + minor(number(v, "fee"))),
        "amountRequested": number_of(v, "amount"), "status": "pending", "request": seq, "requestTitle": format!("Shop seller payout {seq}").trim(),
    }));
    let values = crate::rules::stamped("payouts", values, None);
    records
        .create(org, "payouts", &values, Some(source), &Actor::person(BY))
        .await?;
    Ok(())
}

/// A sum as Finance keeps it: whole cents.
fn number_of(v: &Map<String, Value>, key: &str) -> f64 {
    major(minor(number(v, key)))
}

/// Finishes the refunds Finance asked for on the order, as far as the shop's refund pays them, and answers what is
/// left of it. One the gateway finished already is only tied to the shop's. Their amounts are off the payments already.
async fn finish_asked(
    records: &Records,
    till: &Till,
    ev: &Envelope,
    (id, mut left): (&str, i64),
    v: &Map<String, Value>,
    order: &str,
) -> ApiResult<i64> {
    let org = &ev.org_id;
    let reference = text(v, "reference");
    let mut mine = orders::refunds_of(records, org, till.name, order).await?;
    mine.retain(|r| {
        let done = status_of(r) == "refunded"
            && text(&r.values, "shopRefund").is_none()
            && text(&r.values, "gatewayRefundId").is_some();
        done || orders::is_open(r)
    });
    // The one the shop names goes first.
    mine.sort_by_key(|r| reference.is_none() || text(&r.values, "gatewayRefundId") != reference);
    for r in mine {
        let amount = minor(number(&r.values, "amount"));
        if amount > left {
            continue;
        }
        left -= amount;
        if status_of(&r) == "refunded" {
            let set = obj(json!({ "shopRefund": id }));
            save(records, org, "refunds", &r, set, BY).await?;
            continue;
        }
        let set = obj(json!({
            "status": "refunded", "refundedAt": ev.occurred_at, "error": null, "shopRefund": id,
            "gatewayRefundId": text(v, "reference").or_else(|| text(&r.values, "gatewayRefundId")),
            "attempts": number(&r.values, "attempts").max(1.0),
            "log": crate::routes::log_line(&r, &ev.actor, till.said(), ""),
        }));
        save(records, org, "refunds", &r, set, BY).await?;
    }
    Ok(left)
}

/// Money the shop or the booking desk gave back: a finished refund here, taken off the order's payments, the latest first.
async fn till_refund(
    records: &Records,
    till: &Till,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let source = till.source(id);
    let order = text(v, till.number).unwrap_or_default();
    hold(records, org, MONEY_LOCK, async {
        let taken = obj(json!({ "shopRefund": id }));
        if records
            .find_by_source(org, "refunds", &source)
            .await?
            .is_some()
        {
            return Ok(());
        }
        // The same event again goes on where it stopped.
        let done: i64 = records
            .all(org, "refunds", &taken)
            .await?
            .iter()
            .map(|r| minor(number(&r.values, "amount")))
            .sum();
        let left = minor(number(v, "amount")) - done;
        let amount = finish_asked(records, till, ev, (id, left), v, &order).await?;
        if amount <= 0 {
            return Ok(());
        }
        let mine = obj(json!({ "gateway": till.name, "gatewayOrderId": order }));
        let mut paid: Vec<RecordView> = records
            .all(org, "payments", &mine)
            .await?
            .into_iter()
            .filter(|p| matches!(status_of(p).as_str(), "success" | "partially-refunded"))
            .collect();
        paid.reverse();
        let first = paid.first();
        let note = text(v, "note").unwrap_or_else(|| format!("Refund of {} {order}", till.noun));
        let mode = match known_method(&text(v, "method").unwrap_or_default()) {
            "cash" => "cash",
            "bank-transfer" => "bank-transfer",
            "upi" => "upi",
            _ => "to-source",
        };
        let values = obj(json!({
            "reference": numbered(till.prefix, id), "shopRefund": id,
            "payment": first.map(|p| p.id.clone()),
            "paymentReference": first.and_then(|p| text(&p.values, "reference")),
            "customer": text(v, "customerName"),
            "customerEmail": first.and_then(|p| text(&p.values, "customerEmail")),
            "kind": till.kind, "amount": major(amount), "mode": mode, "status": "refunded", "attempts": 1,
            "orderTotal": first.map(|p| number(&p.values, "total")),
            "reason": note, "gatewayRefundId": text(v, "reference"), "initiatedBy": ev.actor, "refundedAt": ev.occurred_at,
            "log": json!([{ "at": ev.occurred_at, "by": ev.actor, "action": till.said(), "note": null }]).to_string(),
        }));
        records
            .create(
                org,
                "refunds",
                &crate::rules::stamped("refunds", values, None),
                Some(source.clone()),
                &Actor::person(BY),
            )
            .await?;
        let mut left = amount;
        for p in &paid {
            let (total, back) = (number(&p.values, "total"), number(&p.values, "refundedAmount"));
            let part = left.min(minor(total) - minor(back));
            if part <= 0 {
                continue;
            }
            left -= part;
            let set = refunded_values(total, major(minor(back) + part));
            save(records, org, "payments", p, set, BY).await?;
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_methods_of_other_portals() {
        assert_eq!(
            numbered("SHOP", "0192f0c1-aaaa-bbbb-cccc-1234567890ab"),
            "SHOP-1234567890AB"
        );
        assert_eq!(numbered("CLIENT", "p1"), "CLIENT-P1");
        for m in [
            "upi",
            "card",
            "cash",
            "bank-transfer",
            "wallet",
            "netbanking",
        ] {
            assert_eq!(known_method(m), m);
        }
        assert_eq!(known_method("cheque"), "other");
    }
}
