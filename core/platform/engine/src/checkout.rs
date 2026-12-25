//! Paying a portal's record online, through the payment gateway the organization connected in Integrations. A portal never
//! sees a key or a card: it asks for a page (`<portal>.payment-requests.created`, a `checkout`) and believes only what
//! Integrations says (`integrations.checkouts.updated` with the page, `integrations.payments.updated` with the money).
//!
//! An extension listens to [`HEARD`], gives each event to [`heard`], and writes the payment down when it answers one.

use crate::error::ApiResult;
use crate::events::{Envelope, OUTBOX};
use crate::kit::{conflict, now_ms, stamp};
use crate::records::Records;
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

const PAGES: &str = "integrations.checkouts.updated";
const PAYMENTS: &str = "integrations.payments.updated";
pub const HEARD: [&str; 2] = [PAGES, PAYMENTS];
const COLL: &str = "_checkouts";
/// A page stays open half an hour.
const OPEN_MS: i64 = 30 * 60_000;

/// An amount in the smallest unit the gateway counts, from hundredths; none when that cannot say it.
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

/// What is paid for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ask<'a> {
    /// The id of the record that is paid.
    pub about: &'a str,
    /// Its number, as people know it.
    pub reference: &'a str,
    pub title: &'a str,
    pub name: &'a str,
    pub phone: &'a str,
    pub email: &'a str,
    /// Where the customer returns.
    pub back: &'a str,
    pub amount: f64,
}

/// Money that came for a record.
#[derive(Debug, Clone, PartialEq)]
pub struct Paid {
    pub about: String,
    pub amount: f64,
    /// The gateway's id of the payment: the books know the money by it.
    pub payment: String,
}

/// A page as its customer sees it: `waiting` (for its address), `open`, `paid`, `failed`, `ended` or `review` (money came
/// that does not fit).
fn shown(page: &Document) -> Value {
    json!({ "status": page.get_str("status").unwrap_or("ended"), "url": page.get_str("url").unwrap_or_default() })
}

pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "about": 1, "at": -1 })
        .build();
    let pages = records.db.collection::<Document>(COLL);
    pages.create_index(index).await.map(|_| ())
}

/// The newest page of a record, if there is one.
pub async fn page(records: &Records, org: &str, about: &str) -> ApiResult<Option<Value>> {
    let pages = records.db.collection::<Document>(COLL);
    let mine = doc! { "orgId": org, "about": about };
    let last = pages.find_one(mine).sort(doc! { "at": -1 }).await?;
    Ok(last.as_ref().map(shown))
}

/// [`page`], once Integrations has answered or a few seconds have passed: a phone then opens it without asking again.
pub async fn ready(records: &Records, org: &str, about: &str) -> ApiResult<Option<Value>> {
    let mut now = page(records, org, about).await?;
    for _ in 0..10 {
        if now.as_ref().is_none_or(|p| p["status"] != "waiting") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        now = page(records, org, about).await?;
    }
    Ok(now)
}

/// Asks for a page to pay `a.amount`; a page still open for the same amount is given again.
pub async fn ask(records: &Records, org: &str, by: &str, a: Ask<'_>) -> ApiResult<Value> {
    let currency = records.currency(org);
    #[allow(clippy::cast_possible_truncation)]
    let cents = (a.amount * 100.0).round() as i64;
    let Some(amount) = units(cents, &currency).filter(|n| *n > 0) else {
        return Err(conflict("This cannot be paid online."));
    };
    let pages = records.db.collection::<Document>(COLL);
    let still = doc! {
        "orgId": org, "about": a.about, "amount": amount, "status": { "$in": ["waiting", "open"] }, "at": { "$gt": now_ms() - OPEN_MS },
    };
    if let Some(open) = pages.find_one(still).await? {
        return Ok(shown(&open));
    }
    let request = uuid::Uuid::new_v4().simple().to_string();
    let fresh = doc! {
        "_id": &request, "orgId": org, "about": a.about, "amount": amount, "cents": cents, "currency": &currency, "status": "waiting", "url": "", "at": now_ms(),
    };
    pages.insert_one(&fresh).await?;
    if records.events {
        let values = json!({
            "kind": "checkout", "status": "queued", "requestId": request, "reference": a.reference, "amount": amount, "currency": currency,
            "title": a.title, "name": a.name, "phone": a.phone, "email": a.email, "returnUrl": a.back, "expiresAt": stamp(now_ms() + OPEN_MS),
        });
        let data =
            json!({ "id": request, "title": "", "values": values, "changed": [], "source": null });
        let portal = &records.def.id;
        let kind = format!("{portal}.payment-requests.created");
        let ev = Envelope::new(&kind, portal, org, by, 0, data);
        let outbox = records.db.collection::<Document>(OUTBOX);
        outbox.insert_one(ev.outbox_doc()).await?;
    }
    Ok(shown(&fresh))
}

/// What Integrations says about a page or a payment of this portal: the page is kept up to date, and money that fits is
/// answered once.
pub async fn heard(records: &Records, ev: &Envelope) -> Result<Option<Paid>, String> {
    if ev.source != "integrations" || !HEARD.contains(&ev.kind.as_str()) {
        return Ok(None);
    }
    let mine = format!("{}.payment-requests:", records.def.id);
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(request) = source.strip_prefix(&mine) else {
        return Ok(None);
    };
    let v = &ev.data["values"];
    let said = |k: &str| v[k].as_str().unwrap_or_default();
    let pages = records.db.collection::<Document>(COLL);
    let one = doc! { "_id": request, "orgId": &ev.org_id };
    let Some(now) = pages
        .find_one(one.clone())
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let (status, url, from) = match (ev.kind.as_str(), said("status")) {
        (PAGES, "open") if said("url").starts_with("https://") => {
            ("open", said("url"), vec!["waiting"])
        }
        (PAGES, "failed") => ("failed", "", vec!["waiting", "open"]),
        (PAGES, "expired" | "ended") => ("ended", "", vec!["waiting", "open"]),
        (PAYMENTS, "captured") => {
            let fits = v["amount"].as_i64() == now.get_i64("amount").ok()
                && said("currency")
                    .eq_ignore_ascii_case(now.get_str("currency").unwrap_or_default());
            let status = if fits { "paid" } else { "review" };
            (status, "", vec!["waiting", "open", "failed", "ended"])
        }
        _ => return Ok(None),
    };
    let mut only = one;
    only.insert("status", doc! { "$in": from });
    let set = doc! { "$set": { "status": status, "url": url } };
    let done = pages
        .update_one(only, set)
        .await
        .map_err(|e| e.to_string())?;
    #[allow(clippy::cast_precision_loss)]
    let amount = now.get_i64("cents").unwrap_or(0) as f64 / 100.0;
    let about = now.get_str("about").unwrap_or_default().to_owned();
    Ok(
        (done.modified_count == 1 && status == "paid").then_some(Paid {
            about,
            amount,
            payment: said("providerPaymentId").to_owned(),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::units;

    #[test]
    fn counts_in_the_gateways_units() {
        let said = [
            units(1050, "inr"),
            units(1000, "JPY"),
            units(1050, "JPY"),
            units(1050, "KWD"),
        ];
        assert_eq!(said, [Some(1050), Some(10), None, Some(10500)]);
    }
}
