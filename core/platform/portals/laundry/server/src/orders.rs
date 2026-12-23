//! Orders at the counter and from the apps. Taking an order in prices its lines (see [`crate::price`]), gives it a
//! number of its branch, tags every piece, takes what the customer's package pays for from its quota, and tells the
//! customer. A pickup booked from the app is an order without pieces until it reaches the counter. Payments, handing
//! back at the counter and cancelling keep the money, the package and the customer's figures right.

use crate::flow::{self, Move};
use crate::kit::{
    Get, Values, conflict, find, invalid, must, next_in, now_ms, patch, random_code, refused,
    rupees, stamp, vals,
};
use crate::notify;
use crate::price::{self, Catalogue, Line, Quota};
use crate::settings;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

pub const PAYMENTS: &str = "_laundry_payments";

/// A customer met for the first time at the counter or in the app.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCustomer {
    pub name: String,
    pub phone: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lng: Option<f64>,
}

/// What the counter sends to price or take in an order.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Intake {
    /// Id of a known customer…
    #[serde(default)]
    pub customer: String,
    /// …or a new one (found by phone when they are known after all).
    #[serde(default)]
    pub new_customer: Option<NewCustomer>,
    /// Id of the branch that takes the order in.
    pub branch: String,
    /// A pickup booked earlier that has now reached the counter (its id).
    #[serde(default)]
    pub order: String,
    pub items: Vec<Line>,
    #[serde(default)]
    pub express: bool,
    #[serde(default)]
    pub discount: f64,
    /// Paid now, at the counter.
    #[serde(default)]
    pub paid: f64,
    /// cash, upi, card or other.
    #[serde(default)]
    pub method: String,
    /// When to deliver (ISO 8601), for home delivery; empty when the customer collects.
    #[serde(default)]
    pub delivery_at: String,
    /// Use the customer's package (default yes).
    #[serde(default = "yes")]
    pub use_package: bool,
    #[serde(default)]
    pub notes: String,
}

const fn yes() -> bool {
    true
}

/// Finds or makes the customer of an order.
pub async fn customer_of(
    records: &Records,
    org: &str,
    id: &str,
    new: Option<&NewCustomer>,
    branch: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !id.is_empty() {
        return must(records, org, "customers", id).await;
    }
    let Some(n) = new else {
        return Err(invalid("customer", "Choose a customer or add a new one."));
    };
    let phone = n.phone.trim();
    if let Some(known) = find(records, org, "customers", json!({ "phone": phone }))
        .await?
        .into_iter()
        .next()
    {
        return Ok(known);
    }
    let mut v = vals(json!({
        "name": n.name.trim(), "phone": phone, "kind": "person", "whatsapp": true, "orders": 0, "spent": 0, "points": 0,
    }));
    for (k, x) in [("email", n.email.trim()), ("address", n.address.trim())] {
        if !x.is_empty() {
            v.insert(k.into(), json!(x));
        }
    }
    if !branch.is_empty() {
        v.insert("branch".into(), json!(branch));
    }
    if let (Some(lat), Some(lng)) = (n.lat, n.lng) {
        v.insert("lat".into(), json!(lat));
        v.insert("lng".into(), json!(lng));
    }
    records.create(org, "customers", &v, None, who).await
}

/// Prices an intake without saving anything.
pub async fn quote(records: &Records, org: &str, i: &Intake) -> ApiResult<Value> {
    let cat = Catalogue::load(records, org).await?;
    let quota = if i.use_package && !i.customer.is_empty() {
        price::quota_of(records, org, &i.customer, &records.today(org).await).await?
    } else {
        None
    };
    let q = price::quote(
        &cat,
        &i.items,
        &i.branch,
        i.express,
        i.discount,
        quota.as_ref(),
    )?;
    let mut answer = serde_json::to_value(&q).unwrap_or_default();
    answer["pieces"] = json!(price::names(&cat, &q.pieces));
    answer["package"] =
        json!(quota.map(|k| json!({ "piecesLeft": k.pieces_left, "kgLeft": k.kg_left })));
    Ok(answer)
}

/// Takes an order in: prices it, numbers it, tags its pieces and takes package quota.
pub async fn take_in(records: &Records, org: &str, i: &Intake, who: &Actor) -> ApiResult<Value> {
    let branch = must(records, org, "branches", &i.branch).await?;
    if !branch.yes("active") && branch.values.contains_key("active") {
        return Err(invalid("branch", "This branch is closed."));
    }
    if i.notes.chars().count() > 2000 {
        return Err(invalid("notes", "Use at most 2000 characters."));
    }
    if i.paid < 0.0 {
        return Err(invalid("paid", "Use 0 or more."));
    }
    let booked = if i.order.is_empty() {
        None
    } else {
        Some(must(records, org, "orders", &i.order).await?)
    };
    if let Some(b) = &booked
        && b.s("status") != "booked"
        && b.s("status") != "picked-up"
    {
        return Err(conflict("This order was already taken in."));
    }
    let customer_id = booked
        .as_ref()
        .map_or(i.customer.as_str(), |b| b.s("customer"));
    let c = customer_of(
        records,
        org,
        customer_id,
        i.new_customer.as_ref(),
        &i.branch,
        who,
    )
    .await?;
    let cat = Catalogue::load(records, org).await?;
    let today = records.today(org).await;
    let quota = if i.use_package {
        price::quota_of(records, org, &c.id, &today).await?
    } else {
        None
    };
    let q = price::quote(
        &cat,
        &i.items,
        &i.branch,
        i.express,
        i.discount,
        quota.as_ref(),
    )?;
    if i.paid > q.total + 0.001 {
        return Err(invalid("paid", "More than the order's total."));
    }
    let s = settings::load(records, org).await?;
    let code = branch.s("code").to_uppercase();
    let (number, order_id) = match &booked {
        Some(b) => (b.s("number").to_owned(), Some(b.id.clone())),
        None => (
            format!(
                "{code}-{}",
                next_in(records, org, &format!("order:{code}")).await? + 1000
            ),
            None,
        ),
    };
    let paid = rupees(i.paid);
    let due_at = stamp(now_ms() + (q.hours.max(1.0) * 3_600_000.0) as i64);
    let mut v = vals(json!({
        "number": number, "customer": c.id, "customerName": c.s("name"), "phone": c.s("phone"),
        "branch": i.branch, "status": "received", "express": i.express, "pieces": q.pieces.len(),
        "weightKg": q.weight_kg, "dueAt": due_at, "subtotal": q.subtotal, "discount": q.discount,
        "quotaValue": q.quota_value, "total": q.total, "paid": paid, "due": rupees(q.total - paid),
        "payment": payment_state(q.total, paid, q.quota_value),
        "points": price::points(q.total, s.points_per_100),
    }));
    for (k, x) in [
        ("email", c.s("email")),
        ("notes", i.notes.trim()),
        ("deliveryAt", i.delivery_at.trim()),
    ] {
        if !x.is_empty() {
            v.insert(k.into(), json!(x));
        }
    }
    if let Some(k) = quota
        .as_ref()
        .filter(|_| q.quota_value > 0.0 || q.quota_pieces > 0.0)
    {
        v.insert("subscription".into(), json!(k.subscription));
    }
    if !c.s("address").is_empty() {
        v.insert("address".into(), json!(c.s("address")));
    }
    if let Some((lat, lng)) = c.place() {
        v.insert("lat".into(), json!(lat));
        v.insert("lng".into(), json!(lng));
    }
    let order = match order_id {
        Some(id) => patch(records, org, "orders", &id, &v, who).await?,
        None => {
            v.insert("trackCode".into(), json!(random_code(10)));
            records.create(org, "orders", &v, None, who).await?
        }
    };
    let tag_base = number.replace('-', "");
    for (n, p) in q.pieces.iter().enumerate() {
        let l = &i.items[p.line];
        let mut item = vals(json!({
            "tag": format!("{tag_base}-{:02}", n + 1), "order": order.id, "garment": p.garment, "service": p.service,
            "stage": "received", "branch": i.branch, "price": if p.covered { 0.0 } else { p.price },
            "weightKg": rupees(p.weight_kg), "express": i.express, "remarks": l.remarks,
        }));
        if !p.fabric.is_empty() {
            item.insert("fabric".into(), json!(p.fabric));
        }
        for (k, x) in [("color", l.color.trim()), ("brand", l.brand.trim())] {
            if !x.is_empty() {
                item.insert(k.into(), json!(x));
            }
        }
        let made = records.create(org, "items", &item, None, who).await?;
        let log = Move {
            act: "in",
            by: &who.email,
            ..Move::default()
        };
        log_in(records, org, &made, &log).await?;
    }
    if let Some(k) = &quota {
        use_quota(records, org, k, q.quota_pieces, q.quota_kg, who).await?;
    }
    if paid > 0.0 {
        record_payment(records, org, &order.id, paid, &i.method, &who.email).await?;
    }
    let total_spent = c.f("spent") + q.total;
    let counts = vals(json!({ "orders": c.f("orders") + 1.0, "spent": rupees(total_spent) }));
    patch(records, org, "customers", &c.id, &counts, who).await?;
    let ready = format!(" and will be ready by {}", due_at[..16].replace('T', " "));
    notify::customer(records, org, &s, &order, "received", &ready).await?;
    let items = find(records, org, "items", json!({ "order": order.id })).await?;
    Ok(
        json!({ "order": order.json(), "items": items.iter().map(RecordView::json).collect::<Vec<_>>() }),
    )
}

async fn log_in(records: &Records, org: &str, item: &RecordView, m: &Move<'_>) -> ApiResult<()> {
    let at = now_ms();
    let log = doc! {
        "orgId": org, "item": &item.id, "tag": item.s("tag"), "order": item.s("order"), "branch": item.s("branch"),
        "from": "", "to": "received", "act": m.act, "by": m.by, "machine": "", "batch": "", "note": "",
        "paid": false, "express": item.yes("express"), "at": at, "when": stamp(at),
    };
    records
        .db
        .collection::<Document>(flow::SCANS)
        .insert_one(log)
        .await?;
    Ok(())
}

/// unpaid, partly, paid, or package when the package paid for all of it.
pub fn payment_state(total: f64, paid: f64, quota_value: f64) -> &'static str {
    if total <= 0.0 && quota_value > 0.0 {
        "package"
    } else if paid + 0.001 >= total {
        "paid"
    } else if paid > 0.0 {
        "partly"
    } else {
        "unpaid"
    }
}

async fn use_quota(
    records: &Records,
    org: &str,
    k: &Quota,
    pieces: f64,
    kg: f64,
    who: &Actor,
) -> ApiResult<()> {
    if pieces <= 0.0 && kg <= 0.0 {
        return Ok(());
    }
    let sub = must(records, org, "subscriptions", &k.subscription).await?;
    let pieces_left = (sub.f("piecesLeft") - pieces).max(0.0);
    let kg_left = rupees((sub.f("kgLeft") - kg).max(0.0));
    let used_up = if k.counts_kg {
        kg_left <= 0.0
    } else {
        pieces_left <= 0.0
    };
    let v = vals(json!({
        "piecesUsed": sub.f("piecesUsed") + pieces, "piecesLeft": pieces_left,
        "kgUsed": rupees(sub.f("kgUsed") + kg), "kgLeft": kg_left,
        "status": if used_up { "used-up" } else { "active" },
    }));
    patch(records, org, "subscriptions", &sub.id, &v, who).await?;
    Ok(())
}

async fn record_payment(
    records: &Records,
    org: &str,
    order: &str,
    amount: f64,
    method: &str,
    by: &str,
) -> ApiResult<()> {
    let method = match method {
        "cash" | "upi" | "card" | "online" | "other" => method,
        "" => "cash",
        _ => return Err(invalid("method", "Use cash, upi, card, online or other.")),
    };
    let at = now_ms();
    let d = doc! { "orgId": org, "order": order, "amount": amount, "method": method, "by": by, "at": at, "when": stamp(at) };
    records
        .db
        .collection::<Document>(PAYMENTS)
        .insert_one(d)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pay {
    pub amount: f64,
    /// cash, upi, card, online or other.
    #[serde(default)]
    pub method: String,
}

/// Records money received for an order.
pub async fn pay(
    records: &Records,
    org: &str,
    id: &str,
    p: &Pay,
    who: &Actor,
) -> ApiResult<RecordView> {
    let o = must(records, org, "orders", id).await?;
    if o.s("status") == "cancelled" {
        return Err(conflict("This order was cancelled."));
    }
    if p.amount <= 0.0 || p.amount > o.f("due") + 0.001 {
        return Err(invalid(
            "amount",
            format!("Enter an amount up to {:.2}.", o.f("due")),
        ));
    }
    record_payment(records, org, id, rupees(p.amount), &p.method, &who.email).await?;
    let paid = rupees(o.f("paid") + p.amount);
    let v = vals(json!({
        "paid": paid, "due": rupees(o.f("total") - paid),
        "payment": payment_state(o.f("total"), paid, o.f("quotaValue")),
    }));
    patch(records, org, "orders", id, &v, who).await
}

/// Hands the ready pieces of an order to the customer at the counter.
pub async fn hand_over(
    records: &Records,
    org: &str,
    id: &str,
    unpaid_ok: bool,
    who: &Actor,
) -> ApiResult<Value> {
    let o = must(records, org, "orders", id).await?;
    if o.f("due") > 0.001 && !unpaid_ok {
        return Err(conflict(format!(
            "{:.2} is still due. Take the payment first.",
            o.f("due")
        )));
    }
    let items = find(
        records,
        org,
        "items",
        json!({ "order": id, "stage": "ready" }),
    )
    .await?;
    if items.is_empty() {
        return Err(conflict("No piece of this order is ready."));
    }
    for item in &items {
        let m = Move {
            act: "handover",
            by: &who.email,
            ..Move::default()
        };
        flow::shift(records, org, item, "delivered", &m).await?;
    }
    let after = flow::rollup(records, org, id).await?;
    Ok(json!({ "handed": items.len(), "order": after.map(|o| o.json()) }))
}

/// Cancels an order whose pieces are not being worked on yet, giving back what its package paid for.
pub async fn cancel(
    records: &Records,
    org: &str,
    id: &str,
    why: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let o = must(records, org, "orders", id).await?;
    if matches!(o.s("status"), "cancelled" | "delivered") {
        return Err(conflict(format!(
            "This order is already {}.",
            o.s("status")
        )));
    }
    let items = find(records, org, "items", json!({ "order": id })).await?;
    if items.iter().any(|i| i.s("stage") != "received") {
        return Err(conflict(
            "Pieces of this order are being worked on; it cannot be cancelled.",
        ));
    }
    if o.f("paid") > 0.0 {
        return Err(conflict(
            "Money was paid for this order. Give it back in Finance first.",
        ));
    }
    for i in &items {
        records
            .set_deleted(org, "items", &i.id, true, None, who)
            .await?;
    }
    if !o.s("subscription").is_empty() {
        give_back(records, org, &o, &items, who).await?;
    }
    let note = format!("{}\nCancelled: {}", o.s("notes"), why.trim())
        .trim()
        .to_owned();
    patch(
        records,
        org,
        "orders",
        id,
        &vals(json!({ "status": "cancelled", "due": 0, "notes": note })),
        who,
    )
    .await
}

async fn give_back(
    records: &Records,
    org: &str,
    o: &RecordView,
    items: &[RecordView],
    who: &Actor,
) -> ApiResult<()> {
    let Some(sub) = records
        .get(org, "subscriptions", o.s("subscription"))
        .await?
    else {
        return Ok(());
    };
    let covered: Vec<&RecordView> = items.iter().filter(|i| i.f("price") <= 0.0).collect();
    let pieces = covered.len() as f64;
    let kg: f64 = covered.iter().map(|i| i.f("weightKg")).sum();
    let plan_kg = records
        .get(org, "plans", sub.s("plan"))
        .await?
        .is_some_and(|p| p.f("pieces") <= 0.0);
    let (p, k) = if plan_kg { (0.0, kg) } else { (pieces, 0.0) };
    let v = vals(json!({
        "piecesUsed": (sub.f("piecesUsed") - p).max(0.0), "piecesLeft": sub.f("piecesLeft") + p,
        "kgUsed": rupees((sub.f("kgUsed") - k).max(0.0)), "kgLeft": rupees(sub.f("kgLeft") + k),
        "status": if sub.s("status") == "used-up" { "active" } else { sub.s("status") },
    }));
    patch(records, org, "subscriptions", &sub.id, &v, who).await?;
    Ok(())
}

/// A pickup asked for from the app or by phone.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pickup {
    /// Id of the branch that will pick up.
    pub branch: String,
    /// When (ISO 8601).
    pub pickup_at: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lng: Option<f64>,
    #[serde(default)]
    pub express: bool,
    #[serde(default)]
    pub notes: String,
}

/// Books a pickup for a customer: an order without pieces until the counter takes it in.
pub async fn book_pickup(
    records: &Records,
    org: &str,
    customer: &RecordView,
    p: &Pickup,
    who: &Actor,
) -> ApiResult<RecordView> {
    let branch = must(records, org, "branches", &p.branch).await?;
    let at = crate::kit::local_ms(records, org, &p.pickup_at)
        .await
        .ok_or_else(|| invalid("pickupAt", "Choose a date and time."))?;
    if at < now_ms() - 3_600_000 {
        return Err(invalid("pickupAt", "Choose a time that has not passed."));
    }
    if at > now_ms() + 30 * 86_400_000 {
        return Err(invalid("pickupAt", "Book at most 30 days ahead."));
    }
    let address = if p.address.trim().is_empty() {
        customer.s("address").to_owned()
    } else {
        p.address.trim().to_owned()
    };
    if address.is_empty() {
        return Err(invalid("address", "Where should the rider come?"));
    }
    if p.notes.chars().count() > 1000 {
        return Err(invalid("notes", "Use at most 1000 characters."));
    }
    let open = find(
        records,
        org,
        "orders",
        json!({ "customer": customer.id, "status": "booked" }),
    )
    .await?;
    if open.len() >= 3 {
        return Err(refused("You already have three pickups booked."));
    }
    let code = branch.s("code").to_uppercase();
    let number = format!(
        "{code}-{}",
        next_in(records, org, &format!("order:{code}")).await? + 1000
    );
    let mut v = vals(json!({
        "number": number, "customer": customer.id, "customerName": customer.s("name"), "phone": customer.s("phone"),
        "branch": branch.id, "status": "booked", "express": p.express, "pieces": 0, "pickupAt": stamp(at),
        "address": address, "trackCode": random_code(10), "payment": "unpaid", "total": 0, "paid": 0, "due": 0,
    }));
    let home = customer.place();
    let lat = p.lat.or(home.map(|h| h.0));
    let lng = p.lng.or(home.map(|h| h.1));
    if let (Some(lat), Some(lng)) = (lat, lng) {
        if !((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lng)) {
            return Err(invalid("lat", "This place is not on the map."));
        }
        v.insert("lat".into(), json!(lat));
        v.insert("lng".into(), json!(lng));
    }
    for (k, x) in [("email", customer.s("email")), ("notes", p.notes.trim())] {
        if !x.is_empty() {
            v.insert(k.into(), json!(x));
        }
    }
    let order = records.create(org, "orders", &v, None, who).await?;
    let s = settings::load(records, org).await?;
    let when = format!(" for {}", stamp(at)[..16].replace('T', " "));
    notify::customer(records, org, &s, &order, "booked", &when).await?;
    Ok(order)
}

/// An order with its pieces, payments and each piece's latest move.
pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let mut o = vec![must(records, org, "orders", id).await?];
    records
        .with_refs(org, records.module("orders")?, &mut o)
        .await?;
    let mut items = find(records, org, "items", json!({ "order": id })).await?;
    records
        .with_refs(org, records.module("items")?, &mut items)
        .await?;
    use futures::TryStreamExt;
    let paid: Vec<Document> = records
        .db
        .collection::<Document>(PAYMENTS)
        .find(doc! { "orgId": org, "order": id })
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let payments: Vec<Value> = paid
        .iter()
        .map(|d| {
            json!({
                "amount": d.get_f64("amount").unwrap_or(0.0), "method": d.get_str("method").unwrap_or_default(),
                "by": d.get_str("by").unwrap_or_default(), "at": d.get_str("when").unwrap_or_default(),
            })
        })
        .collect();
    Ok(
        json!({ "order": o[0].json(), "items": items.iter().map(RecordView::json).collect::<Vec<_>>(), "payments": payments }),
    )
}

/// Values the counter may still change on an order.
pub fn editable(v: &Values) -> ApiResult<Values> {
    let mut out = Values::new();
    for (k, x) in v {
        match k.as_str() {
            "notes" | "deliveryAt" | "address" | "lat" | "lng" | "express" => {
                out.insert(k.clone(), x.clone());
            }
            _ => return Err(invalid(k, "This is changed by the order's own actions.")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payment_states() {
        assert_eq!(payment_state(0.0, 0.0, 50.0), "package");
        assert_eq!(payment_state(100.0, 100.0, 0.0), "paid");
        assert_eq!(payment_state(0.0, 0.0, 0.0), "paid");
        assert_eq!(payment_state(100.0, 40.0, 0.0), "partly");
        assert_eq!(payment_state(100.0, 0.0, 0.0), "unpaid");
        assert!(editable(&vals(json!({ "notes": "x", "express": true }))).is_ok());
        assert!(editable(&vals(json!({ "total": 0 }))).is_err());
    }
}
