//! A guest pays an order online from the table QR, through the payment gateway the organization connected in
//! Integrations. This portal never sees a key or a card: it asks for a page (`pos.payment-requests.created`, a
//! `checkout`) and believes only what Integrations says (`integrations.checkouts.updated` with the page,
//! `integrations.payments.updated` with the money). A paid order is marked paid online; it is then billed at the counter
//! with the payment type "online".

use crate::desk::{Desk, minor, now_ms, refuse, text, values};
use crate::orders::{self, Online};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};

pub const PAGES: &str = "integrations.checkouts.updated";
pub const PAYMENTS: &str = "integrations.payments.updated";
const ASK: &str = "pos.payment-requests";
/// A page stays open half an hour.
const OPEN_MS: i64 = 30 * 60_000;

/// An amount in the smallest unit the gateway counts, from minor units (hundredths).
pub fn units(cents: i64, currency: &str) -> Option<i64> {
    let whole = ["JPY", "KRW", "VND", "CLP", "XAF", "XOF", "UGX"];
    let thousandths = ["BHD", "KWD", "OMR", "JOD", "TND"];
    let c = currency.to_ascii_uppercase();
    if whole.contains(&c.as_str()) {
        (cents % 100 == 0).then_some(cents / 100)
    } else if thousandths.contains(&c.as_str()) {
        Some(cents * 10)
    } else {
        Some(cents)
    }
}

/// Asks for a page to pay what is left of an order; `back` is where the guest returns (the table's page).
pub async fn ask(d: &Desk<'_>, id: &str, back: &str) -> ApiResult<Value> {
    let mut o = orders::load(d, id).await?;
    if !orders::LIVE.contains(&o.status()) || o.status() == "placed" {
        return Err(refuse("This order cannot be paid now."));
    }
    if text(&o.rec.values, "payment") == "online" {
        return Err(refuse("This order is paid."));
    }
    if let Some(p) = o
        .detail
        .pay
        .as_ref()
        .filter(|p| p.status == "open" || p.status == "waiting")
    {
        return Ok(json!({ "status": p.status, "url": p.url }));
    }
    let currency = d.currency();
    let cents = minor(crate::desk::num(&o.rec.values, "total"));
    let Some(amount) = units(cents, &currency).filter(|a| *a > 0) else {
        return Err(refuse("This order cannot be paid online."));
    };
    let request = uuid::Uuid::new_v4().simple().to_string();
    let until = DateTime::from_millis(now_ms() + OPEN_MS)
        .try_to_rfc3339_string()
        .unwrap_or_default();
    let number = text(&o.rec.values, "number").to_owned();
    let asked = json!({
        "kind": "checkout", "status": "queued", "requestId": request, "reference": number, "amount": amount, "currency": currency,
        "title": format!("Order {number}"), "name": text(&o.rec.values, "guestName"), "phone": text(&o.rec.values, "guestPhone"),
        "email": "", "returnUrl": back, "expiresAt": until,
    });
    if d.r.events {
        let data =
            json!({ "id": request, "title": "", "values": asked, "changed": [], "source": null });
        let ev = Envelope::new(&format!("{ASK}.created"), "pos", d.org, d.email(), 0, data);
        d.r.db
            .collection::<mongodb::bson::Document>(OUTBOX)
            .insert_one(ev.outbox_doc())
            .await?;
    }
    o.detail.pay = Some(Online {
        request,
        status: "waiting".into(),
        url: String::new(),
        amount: crate::desk::major(cents),
    });
    orders::keep(d, &o).await?;
    Ok(json!({ "status": "waiting", "url": "" }))
}

/// What Integrations says about a page or a payment of this portal.
pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.source != "integrations" {
        return Ok(());
    }
    let mine = format!("{ASK}:");
    let Some(request) = ev
        .data
        .get("source")
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix(&mine))
    else {
        return Ok(());
    };
    let v = ev.data.get("values").cloned().unwrap_or_default();
    let said = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let d = Desk {
        r: records,
        org: &ev.org_id,
        who: Actor::person("gateway@pos"),
        boss: false,
    };
    let found = d
        .find(orders::MODULE, doc! { "detail.pay.request": request })
        .await
        .map_err(|e| e.message)?;
    let Some(rec) = found.into_iter().next() else {
        return Ok(());
    };
    let mut o = orders::load(&d, &rec.id).await.map_err(|e| e.message)?;
    let Some(pay) = o.detail.pay.as_mut() else {
        return Ok(());
    };
    let status = said("status");
    let paid = match (ev.kind.as_str(), status.as_str()) {
        (PAGES, "open") if said("url").starts_with("https://") && pay.status == "waiting" => {
            pay.status = "open".into();
            pay.url = said("url");
            false
        }
        (PAGES, "failed" | "expired" | "ended") if pay.status != "paid" => {
            pay.status = if status == "failed" {
                "failed"
            } else {
                "ended"
            }
            .into();
            pay.url.clear();
            false
        }
        (PAYMENTS, "captured") if pay.status != "paid" => {
            let want = units(minor(pay.amount), &d.currency());
            let fits = v.get("amount").and_then(Value::as_i64) == want
                && said("currency").eq_ignore_ascii_case(&d.currency());
            pay.status = if fits { "paid" } else { "review" }.into();
            pay.url.clear();
            fits
        }
        _ => return Ok(()),
    };
    orders::keep(&d, &o).await.map_err(|e| e.message)?;
    if paid {
        d.change(
            orders::MODULE,
            &o.rec,
            values(json!({ "payment": "online" })),
        )
        .await
        .map_err(|e| e.message)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_in_the_gateways_units() {
        assert_eq!(
            (
                units(1050, "inr"),
                units(1000, "JPY"),
                units(1050, "JPY"),
                units(1050, "KWD")
            ),
            (Some(1050), Some(10), None, Some(10500))
        );
    }
}
