//! Money through the payment gateway the organization connected in Integrations: a guest pays an order from the table QR,
//! a customer pays a bill from the QR the counter shows (`qr.rs`), and a refund goes back to such a payment (`asks.rs`).
//! This portal never sees a key or a card: it asks (`pos.payment-requests.created`, a `checkout` or a `refund`) and
//! believes only what Integrations says (`integrations.checkouts.updated` with the page, `integrations.payments.updated`
//! with the money, `integrations.refunds.updated` with what went back). An order paid online is then billed at the
//! counter with that payment on the bill.

use crate::desk::{Desk, major, minor, now_ms, num, refuse, text, values};
use crate::orders::{self, Online};
use crate::{asks, qr, sales};
use mongodb::bson::{DateTime, doc};
use portal_engine::checkout::units;
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};

pub const PAGES: &str = "integrations.checkouts.updated";
pub const PAYMENTS: &str = "integrations.payments.updated";
pub const REFUNDS: &str = "integrations.refunds.updated";
const ASK: &str = "pos.payment-requests";
/// A page stays open half an hour.
const OPEN_MS: i64 = 30 * 60_000;

/// Sends a request to Integrations. `request` is our own id of it; the answers name it.
pub async fn send(d: &Desk<'_>, request: &str, mut asked: Value) -> ApiResult<()> {
    if !d.r.events {
        return Ok(());
    }
    asked["status"] = json!("queued");
    asked["requestId"] = json!(request);
    let data =
        json!({ "id": request, "title": "", "values": asked, "changed": [], "source": null });
    let ev = Envelope::new(&format!("{ASK}.created"), "pos", d.org, d.email(), 0, data);
    d.r.db
        .collection::<mongodb::bson::Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    Ok(())
}

/// A page to pay on: what for, who pays, how much and where they return.
pub struct Wanted<'a> {
    pub reference: &'a str,
    pub title: &'a str,
    pub name: &'a str,
    pub phone: &'a str,
    pub cents: i64,
    pub back: &'a str,
}

/// Asks for a page to pay on; answers our id of it.
pub async fn page(d: &Desk<'_>, w: &Wanted<'_>) -> ApiResult<String> {
    let currency = d.currency();
    let Some(amount) = units(w.cents, &currency).filter(|a| *a > 0) else {
        return Err(refuse("This cannot be paid online."));
    };
    let request = uuid::Uuid::new_v4().simple().to_string();
    let until = DateTime::from_millis(now_ms() + OPEN_MS).try_to_rfc3339_string();
    let asked = json!({
        "kind": "checkout", "reference": w.reference, "amount": amount, "currency": currency, "title": w.title, "name": w.name,
        "phone": w.phone, "email": "", "returnUrl": w.back, "expiresAt": until.unwrap_or_default(),
    });
    send(d, &request, asked).await?;
    Ok(request)
}

/// What Integrations says of a page or its payment.
pub enum Said {
    Open(String),
    Failed,
    Ended,
    /// The money came: the gateway's id of it, how it was paid, and whether it is what was asked for.
    Paid(sales::Online, bool),
}

/// Reads an answer about a page for `cents`.
fn said(d: &Desk<'_>, kind: &str, v: &Value, cents: i64) -> Option<Said> {
    let of = |k: &str| v[k].as_str().unwrap_or_default();
    match (kind, of("status")) {
        (PAGES, "open") if of("url").starts_with("https://") => {
            Some(Said::Open(of("url").to_owned()))
        }
        (PAGES, "failed") => Some(Said::Failed),
        (PAGES, "expired" | "ended") => Some(Said::Ended),
        (PAYMENTS, "captured") => {
            let currency = d.currency();
            let fits = v["amount"].as_i64() == units(cents, &currency)
                && of("currency").eq_ignore_ascii_case(&currency);
            let paid = sales::Online {
                payment: of("providerPaymentId").to_owned(),
                cents,
                method: of("method").to_owned(),
            };
            Some(Said::Paid(paid, fits))
        }
        _ => None,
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
    let cents = minor(num(&o.rec.values, "total"));
    let v = &o.rec.values;
    let number = text(v, "number");
    let wanted = Wanted {
        reference: number,
        title: &format!("Order {number}"),
        name: text(v, "guestName"),
        phone: text(v, "guestPhone"),
        cents,
        back,
    };
    let request = page(d, &wanted).await?;
    o.detail.pay = Some(Online {
        request,
        status: "waiting".into(),
        url: String::new(),
        amount: major(cents),
        ..Online::default()
    });
    orders::keep(d, &o).await?;
    Ok(json!({ "status": "waiting", "url": "" }))
}

/// What Integrations says about a page, a payment or a refund of this portal.
pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.source != "integrations" {
        return Ok(());
    }
    let mine = format!("{ASK}:");
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(request) = source.strip_prefix(&mine) else {
        return Ok(());
    };
    let d = Desk {
        r: records,
        org: &ev.org_id,
        who: Actor::person("gateway@pos"),
        boss: false,
    };
    let v = &ev.data["values"];
    let done = async {
        if ev.kind == REFUNDS {
            return asks::heard(&d, request, v).await;
        }
        if let Some(q) = qr::find(&d, request).await? {
            return match said(&d, &ev.kind, v, q.cents) {
                Some(news) => qr::heard(&d, q, news).await,
                None => Ok(()),
            };
        }
        of_order(&d, request, &ev.kind, v).await
    };
    done.await
        .map_err(|e: portal_engine::error::ApiError| e.message)
}

/// News of the page of an order that a guest pays from the table.
async fn of_order(d: &Desk<'_>, request: &str, kind: &str, v: &Value) -> ApiResult<()> {
    let found = d
        .find(orders::MODULE, doc! { "detail.pay.request": request })
        .await?;
    let Some(rec) = found.into_iter().next() else {
        return Ok(());
    };
    let mut o = orders::load(d, &rec.id).await?;
    let total = minor(num(&o.rec.values, "total"));
    let live = orders::LIVE.contains(&o.status());
    let Some(pay) = o.detail.pay.as_mut().filter(|p| p.status != "paid") else {
        return Ok(());
    };
    let Some(news) = said(d, kind, v, minor(pay.amount)) else {
        return Ok(());
    };
    pay.url.clear();
    pay.status = match news {
        Said::Open(url) if matches!(pay.status.as_str(), "waiting" | "open") => {
            pay.url = url;
            "open"
        }
        Said::Open(_) => return Ok(()),
        Said::Failed => "failed",
        Said::Ended => "ended",
        Said::Paid(p, fits) => {
            (pay.payment, pay.method) = (p.payment, p.method);
            // More than the order costs now, or an order that is closed: a person looks at it.
            if fits && live && p.cents <= total {
                "paid"
            } else {
                "review"
            }
        }
    }
    .into();
    let paid = pay.status == "paid";
    orders::keep(d, &o).await?;
    if paid {
        let set = values(json!({ "payment": "online" }));
        d.change(orders::MODULE, &o.rec, set).await?;
    }
    Ok(())
}
