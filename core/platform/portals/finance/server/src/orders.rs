//! Orders and returns of the shop, as far as money goes: what was paid, what went back and what is still owed to the
//! customer. The shop's events keep one small copy per order and return here (`_shop_orders`, `_shop_returns`); the
//! refunds queue, the cancellations dashboard and the check against what was reported (`reconcile.rs`) read them.

use crate::alerts::{self, Alert};
use crate::billing::{major, minor};
use crate::intake::SHOP;
use crate::locks::is_duplicate;
use crate::payments::{self, RefundRequest};
use crate::routes::{obj, one_error, refuse, status_of, view};
use crate::rules::{self, number, text};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::calendar::{add_days, day_number};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const ORDERS: &str = "_shop_orders";
const RETURNS: &str = "_shop_returns";
/// Money owed to a customer for this many days is stuck.
pub const STUCK_DAYS: i64 = 3;
/// Records asked for in one query.
pub const CHUNK: usize = 5000;

/// "changed-mind" as people read it: "Changed mind".
fn words(value: &str) -> String {
    let plain = value.replace(['-', '_'], " ");
    let mut c = plain.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Keeps what an order or a return says about money; an older event never replaces a newer one.
pub async fn remember(
    records: &Records,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let org = &ev.org_id;
    let t = |k: &str| text(v, k).unwrap_or_default();
    let cash = |k: &str| minor(number(v, k));
    let mut facts = doc! {
        "orgId": org, "number": t("number"), "status": t("status"), "customer": t("customerName"),
        "email": t("email"), "items": t("items"), "at": &ev.occurred_at,
    };
    let coll = if ev.kind.starts_with("ecomm.returns.") {
        facts.extend(doc! {
            "order": t("order"), "orderNumber": t("orderNumber"), "amount": cash("refundAmount"),
            "reason": words(&t("reason")), "since": text(v, "receivedAt").unwrap_or_else(|| ev.occurred_at.clone()),
        });
        RETURNS
    } else {
        facts.extend(doc! {
            "coupon": t("discountCode"), "discount": cash("discount"), "phone": t("phone"),
            "total": cash("total"), "paid": cash("paid"), "refunded": cash("refunded"),
            "reason": words(&t("cancelReason")), "since": t("cancelledAt"),
            "test": rules::flag(v, "test") == Some(true),
        });
        ORDERS
    };
    keep_newer(records, coll, org, id, facts).await
}

/// Keeps `facts` (with their time `at`) as the copy of another portal's record, unless a newer one is kept.
pub async fn keep_newer(
    records: &Records,
    coll: &str,
    org: &str,
    id: &str,
    facts: Document,
) -> ApiResult<()> {
    let coll: Collection<Document> = records.db.collection(coll);
    let at = facts.get_str("at").unwrap_or_default().to_owned();
    let done = coll
        .update_one(
            doc! { "_id": format!("{org}|{id}"), "at": { "$lte": at } },
            doc! { "$set": facts },
        )
        .upsert(true)
        .await;
    match done {
        Err(e) if !is_duplicate(&e) => Err(e.into()),
        _ => Ok(()),
    }
}

/// What the lists of orders, returns and the client portal's invoices are asked by.
pub async fn ensure_indexes(records: &Records) -> ApiResult<()> {
    for (coll, key) in [
        (ORDERS, "at"),
        (ORDERS, "number"),
        (ORDERS, "status"),
        (RETURNS, "status"),
        ("_client_invoices", "at"),
        ("_client_payments", "invoice"),
    ] {
        let coll: Collection<Document> = records.db.collection(coll);
        let index = IndexModel::builder().keys(doc! { "orgId": 1, key: 1 });
        coll.create_index(index.build()).await?;
    }
    Ok(())
}

/// The copies of one kind of an organization that match, the newest change first; practice orders are left out.
pub async fn some(
    records: &Records,
    coll: &str,
    org: &str,
    more: Document,
) -> ApiResult<Vec<Document>> {
    let coll: Collection<Document> = records.db.collection(coll);
    let mut mine = doc! { "orgId": org, "test": { "$ne": true } };
    mine.extend(more);
    let found = coll.find(mine).sort(doc! { "at": -1 }).await?;
    Ok(found.try_collect().await?)
}

/// The shop's order with this number.
pub async fn numbered(records: &Records, org: &str, number: &str) -> ApiResult<Option<Document>> {
    let mine = doc! { "number": number };
    Ok(some(records, ORDERS, org, mine).await?.into_iter().next())
}

/// An order as the page of its payment shows it: what was bought, the coupon and who to call.
pub fn shown(d: &Document) -> Value {
    let cash = |k: &str| major(d.get_i64(k).unwrap_or(0));
    json!({
        "number": word(d, "number"), "status": word(d, "status"), "items": word(d, "items"),
        "coupon": word(d, "coupon"), "discount": cash("discount"), "total": cash("total"),
        "customer": word(d, "customer"), "email": word(d, "email"), "phone": word(d, "phone"),
    })
}

pub fn word<'a>(d: &'a Document, key: &str) -> &'a str {
    d.get_str(key).unwrap_or_default()
}

/// An order as a refund's page shows it.
pub fn facts(d: &Document) -> Value {
    json!({
        "number": word(d, "number"), "status": word(d, "status"), "customer": word(d, "customer"),
        "items": word(d, "items"), "reason": word(d, "reason"), "total": major(sum(d, "total")),
        "paid": major(sum(d, "paid")), "refunded": major(sum(d, "refunded")),
    })
}

pub fn sum(d: &Document, key: &str) -> i64 {
    d.get_i64(key).unwrap_or(0)
}

/// The order's own id: its document's, without the organization.
fn id_of(d: &Document) -> &str {
    word(d, "_id").split_once('|').map_or("", |(_, id)| id)
}

/// Tells the team when an order people paid for is cancelled.
pub async fn failed(
    records: &Records,
    ev: &Envelope,
    id: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let left = number(v, "paid") - number(v, "refunded");
    let now = ev.data["changed"]
        .as_array()
        .is_some_and(|c| c.iter().any(|k| k == "status"));
    let cancelled = text(v, "status").as_deref() == Some("cancelled");
    if !(now && cancelled && left > 0.0) || rules::flag(v, "test") == Some(true) {
        return Ok(());
    }
    let order = text(v, "number").unwrap_or_default();
    let why = words(&text(v, "cancelReason").unwrap_or_default());
    let mut body = format!(
        "Order {order} was cancelled after {} was paid.\nTo give back: {}",
        money(number(v, "paid"), &records.currency(&ev.org_id)),
        money(left, &records.currency(&ev.org_id))
    );
    if !why.is_empty() {
        body.push_str(&format!("\nReason: {why}"));
    }
    let alert = Alert {
        event: "order-failed",
        amount: Some(left),
        subject: format!("A paid order failed: {order}"),
        body,
        record: format!("orders:{id}"),
    };
    alerts::queue(records, &ev.org_id, crate::intake::BY, &alert).await?;
    Ok(())
}

/// One amount the shop owes a customer.
struct Owed {
    kind: &'static str,
    key: String,
    order: String,
    number: String,
    facts: Document,
    amount: i64,
    since: String,
}

fn days_since(day: &str, today: &str) -> i64 {
    match (
        day_number(day.get(..10).unwrap_or_default()),
        day_number(today),
    ) {
        (Some(a), Some(b)) => (b - a).max(0),
        _ => 0,
    }
}

/// Cancelled orders with money left on them, and returns whose money did not go back yet.
async fn owed(records: &Records, org: &str) -> ApiResult<Vec<Owed>> {
    let mut out = Vec::new();
    let more = doc! { "status": "cancelled", "$expr": { "$gt": ["$paid", "$refunded"] } };
    for d in some(records, ORDERS, org, more).await? {
        let left = sum(&d, "paid") - sum(&d, "refunded");
        let since = [word(&d, "since"), word(&d, "at")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        out.push(Owed {
            kind: "cancelled",
            key: id_of(&d).to_owned(),
            order: id_of(&d).to_owned(),
            number: word(&d, "number").to_owned(),
            amount: left,
            since: since.to_owned(),
            facts: d,
        });
    }
    let open = doc! { "status": { "$in": ["approved", "received"] }, "amount": { "$gt": 0 } };
    for d in some(records, RETURNS, org, open).await? {
        let amount = sum(&d, "amount");
        out.push(Owed {
            kind: "return",
            key: id_of(&d).to_owned(),
            order: word(&d, "order").to_owned(),
            number: word(&d, "orderNumber").to_owned(),
            amount,
            since: word(&d, "since").to_owned(),
            facts: d,
        });
    }
    out.sort_by(|a, b| a.since.cmp(&b.since));
    Ok(out)
}

pub async fn payments_of(records: &Records, org: &str, order: &str) -> ApiResult<Vec<RecordView>> {
    paid_at(records, org, SHOP, order).await
}

/// The payments another portal (`gateway`: "Shop", "Bookings") told of for one of its numbers.
async fn paid_at(
    records: &Records,
    org: &str,
    gateway: &str,
    order: &str,
) -> ApiResult<Vec<RecordView>> {
    let mine = obj(json!({ "gateway": gateway, "gatewayOrderId": order }));
    records.all(org, "payments", &mine).await
}

/// The live records of a module that match, with only the fields in `few` when it names some. Unlike
/// `Records::all` it has no most, so it is asked for little at a time.
pub async fn found(
    records: &Records,
    org: &str,
    module: &str,
    more: Document,
    few: &[&str],
) -> ApiResult<Vec<RecordView>> {
    let mut mine = doc! { "orgId": org, "deletedAt": Bson::Null };
    mine.extend(more);
    let mut only = Document::new();
    for key in few {
        only.insert(format!("values.{key}"), 1);
    }
    if !few.is_empty() {
        only.extend(doc! { "orgId": 1, "createdAt": 1, "source": 1 });
    }
    let all = records.coll(module);
    let found = all.find(mine).projection(only);
    let found = found.sort(doc! { "createdAt": 1, "_id": 1 }).await?;
    let found: Vec<Document> = found.try_collect().await?;
    Ok(found.iter().map(RecordView::from_doc).collect())
}

/// The statuses of a refund nobody finished.
pub const OPEN: [&str; 3] = ["requested", "processing", "failed"];

pub fn is_open(r: &RecordView) -> bool {
    OPEN.contains(&status_of(r).as_str())
}

/// Every refund on the payments of an order of the shop or of a booking.
pub async fn refunds_of(
    records: &Records,
    org: &str,
    gateway: &str,
    order: &str,
) -> ApiResult<Vec<RecordView>> {
    let paid = paid_at(records, org, gateway, order).await?;
    let ids: Vec<&str> = paid.iter().map(|p| p.id.as_str()).collect();
    let mine = doc! { "values.payment": { "$in": ids } };
    found(records, org, "refunds", mine, &[]).await
}

/// Refunds Finance already asked for on an order's payments and nobody finished.
pub async fn open_refunds(records: &Records, org: &str, order: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = refunds_of(records, org, SHOP, order).await?;
    all.retain(is_open);
    Ok(all)
}

/// The same for many orders at once, by order number.
async fn open_by_order(
    records: &Records,
    org: &str,
    owed: &[Owed],
) -> ApiResult<HashMap<String, Vec<RecordView>>> {
    let mut out: HashMap<String, Vec<RecordView>> = HashMap::new();
    for some in owed.chunks(CHUNK) {
        let numbers: Vec<&str> = some.iter().map(|o| o.number.as_str()).collect();
        let mine = doc! { "values.gateway": SHOP, "values.gatewayOrderId": { "$in": numbers } };
        let paid = found(records, org, "payments", mine, &["gatewayOrderId"]).await?;
        let order: HashMap<&str, String> = paid
            .iter()
            .filter_map(|p| Some((p.id.as_str(), text(&p.values, "gatewayOrderId")?)))
            .collect();
        let ids: Vec<&str> = order.keys().copied().collect();
        let mine =
            doc! { "values.payment": { "$in": ids }, "values.status": { "$in": OPEN.to_vec() } };
        for r in found(records, org, "refunds", mine, &[]).await? {
            let payment = text(&r.values, "payment").unwrap_or_default();
            if let Some(number) = order.get(payment.as_str()) {
                out.entry(number.clone()).or_default().push(r);
            }
        }
    }
    Ok(out)
}

/// `GET …/order-refunds`: what the shop owes customers, the longest waiting first, with the refunds already asked for.
pub async fn queue(records: &Records, org: &str, today: &str) -> ApiResult<Value> {
    let mut rows = Vec::new();
    let (mut total, mut stuck) = (0, 0);
    let all = owed(records, org).await?;
    let open = open_by_order(records, org, &all).await?;
    for o in all {
        let asked = open.get(&o.number).map(Vec::as_slice).unwrap_or_default();
        let days = days_since(&o.since, today);
        let late = days >= STUCK_DAYS;
        total += o.amount;
        stuck += i64::from(late);
        rows.push(json!({
            "key": o.key, "kind": o.kind, "order": o.order, "number": o.number, "owed": major(o.amount),
            "customer": word(&o.facts, "customer"), "email": word(&o.facts, "email"), "items": word(&o.facts, "items"),
            "reason": word(&o.facts, "reason"), "since": o.since, "days": days, "stuck": late,
            "paid": o.facts.get_i64("paid").ok().map(major), "refunded": o.facts.get_i64("refunded").ok().map(major),
            "asked": asked.iter().map(|r| json!({
                "id": r.id, "reference": r.values["reference"], "status": status_of(r), "amount": r.values["amount"],
            })).collect::<Vec<_>>(),
        }));
    }
    Ok(json!({ "count": rows.len(), "owed": major(total), "stuck": stuck, "rows": rows }))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct OrderRefund {
    /// The same id again saves nothing new: give each refund its own.
    pub request_id: String,
    /// What goes back; 0 for all that is owed.
    pub amount: f64,
    /// Why, 3 characters or more.
    pub note: String,
}

/// Asks for the refund of one line of the queue on the order's payments, the latest first. The shop finishes it: its
/// own refund of the order closes the one asked for here instead of adding a second.
pub async fn start(
    records: &Records,
    org: &str,
    by: &str,
    key: &str,
    r: &OrderRefund,
) -> ApiResult<Value> {
    if r.request_id.trim().is_empty() {
        return Err(one_error("requestId", "Reload the page and try again."));
    }
    let Some(o) = owed(records, org).await?.into_iter().find(|o| o.key == key) else {
        return Err(refuse("Nothing is owed on this order any more."));
    };
    let want = if r.amount == 0.0 {
        o.amount
    } else {
        minor(r.amount)
    };
    let asked = open_refunds(records, org, &o.number).await?;
    let repeated = format!("finance.request:{}:", r.request_id.trim());
    let again = |f: &RecordView| {
        f.source
            .as_deref()
            .is_some_and(|s| s.starts_with(&repeated))
    };
    if asked.iter().any(again) {
        let mine: Vec<Value> = asked.iter().filter(|f| again(f)).map(view).collect();
        return Ok(json!({ "refunds": mine, "repeated": true }));
    }
    let waiting: i64 = asked
        .iter()
        .map(|f| minor(number(&f.values, "amount")))
        .sum();
    if want <= 0 || want + waiting > o.amount {
        let left = money(major((o.amount - waiting).max(0)), &records.currency(org));
        return Err(one_error(
            "amount",
            &format!("At most {left} is left to ask for."),
        ));
    }
    let mut left = want;
    let mut made = Vec::new();
    for (i, p) in payments_of(records, org, &o.number)
        .await?
        .iter()
        .rev()
        .enumerate()
    {
        let free = minor(number(&p.values, "total")) - minor(number(&p.values, "refundedAmount"));
        let part = left.min(free);
        if part <= 0 || !matches!(status_of(p).as_str(), "success" | "partially-refunded") {
            continue;
        }
        let ask = RefundRequest {
            request_id: format!("{}:{i}", r.request_id.trim()),
            amount: major(part),
            note: r.note.clone(),
            mode: "to-source".into(),
            kind: if o.kind == "cancelled" {
                "cancellation".into()
            } else {
                "order".into()
            },
            cancelled: 0.0,
        };
        let (_, refund) = payments::refund(records, org, by, &p.id, &ask).await?;
        made.push(view(&refund));
        left -= part;
    }
    if made.is_empty() {
        return Err(refuse(
            "Finance has no payment of this order with money left on it. Check it under Reconcile.",
        ));
    }
    Ok(json!({ "refunds": made, "repeated": false }))
}

/// Alerts about money owed on orders that does not move: once per order or return and rule.
pub async fn stuck(records: &Records, org: &str) -> ApiResult<usize> {
    let limit = add_days(&rules::today(), -STUCK_DAYS);
    let mut queued = 0;
    for o in owed(records, org).await? {
        if o.since.get(..10).unwrap_or_default() > limit.as_str() {
            continue;
        }
        let cash = money(major(o.amount), &records.currency(org));
        let alert = Alert {
            event: "refund-stuck",
            amount: Some(major(o.amount)),
            subject: format!("A refund is stuck: order {}", o.number),
            body: format!(
                "{cash} of order {} is owed to the customer since {}.",
                o.number,
                o.since.get(..10).unwrap_or_default()
            ),
            record: format!("{}:{}", o.kind, o.key),
        };
        queued += alerts::queue(records, org, crate::intake::BY, &alert).await?;
    }
    Ok(queued)
}

// ---- Cancellations ----

/// The days of a report, both included; without a first day the year before the last one.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Days {
    /// First day, `YYYY-MM-DD`; empty for the last 12 months.
    pub from: String,
    /// Last day, `YYYY-MM-DD`; empty for today.
    pub to: String,
}

impl Days {
    pub fn first(&self) -> String {
        if rules::is_day(&self.from) {
            return self.from.clone();
        }
        let last = if rules::is_day(&self.to) {
            self.to.clone()
        } else {
            rules::today()
        };
        add_days(&last, -365)
    }

    /// The first day after the period, when it has a last one.
    fn after(&self) -> Option<String> {
        rules::is_day(&self.to).then(|| add_days(&self.to, 1))
    }

    /// The period as a filter of a time kept as text.
    pub fn times(&self) -> Document {
        let mut d = doc! { "$gte": self.first() };
        if let Some(after) = self.after() {
            d.insert("$lt", after);
        }
        d
    }

    /// The period as a filter of when a record was made.
    pub fn made(&self) -> Document {
        let at = |day: &str| {
            let at = DateTime::parse_rfc3339_str(format!("{day}T00:00:00Z"));
            at.unwrap_or_else(|_| DateTime::now())
        };
        let mut d = doc! { "$gte": at(&self.first()) };
        if let Some(after) = self.after() {
            d.insert("$lt", at(&after));
        }
        d
    }
}

/// One cancellation: a shop order cancelled after it was paid, or a refund Finance made for a cancellation.
struct Cancelled {
    row: Value,
    reason: String,
    day: String,
    paid: i64,
    back: i64,
    waiting: i64,
}

fn order_cancelled(d: &Document) -> Option<Cancelled> {
    let paid = sum(d, "paid");
    let day = word(d, "since").get(..10).unwrap_or_default().to_owned();
    if word(d, "status") != "cancelled" || paid <= 0 || day.is_empty() {
        return None;
    }
    let back = sum(d, "refunded").min(paid);
    let reason = word(d, "reason").to_owned();
    Some(Cancelled {
        row: json!({
            "id": id_of(d), "from": "order", "what": word(d, "number"), "customer": word(d, "customer"),
            "reason": reason, "day": day, "paid": major(paid), "back": major(back), "kept": 0,
            "waiting": major(paid - back),
        }),
        reason,
        day,
        paid,
        back,
        waiting: paid - back,
    })
}

fn refund_cancelled(r: &RecordView) -> Option<Cancelled> {
    let v = &r.values;
    if text(v, "kind").as_deref() != Some("cancellation") || status_of(r) == "dropped" {
        return None;
    }
    let amount = minor(number(v, "amount"));
    let kept = minor(payments::breakdown_of(r)["kept"].as_f64().unwrap_or(0.0));
    let paid = amount + kept;
    let done = status_of(r) == "refunded";
    let (back, waiting) = if done { (amount, 0) } else { (0, amount) };
    let day = r.created_at.get(..10).unwrap_or_default().to_owned();
    let reason = "Customer cancelled".to_owned();
    Some(Cancelled {
        row: json!({
            "id": r.id, "from": "refund", "what": v["reference"], "customer": v.get("customer"),
            "reason": text(v, "reason"), "day": day, "paid": major(paid), "back": major(back),
            "kept": major(kept), "waiting": major(waiting),
        }),
        reason,
        day,
        paid,
        back,
        waiting,
    })
}

/// The payments among `ids` that pay an order of the shop.
async fn of_shop(records: &Records, org: &str, ids: &[String]) -> ApiResult<HashSet<String>> {
    let mut out = HashSet::new();
    for some_ids in ids.chunks(CHUNK) {
        let mine = doc! { "_id": { "$in": some_ids } };
        let paid = found(records, org, "payments", mine, &["gatewayOrderId"]).await?;
        let of = |p: &RecordView| text(&p.values, "gatewayOrderId");
        let numbers: Vec<String> = paid.iter().filter_map(of).collect();
        let known = doc! { "number": { "$in": numbers } };
        let known = some(records, ORDERS, org, known).await?;
        let known: HashSet<&str> = known.iter().map(|d| word(d, "number")).collect();
        let ours = |p: &&RecordView| of(p).is_some_and(|n| known.contains(n.as_str()));
        out.extend(paid.iter().filter(ours).map(|p| p.id.clone()));
    }
    Ok(out)
}

/// `GET …/cancellations`: what cancellations cost in a period, by month and reason, and each of them.
pub async fn cancellations(records: &Records, org: &str, days: &Days) -> ApiResult<Value> {
    let gone = doc! { "status": "cancelled", "paid": { "$gt": 0 }, "since": days.times() };
    let shop = some(records, ORDERS, org, gone).await?;
    let mut all: Vec<Cancelled> = shop.iter().filter_map(order_cancelled).collect();
    let mine = doc! { "values.kind": "cancellation", "createdAt": days.made() };
    let refunds = found(records, org, "refunds", mine, &[]).await?;
    let payment = |r: &RecordView| text(&r.values, "payment");
    let ids: Vec<String> = refunds.iter().filter_map(payment).collect();
    let shops = of_shop(records, org, &ids).await?;
    // A refund of a shop order is counted with its order.
    let own = refunds
        .iter()
        .filter(|r| payment(r).is_none_or(|p| !shops.contains(&p)));
    all.extend(own.filter_map(refund_cancelled));
    all.sort_by(|a, b| b.day.cmp(&a.day));
    let total = |pick: &dyn Fn(&Cancelled) -> i64| all.iter().map(pick).sum::<i64>();
    let (paid, back, waiting) = (
        total(&|c| c.paid),
        total(&|c| c.back),
        total(&|c| c.waiting),
    );
    let group = |key: &dyn Fn(&Cancelled) -> String| {
        let mut by: BTreeMap<String, (i64, i64)> = BTreeMap::new();
        for c in &all {
            let e = by.entry(key(c)).or_default();
            e.0 += 1;
            e.1 += c.paid;
        }
        by.into_iter()
            .map(|(k, (n, sum))| json!({ "key": k, "count": n, "total": major(sum) }))
            .collect::<Vec<_>>()
    };
    let reason = |c: &Cancelled| {
        if c.reason.is_empty() {
            "No reason given".to_owned()
        } else {
            c.reason.clone()
        }
    };
    Ok(json!({
        "from": days.first(), "count": all.len(), "paid": major(paid), "back": major(back), "waiting": major(waiting),
        "kept": major(paid - back - waiting),
        "byMonth": group(&|c| c.day.get(..7).unwrap_or_default().to_owned()),
        "byReason": group(&reason),
        "rows": all.iter().map(|c| c.row.clone()).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_as_words() {
        assert_eq!(words("changed-mind"), "Changed mind");
        assert_eq!(words(""), "");
    }

    #[test]
    fn days_are_counted_from_the_day_money_was_owed() {
        assert_eq!(days_since("2026-12-01T10:00:00Z", "2026-12-04"), 3);
        assert_eq!(days_since("2026-12-05", "2026-12-04"), 0);
        assert_eq!(days_since("", "2026-12-04"), 0);
    }

    #[test]
    fn a_period_is_the_last_year_when_nobody_says() {
        let days = |from: &str, to: &str| Days {
            from: from.into(),
            to: to.into(),
        };
        let december = days("2026-12-01", "2026-12-31");
        assert_eq!(
            december.times(),
            doc! { "$gte": "2026-12-01", "$lt": "2027-01-01" }
        );
        assert_eq!(december.made().len(), 2);
        assert_eq!(days("", "2026-12-31").first(), "2025-12-31");
        assert_eq!(Days::default().first(), add_days(&rules::today(), -365));
        assert_eq!(Days::default().times().len(), 1);
    }
}
