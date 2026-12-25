//! Orders paid online, through the payment gateway the organization connected in Integrations. This portal never sees
//! a key or a card. It asks (`ecomm.payment-requests.created`) for a page where somebody pays exactly what the order
//! still costs, and believes only what Integrations says the gateway said (`integrations.payments.updated`): neither
//! the shopper's browser nor the address they come back to proves anything.
//!
//! Every page that was opened and every refund that was sent is a *try*, with the gateway's numbers, its state and its
//! history. An order has one open page at most, so no two pages can both be paid by a hurried click; should it happen
//! all the same, both payments are counted and what is too much goes back ([`back`]).

mod back;
mod desk;

use crate::in_tx;
use crate::money;
use crate::notices::{self, page_url, shop_name};
use crate::orders::{self, Detail, Event, steps};
use crate::own;
use crate::settings::{Refunds, Settings};
use crate::tx::{Save, Stored, Tx};
use crate::util::{Values, conflict, iso, new_id, now_iso, now_ms, opt, s};
pub use back::{ORIGINAL, all_back, give_back, on_its_way, retry};
pub use desk::{ask_about, ask_again, list, of_order, sweep, view};
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

pub const COLL: &str = "_shop_tries";
/// What is asked of Integrations.
const ASK: &str = "payment-requests";
const PAGES: &str = "integrations.checkouts.updated";
const PAYMENTS: &str = "integrations.payments.updated";
const REFUNDS: &str = "integrations.refunds.updated";
pub const EVENTS: [&str; 3] = [PAGES, PAYMENTS, REFUNDS];
const MISSING: &str = "There is no such payment.";
/// Who writes down what the gateway said.
const GATEWAY: &str = "gateway@ecomm";
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
/// An order is not held longer than this by one new page after the other.
const LONGEST: i64 = 24 * HOUR;
/// How a payment stands before it is over.
const OPEN: [&str; 3] = ["waiting", "open", "authorised"];

/// One page to pay on, or one refund.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Try {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    /// `payment` or `refund`.
    kind: String,
    order: String,
    order_number: String,
    name: String,
    email: String,
    phone: String,
    title: String,
    /// Minor units.
    amount: i64,
    currency: String,
    /// A payment: `waiting` (for its page), `open`, `authorised`, `paid`, `failed`, `ended` or `review` (money came that
    /// does not fit). A refund: `waiting`, `processing`, `refunded` or `failed`.
    status: String,
    url: String,
    provider: String,
    /// The gateway's number of the payment.
    payment: Option<String>,
    /// The gateway's number of the refund.
    refund: Option<String>,
    /// Of a refund: the try that was paid.
    of: Option<String>,
    /// How the shopper paid, in the gateway's word.
    method: String,
    error: String,
    /// What of a payment went back or is on its way back.
    back: i64,
    /// The return a refund is for.
    returned: Option<String>,
    /// The refund somebody had already written down by hand.
    record: Option<String>,
    /// The order while the page is open: there is one at most.
    live: Option<String>,
    /// Every number it was asked under, the newest last.
    requests: Vec<String>,
    by: String,
    events: Vec<Event>,
    ends_at: i64,
    asked_at: i64,
    created_at: i64,
    updated_at: i64,
}

pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let all = records.db.collection::<Document>(COLL);
    for keys in [
        doc! { "orgId": 1, "createdAt": -1 },
        doc! { "orgId": 1, "order": 1 },
        doc! { "orgId": 1, "requests": 1 },
        doc! { "orgId": 1, "status": 1, "askedAt": 1 },
    ] {
        all.create_index(IndexModel::builder().keys(keys).build())
            .await?;
    }
    for (key, only) in [
        ("live", doc! { "live": { "$type": "string" } }),
        ("refund", doc! { "refund": { "$type": "string" } }),
        (
            "payment",
            doc! { "payment": { "$type": "string" }, "kind": "payment" },
        ),
    ] {
        let options = IndexOptions::builder()
            .name(format!("one_{key}"))
            .unique(true)
            .partial_filter_expression(only)
            .build();
        let index = IndexModel::builder().keys(doc! { "orgId": 1, key: 1 });
        all.create_index(index.options(options).build()).await?;
    }
    Ok(())
}

/* ------------------------------ amounts of a gateway ------------------------------ */

/// The digits after the point of a currency's amounts.
fn decimals(currency: &str) -> u32 {
    match currency.to_ascii_uppercase().as_str() {
        "BIF" | "CLP" | "DJF" | "GNF" | "JPY" | "KMF" | "KRW" | "MGA" | "PYG" | "RWF" | "UGX"
        | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// An amount as a gateway writes it, in the currency's smallest unit; None when that cannot say it.
fn units(minor: i64, currency: &str) -> Option<i64> {
    match decimals(currency) {
        0 => (minor % 100 == 0).then_some(minor / 100),
        3 => minor.checked_mul(10),
        _ => Some(minor),
    }
}

/// The other way; None for parts of a hundredth.
fn minor(units: i64, currency: &str) -> Option<i64> {
    match decimals(currency) {
        0 => units.checked_mul(100),
        3 => (units % 10 == 0).then_some(units / 10),
        _ => Some(units),
    }
}

/* ------------------------------------ a try ------------------------------------ */

impl Try {
    fn event(&mut self, by: &str, kind: &str, text: impl Into<String>, note: &str) {
        self.events.push(Event {
            at: now_iso(),
            kind: kind.to_owned(),
            text: text.into(),
            note: note.chars().take(500).collect(),
            by: by.to_owned(),
        });
        let many = self.events.len().saturating_sub(50);
        self.events.drain(..many);
        self.updated_at = now_ms();
    }

    fn open(&self) -> bool {
        self.kind == "payment" && OPEN.contains(&self.status.as_str())
    }

    /// What can still go back of a payment.
    fn left(&self) -> i64 {
        if self.kind == "payment" && self.status == "paid" {
            self.amount - self.back
        } else {
            0
        }
    }

    /// The page leads nowhere any more.
    fn over(&mut self, status: &str) {
        status.clone_into(&mut self.status);
        self.live = None;
        self.url.clear();
    }

    /// What Integrations is asked.
    fn asked(&self, paid: Option<&str>) -> Value {
        let mut v = json!({
            "kind": if self.kind == "refund" { "refund" } else { "checkout" }, "status": "queued",
            "requestId": self.requests.last(), "reference": self.order_number,
            "amount": units(self.amount, &self.currency), "currency": self.currency,
        });
        if let Some(payment) = paid {
            v["paymentId"] = json!(payment);
            return v;
        }
        let number = self.order_number.replace('/', "%2F");
        let back = page_url(&self.org_id, &format!("/pay?order={number}&back=1"));
        for (k, x) in [
            ("title", &self.title),
            ("name", &self.name),
            ("email", &self.email),
            ("phone", &self.phone),
            ("returnUrl", &back),
            ("expiresAt", &iso(DateTime::from_millis(self.ends_at))),
        ] {
            v[k] = json!(x);
        }
        v
    }

    /// Sends the newest question, for the first time or again: the same number is never done twice.
    async fn send(&mut self, tx: &mut Tx<'_>, paid: Option<&str>) -> ApiResult<()> {
        self.asked_at = now_ms();
        let id = self.requests.last().cloned().unwrap_or_default();
        tx.ask(ASK, &id, &self.asked(paid)).await
    }

    async fn add(&self, tx: &mut Tx<'_>) -> ApiResult<()> {
        tx.insert(COLL, own::write(self)?).await
    }

    async fn save(&self, tx: &mut Tx<'_>) -> ApiResult<()> {
        let mut set = own::write(self)?;
        set.remove("_id");
        let one = doc! { "_id": &self.id, "orgId": tx.org };
        tx.update(COLL, one, doc! { "$set": set }).await?;
        Ok(())
    }
}

async fn find(tx: &mut Tx<'_>, mut filter: Document) -> ApiResult<Option<Try>> {
    filter.insert("orgId", tx.org);
    let found = tx.find_one(COLL, filter).await?;
    found.map(own::read).transpose()
}

/// The payments of an order, the oldest first.
async fn paid_ones(tx: &mut Tx<'_>, order: &str) -> ApiResult<Vec<Try>> {
    let filter = doc! { "orgId": tx.org, "order": order, "kind": "payment", "status": "paid" };
    let found = tx.find(COLL, filter, doc! { "createdAt": 1 }, 100).await?;
    found.into_iter().map(own::read).collect()
}

/* ------------------------------------ paying ------------------------------------ */

/// Opens a page for what is due on the order, or answers the one that is open.
pub async fn start(
    tx: &mut Tx<'_>,
    order: &Stored,
    d: &Detail,
    settings: &Settings,
) -> ApiResult<Try> {
    let v = order.values();
    let due = d.due(s(v, "status") == "cancelled");
    if d.test || due == 0 || v.get("payOnDelivery") == Some(&json!(true)) {
        return Err(conflict("Nothing is to be paid online for this order."));
    }
    if !settings.online.on {
        return Err(conflict("The shop takes no online payments at the moment."));
    }
    let currency = tx.records.currency(tx.org);
    if units(due, &currency).is_none() {
        let why = "This total cannot be paid online: the currency has no smaller coins.";
        return Err(conflict(why));
    }
    let now = now_ms();
    if let Some(t) = find(tx, doc! { "live": order.id() }).await? {
        let same = t.amount == due && t.currency == currency && t.ends_at > now + 5 * MINUTE;
        if same || t.status == "authorised" {
            return Ok(t);
        }
        close(tx, order.id()).await?;
    }
    let shop = shop_name(tx.records, tx.org, settings).await?;
    let number = s(v, "number");
    let id = new_id();
    let mut t = Try {
        org_id: tx.org.to_owned(),
        kind: "payment".into(),
        order: order.id().to_owned(),
        order_number: number.to_owned(),
        name: s(v, "customerName").to_owned(),
        email: s(v, "email").to_owned(),
        phone: s(v, "phone").to_owned(),
        title: format!("Order {number} at {shop}"),
        amount: due,
        currency,
        status: "waiting".into(),
        live: Some(order.id().to_owned()),
        requests: vec![id.clone()],
        by: tx.actor.email.clone(),
        ends_at: now + settings.online.minutes * MINUTE,
        created_at: now,
        id,
        ..Try::default()
    };
    t.event(&tx.actor.email, "asked", "Asked for a page to pay on", "");
    t.send(tx, None).await?;
    t.add(tx).await?;
    Ok(t)
}

/// The shopper wants to pay an order that waits: its products are kept a little longer, but not for ever.
pub async fn pay_now(records: &Records, org: &str, id: &str, by: &Actor) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    in_tx!(records, org, by, |tx| {
        let order = tx.live(orders::MODULE, id, orders::MISSING).await?;
        let mut d: Detail = order.detail()?;
        let t = start(tx, &order, &d, &settings).await?;
        let made = DateTime::parse_rfc3339_str(&order.view.created_at).ok();
        let most = made.map_or(0, DateTime::timestamp_millis) + LONGEST;
        let until = t.ends_at.min(most);
        if !d.quiet || d.pay_until.is_some_and(|at| at >= until) {
            return Ok(order);
        }
        d.pay_until = Some(until);
        tx.save(
            orders::MODULE,
            &order,
            order.values(),
            Some(&d),
            Save::Figure,
        )
        .await
    })
}

/// Closes the page of an order, when one is open: what it asks for is no longer right. Somebody may have paid on it in
/// this very moment; then that payment is still heard.
pub async fn close(tx: &mut Tx<'_>, order: &str) -> ApiResult<()> {
    let Some(mut t) = find(tx, doc! { "live": order }).await? else {
        return Ok(());
    };
    t.over("ended");
    let by = tx.actor.email.clone();
    t.event(&by, "ended", "The page to pay on was closed", "");
    let end = json!({ "kind": "checkout-end", "status": "queued", "requestId": t.id, "reference": t.order_number });
    tx.ask(ASK, &t.id, &end).await?;
    t.save(tx).await
}

/* ----------------------------- what the gateway says ----------------------------- */

/// What Integrations heard from the gateway. Only Integrations counts, and only for the organization it names.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(v) = ev.data.get("values").and_then(Value::as_object) else {
        return Ok(());
    };
    if ev.source != "integrations" {
        return Ok(());
    }
    let source = ev.data.get("source").and_then(Value::as_str);
    let mine = format!("{}.{ASK}:", records.def.id);
    let request = source.and_then(|s| s.strip_prefix(&mine));
    let org = &ev.org_id;
    let done = match (ev.kind.as_str(), request) {
        (PAGES, Some(id)) => page(records, org, id, v).await,
        (PAYMENTS, Some(id)) => payment(records, org, id, v).await,
        (REFUNDS, request) => back::heard(records, org, request, v).await,
        _ => Ok(()),
    };
    done.map_err(|e| e.message)
}

/// A page was opened, or is over.
async fn page(records: &Records, org: &str, request: &str, v: &Values) -> ApiResult<()> {
    let by = Actor::person(GATEWAY);
    in_tx!(records, org, &by, |tx| {
        let one = doc! { "requests": request, "kind": "payment" };
        let Some(mut t) = find(tx, one).await?.filter(Try::open) else {
            return Ok(());
        };
        let error = s(v, "error");
        match s(v, "status") {
            "open" if t.status == "waiting" => {
                let url = s(v, "url");
                if !url.starts_with("https://") {
                    return Ok(());
                }
                t.status = "open".into();
                t.url = url.to_owned();
                s(v, "provider").clone_into(&mut t.provider);
                t.event(GATEWAY, "open", "The page is open", "");
            }
            "failed" => {
                t.over("failed");
                error.clone_into(&mut t.error);
                t.event(GATEWAY, "failed", "No page could be opened", error);
            }
            "expired" | "ended" => {
                t.over("ended");
                t.event(GATEWAY, "ended", "Nobody paid on the page", error);
            }
            _ => return Ok(()),
        }
        t.save(tx).await
    })
}

/// Somebody paid, or tried to.
async fn payment(records: &Records, org: &str, request: &str, v: &Values) -> ApiResult<()> {
    let by = Actor::person(GATEWAY);
    let Some(pid) = opt(v, "providerPaymentId") else {
        return Ok(());
    };
    let settings = Settings::of(records, org).await?;
    in_tx!(records, org, &by, |tx| {
        let one = doc! { "requests": request, "kind": "payment" };
        let Some(mut t) = find(tx, one).await? else {
            return Ok(());
        };
        match s(v, "status") {
            "captured" => {}
            "authorised" if matches!(t.status.as_str(), "waiting" | "open") => {
                t.status = "authorised".into();
                let text = "The money is reserved and not taken yet";
                t.event(GATEWAY, "authorised", text, pid);
                return t.save(tx).await;
            }
            "failed" if t.open() => {
                let error = s(v, "error");
                if t.error != error || t.status == "authorised" {
                    t.status = if t.url.is_empty() { "waiting" } else { "open" }.into();
                    error.clone_into(&mut t.error);
                    t.event(GATEWAY, "refused", "A payment did not go through", error);
                    return t.save(tx).await;
                }
                return Ok(());
            }
            _ => return Ok(()),
        }
        if t.payment.as_deref() == Some(pid) {
            // Told twice.
            return Ok(());
        }
        if t.payment.is_some() {
            // A second payment on the same page: it counts as a try of its own, once.
            let id = format!("{}-{pid}", t.id);
            if find(tx, doc! { "_id": &id }).await?.is_some() {
                return Ok(());
            }
            t = Try {
                id,
                requests: vec![],
                events: vec![],
                payment: None,
                back: 0,
                created_at: now_ms(),
                ..t
            };
            t.add(tx).await?;
        }
        t.payment = Some(pid.to_owned());
        t.error.clear();
        s(v, "method").clone_into(&mut t.method);
        s(v, "provider").clone_into(&mut t.provider);
        book(tx, t, v, &settings).await
    })
}

/// Counts a payment the gateway has on the order it was for.
async fn book(tx: &mut Tx<'_>, mut t: Try, v: &Values, settings: &Settings) -> ApiResult<()> {
    let amount = v.get("amount").and_then(Value::as_i64);
    let same = amount.is_some() && amount == units(t.amount, &t.currency);
    let fits = same && s(v, "currency").eq_ignore_ascii_case(&t.currency);
    let pid = t.payment.clone().unwrap_or_default();
    let order = tx.maybe(orders::MODULE, &t.order).await?;
    let Some(order) = order.filter(|_| fits) else {
        t.over("review");
        let text = "Money came in that does not fit the order";
        t.event(GATEWAY, "review", text, &pid);
        t.save(tx).await?;
        if let Some(o) = tx.maybe(orders::MODULE, &t.order).await? {
            let subject = format!("Look at a payment for order {}", t.order_number);
            let lines = vec![
                "The gateway took another amount than the order costs. It was not counted.".into(),
                format!("The gateway's number of the payment is {pid}."),
            ];
            notices::team(tx, settings, subject, lines, &o).await?;
        }
        return Ok(());
    };
    t.over("paid");
    t.event(GATEWAY, "paid", "Paid", &pid);
    t.save(tx).await?;
    let d: Detail = order.detail()?;
    let due = d.due(s(order.values(), "status") == "cancelled");
    let input = steps::Pay {
        method: listed(tx, &t.method),
        reference: pid,
        ..steps::Pay::default()
    };
    // Another page asks for money that is no longer due.
    close(tx, &t.order).await?;
    let saved = steps::received(tx, &order, d, t.amount, &input, settings).await?;
    let over = t.amount - due;
    if over <= 0 {
        return Ok(());
    }
    if settings.online.refunds == Refunds::Auto {
        let mut d: Detail = saved.detail()?;
        let why = "The order did not need this money any more.";
        give_back(tx, &saved, &mut d, over, why, None).await?;
        steps::keep(tx, &saved, saved.values().clone(), &d).await?;
        return Ok(());
    }
    let shown = money::shown(over, &t.currency);
    let subject = format!("{shown} too much was paid for order {}", t.order_number);
    let lines = vec![
        "The payment came after the order was cancelled or paid another way.".into(),
        "Give the money back on the order's page.".into(),
    ];
    notices::team(tx, settings, subject, lines, &saved).await
}

/// The shop's own word for how somebody paid at the gateway.
fn listed(tx: &Tx<'_>, method: &str) -> String {
    let known = tx.records.choices(tx.org, "payments", "method");
    let has = |m: &str| known.iter().any(|(k, _)| k == m);
    let word = match method.to_lowercase().as_str() {
        "upi" | "wallet" => "wallet".to_owned(),
        other => other.to_owned(),
    };
    if !word.is_empty() && has(&word) {
        word
    } else {
        "online-payment".into()
    }
}

/// [`state`], after the page of the gateway was made or a few seconds passed.
pub async fn ready(records: &Records, org: &str, o: &Stored) -> ApiResult<Value> {
    let mut now = state(records, org, o).await?;
    for _ in 0..10 {
        if now["status"] != "waiting" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        now = state(records, org, o).await?;
    }
    Ok(now)
}

/// What a shopper sees of the payment of an order.
pub async fn state(records: &Records, org: &str, o: &Stored) -> ApiResult<Value> {
    let d: Detail = o.detail()?;
    let cancelled = s(o.values(), "status") == "cancelled";
    let mine = doc! { "orgId": org, "order": o.id(), "kind": "payment" };
    let newest = doc! { "createdAt": -1 };
    let all = records.db.collection::<Document>(COLL);
    let t: Option<Try> = all
        .find_one(mine)
        .sort(newest)
        .await?
        .map(own::read)
        .transpose()?;
    let status = match &t {
        _ if cancelled => "cancelled",
        _ if d.due(false) == 0 => "paid",
        None => "none",
        Some(t) if matches!(t.status.as_str(), "authorised" | "review") => "checking",
        Some(t) => &t.status,
    };
    let open = t.as_ref().filter(|t| t.open());
    Ok(json!({
        "number": o.values()["number"], "status": status, "due": money::major(d.due(cancelled)),
        "url": open.map(|t| &t.url).filter(|u| !u.is_empty()),
        // The gateway's own words are for the shop; a shopper hears that it did not work.
        "refused": t.as_ref().is_some_and(|t| !t.error.is_empty()),
        "until": d.pay_until.filter(|_| d.quiet).map(|at| iso(DateTime::from_millis(at))),
        "waits": d.quiet && !cancelled,
    }))
}

async fn one(records: &Records, org: &str, id: &str) -> ApiResult<Try> {
    let filter = doc! { "_id": id, "orgId": org };
    let found = records
        .db
        .collection::<Document>(COLL)
        .find_one(filter)
        .await?;
    own::read(found.ok_or_else(|| ApiError::not_found(MISSING))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_amounts_as_gateways_do() {
        for (amount, currency, whole) in [
            (12_345, "EUR", Some(12_345)),
            (12_300, "JPY", Some(123)),
            (12_345, "jpy", None),
            (12_345, "KWD", Some(123_450)),
        ] {
            assert_eq!(units(amount, currency), whole, "{currency}");
            if let Some(w) = whole {
                assert_eq!(minor(w, currency), Some(amount), "{currency}");
            }
        }
        assert_eq!(minor(1234, "KWD"), None);
    }
}
