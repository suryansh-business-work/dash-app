//! A page at the payment gateway for each issued invoice, when the organization wants that ("Pay online" in Invoice
//! settings, off at first). Finance asks Integrations for a page over what is still due and puts its address on the
//! invoice, so the public page, the PDF and the emails carry it. The page follows the invoice: another amount due
//! closes it and opens a new one, a paid or cancelled invoice closes it. A link somebody typed is never replaced.
//!
//! The page asks for money; it books none. What is paid on it comes as the gateway's payment with the invoice's number
//! and is matched there (`gateway_news.rs`), once.

use crate::billing::minor;
use crate::documents::DocSettings;
use crate::gateway::{REQUESTS, SOURCE};
use crate::gateway_news::to_units;
use crate::intake::BY;
use crate::invoices::{self, is_open};
use crate::locks::hold;
use crate::orders::word;
use crate::routes::{obj, save};
use crate::rules::{number, text};
use crate::wallets;
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use portal_engine::seal::token;
use serde_json::{Map, Value, json};

pub const HEARD: &str = "integrations.checkouts.updated";
const PAGES: &str = "_invoice_pages";
const DAY: i64 = 86_400_000;
/// How long a page stays open, and how long before its end a new one is asked for.
const OPEN_FOR: i64 = 60 * DAY;
const RENEW: i64 = 2 * DAY;

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(PAGES)
}

fn now() -> i64 {
    DateTime::now().timestamp_millis()
}

fn key(org: &str, invoice: &str) -> String {
    format!("{org}|{invoice}")
}

fn lock(invoice: &str) -> String {
    format!("pay-page:{invoice}")
}

/// Asks Integrations. `step` keeps the two questions of one page apart.
async fn ask(records: &Records, org: &str, step: &str, id: &str, values: Value) -> ApiResult<()> {
    let data = json!({ "id": id, "title": id, "changed": [], "values": values });
    let mut ev = Envelope::new(REQUESTS, "finance", org, BY, 0, data);
    ev.id = format!("page-{step}-{id}");
    wallets::send(records, &ev).await
}

/// Puts the page's address on the invoice, or takes `old` off it.
async fn put_url(
    records: &Records,
    org: &str,
    invoice: &str,
    old: &str,
    url: Option<&str>,
) -> ApiResult<()> {
    let Some(r) = records.get(org, "invoices", invoice).await? else {
        return Ok(());
    };
    let is = text(&r.values, "paymentUrl").unwrap_or_default();
    // Only ours is taken off, and only an empty place is filled.
    if is != old || is == url.unwrap_or_default() {
        return Ok(());
    }
    let set = obj(json!({ "paymentUrl": url }));
    save(records, org, "invoices", &r, set, BY)
        .await
        .map(|_| ())
}

/// Makes the page of an invoice what it must be now: none, or one over what is still due.
pub async fn follow(
    records: &Records,
    org: &str,
    docs: &DocSettings,
    invoice: &str,
) -> ApiResult<()> {
    let page = coll(records)
        .find_one(doc! { "_id": key(org, invoice), "orgId": org })
        .await?;
    if page.is_none() && !docs.pay_online {
        return Ok(());
    }
    hold(records, org, &lock(invoice), async {
        let Some(r) = records.get(org, "invoices", invoice).await? else {
            return Ok(());
        };
        let page = coll(records)
            .find_one(doc! { "_id": key(org, invoice), "orgId": org })
            .await?
            .unwrap_or_default();
        let live = matches!(word(&page, "status"), "waiting" | "open");
        let url = word(&page, "url");
        let typed = text(&r.values, "paymentUrl").is_some_and(|u| u != url);
        let due = minor(number(&r.values, "balanceDue"));
        let wanted = docs.pay_online && !typed && is_open(&r) && due > 0;
        let ends = page.get_i64("endsAt").unwrap_or(0);
        let right = page.get_i64("amount") == Ok(due) && ends > now() + RENEW;
        if (live && wanted && right)
            || (!live && !wanted)
            || (!live && page.get_i64("restUntil").unwrap_or(0) > now())
        {
            return Ok(());
        }
        if live {
            let id = word(&page, "request");
            let number = text(&r.values, "number");
            let end = json!({ "kind": "checkout-end", "status": "queued", "requestId": id, "reference": number });
            ask(records, org, "end", id, end).await?;
            over(records, org, invoice, url, "ended", 0).await?;
        }
        if wanted {
            open(records, org, &r, due).await?;
        }
        Ok(())
    })
    .await
}

async fn open(records: &Records, org: &str, r: &RecordView, due: i64) -> ApiResult<()> {
    let v = &r.values;
    let currency = records.currency(org);
    let (id, ends) = (token(16), now() + OPEN_FOR);
    let back = invoices::new_link(records, org, BY, r).await?;
    let no = text(v, "number").unwrap_or_default();
    let title = format!(
        "Invoice {no} from {}",
        invoices::desk(records, org).await?.business()
    );
    let ends_at = DateTime::from_millis(ends)
        .try_to_rfc3339_string()
        .unwrap_or_default();
    // Kept before it is asked: an answer always finds its page.
    let set = doc! {
        "orgId": org, "invoice": &r.id, "request": &id, "amount": due, "status": "waiting", "url": "",
        "endsAt": ends, "restUntil": 0_i64, "error": Bson::Null,
    };
    coll(records)
        .update_one(doc! { "_id": key(org, &r.id) }, doc! { "$set": set })
        .upsert(true)
        .await?;
    let asked = json!({
        "kind": "checkout", "status": "queued", "requestId": id, "reference": no,
        "amount": to_units(crate::billing::major(due), &currency), "currency": currency, "title": title,
        "name": v.get("customer"), "email": v.get("customerEmail"), "phone": v.get("customerPhone"),
        "returnUrl": back.url, "expiresAt": ends_at,
    });
    ask(records, org, "open", &id, asked).await
}

/// The page leads nowhere any more: its address comes off the invoice.
async fn over(
    records: &Records,
    org: &str,
    invoice: &str,
    url: &str,
    status: &str,
    rest_until: i64,
) -> ApiResult<()> {
    let set = doc! { "status": status, "url": "", "restUntil": rest_until };
    coll(records)
        .update_one(doc! { "_id": key(org, invoice) }, doc! { "$set": set })
        .await?;
    if url.is_empty() {
        return Ok(());
    }
    put_url(records, org, invoice, url, None).await
}

/// What Integrations says about a page.
pub async fn heard(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix(SOURCE) else {
        return Ok(());
    };
    let mine = doc! { "orgId": org, "request": id };
    let Some(page) = coll(records).find_one(mine.clone()).await? else {
        return Ok(()); // A page that was replaced since.
    };
    let invoice = word(&page, "invoice").to_owned();
    hold(records, org, &lock(&invoice), async {
        let Some(page) = coll(records).find_one(mine.clone()).await? else {
            return Ok(());
        };
        let said = text(v, "status").unwrap_or_default();
        let url = text(v, "url").unwrap_or_default();
        let is = word(&page, "url");
        match (said.as_str(), word(&page, "status")) {
            ("open", "waiting" | "open") if url.starts_with("https://") => {
                let set = doc! { "status": "open", "url": &url };
                coll(records).update_one(mine, doc! { "$set": set }).await?;
                put_url(records, org, &invoice, is, Some(&url)).await
            }
            // Asked again tomorrow: the gateway may not be connected yet.
            ("failed", "waiting" | "open") => {
                tracing::warn!(org, invoice, error = ?text(v, "error"), "no page to pay an invoice on");
                over(records, org, &invoice, is, "failed", now() + DAY).await
            }
            ("expired" | "ended", "waiting" | "open") => {
                over(records, org, &invoice, is, "ended", 0).await
            }
            _ => Ok(()),
        }
    })
    .await
}

/// After an invoice changed (it was issued, paid, cancelled): its page follows.
pub async fn on_own(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.kind != "finance.invoices.updated" {
        return Ok(());
    }
    let org = ev.org_id.as_str();
    let docs = crate::documents::load(records, org).await?.0;
    follow(
        records,
        org,
        &docs,
        ev.data["id"].as_str().unwrap_or_default(),
    )
    .await
}

/// The hourly round: pages that end soon, that failed, or that a changed setting asks for.
pub async fn sweep(records: &Records, org: &str) -> ApiResult<()> {
    let docs = crate::documents::load(records, org).await?.0;
    let live = doc! { "orgId": org, "status": { "$in": ["waiting", "open"] } };
    let pages: Vec<Document> = coll(records).find(live).await?.try_collect().await?;
    let mut all: std::collections::BTreeSet<String> = pages
        .iter()
        .map(|p| word(p, "invoice").to_owned())
        .collect();
    if docs.pay_online {
        let invoices = crate::routes::every(records, org, "invoices").await?;
        all.extend(invoices.into_iter().filter(is_open).map(|r| r.id));
    }
    for id in all {
        if let Err(e) = follow(records, org, &docs, &id).await {
            tracing::warn!(org, invoice = %id, error = %e.message, "the page of an invoice was not looked after");
        }
    }
    Ok(())
}
