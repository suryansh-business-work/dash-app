//! An order's way from payment to delivery: payments, packing, shipping, delivery, refunds and cancelling.

use super::shape::put_figures;
use super::{Detail, MISSING, MODULE, welcome};
use crate::in_tx;
use crate::money::{self, Money};
use crate::notices::{self, CLOSED, SHOPPER};
use crate::own;
use crate::parcels::{self, CallBack};
use crate::settings::{Refunds, Settings};
use crate::stock::{self, Why};
use crate::tx::{Save, Stored, Tx, next_number, same_version};
use crate::util::{Values, bad_field, clean, conflict, int, now_iso, opt, s, yes};
use crate::vendors::news;
use crate::{coupons, credit, customers, online, referrals, subscriptions};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Checks a payment method against the organization's list.
pub fn method(records: &Records, org: &str, method: &str) -> ApiResult<()> {
    let known = records.choices(org, "payments", "method");
    if method == credit::METHOD || known.iter().any(|(v, _)| v == method) {
        Ok(())
    } else {
        Err(bad_field("method", "Choose how the money was paid."))
    }
}

/// `Paid ₹1,200.00 by Card`.
pub fn money_text(tx: &Tx<'_>, what: &str, amount: i64, method: &str) -> String {
    let label = tx
        .records
        .choices(tx.org, "payments", "method")
        .into_iter()
        .find(|(v, _)| v == method)
        .map(|(_, l)| l)
        .unwrap_or_else(|| {
            if method == credit::METHOD {
                "Store credit".to_owned()
            } else {
                method.to_owned()
            }
        });
    let shown = money::shown(amount, &tx.records.currency(tx.org));
    format!("{what} {shown} by {label}")
}

/// Writes a payment or refund into the money log. An order that is only a test leaves no trace there.
pub async fn record(
    tx: &mut Tx<'_>,
    order: &Stored,
    kind: &str,
    amount: i64,
    method: &str,
    reference: &str,
    note: &str,
) -> ApiResult<()> {
    if order.detail::<Detail>()?.test {
        return Ok(());
    }
    let number = next_number(tx.records, tx.org, "payments").await?;
    let mut v = Map::new();
    v.insert("number".into(), json!(format!("PAY-{number}")));
    v.insert("kind".into(), json!(kind));
    v.insert("order".into(), json!(order.id()));
    v.insert("orderNumber".into(), order.values()["number"].clone());
    v.insert(
        "customerName".into(),
        order.values()["customerName"].clone(),
    );
    let listed = tx.records.choices(tx.org, "payments", "method");
    let listed = listed.iter().any(|(k, _)| k == method);
    v.insert("method".into(), json!(listed.then_some(method)));
    v.insert("amount".into(), money::major(amount));
    v.insert("reference".into(), json!(reference.trim()));
    v.insert("note".into(), json!(note.trim()));
    tx.create::<Value>("payments", &v, None, true).await?;
    Ok(())
}

/// [`method`], or back the way it came through the payment gateway.
pub fn way_back(records: &Records, org: &str, way: &str) -> ApiResult<()> {
    if way == online::ORIGINAL {
        Ok(())
    } else {
        method(records, org, way)
    }
}

/// Saves an order after a step, counts its customer again and tells the customer. An order that waits for its online
/// payment is new to everybody once there is money for it.
pub async fn keep(
    tx: &mut Tx<'_>,
    before: &Stored,
    mut values: Values,
    d: &Detail,
) -> ApiResult<Stored> {
    put_figures(&mut values, d);
    let cancelled = s(&values, "status") == "cancelled";
    let waits = s(&values, "status") == "pending" || cancelled;
    let mut now = d.clone();
    now.quiet = d.quiet && waits && d.paid <= d.credit_used;
    let d = &now;
    let was_quiet = before.detail::<Detail>()?.quiet;
    let how = match (was_quiet, d.quiet) {
        (true, true) => Save::Quiet,
        (true, false) if !cancelled => Save::Shown,
        _ => Save::Change,
    };
    let saved = tx.save(MODULE, before, &values, Some(d), how).await?;
    if let Some(c) = opt(&values, "customer") {
        customers::recount(tx, c).await?;
    }
    let known = before.detail::<Detail>()?.events.len();
    let settings = Settings::of(tx.records, tx.org).await?;
    match how {
        Save::Quiet => {}
        Save::Shown => {
            if let Some(id) = d.subscription.as_ref().filter(|_| d.renewal) {
                subscriptions::paid(tx, id).await?;
            }
            welcome(tx, &settings, &saved, d, !d.renewal).await?;
        }
        _ => {
            notices::order(tx, &settings, &saved, d, &d.events[known..]).await?;
            if !news::to_send(before) && news::to_send(&saved) {
                news::ordered(tx, &settings, &saved, d).await?;
            }
        }
    }
    Ok(saved)
}

/// What a delivered, paid order earns: points for its customer, a reward for the friend who sent them.
async fn finished(
    tx: &mut Tx<'_>,
    values: &Values,
    d: &mut Detail,
    settings: &Settings,
) -> ApiResult<()> {
    if s(values, "status") != "delivered" || d.due(false) > 0 {
        return Ok(());
    }
    earn(tx, values, d, settings).await?;
    referrals::reward(tx, values, d, settings).await
}

/// Gives the customer the points of an order. Once per order.
async fn earn(
    tx: &mut Tx<'_>,
    values: &Values,
    d: &mut Detail,
    settings: &Settings,
) -> ApiResult<()> {
    let Some(customer) = opt(values, "customer").map(str::to_owned) else {
        return Ok(());
    };
    if d.points_earned > 0 {
        return Ok(());
    }
    let points = customers::earned_for(d.total - d.shipping - d.fee - d.refunded, settings);
    if points > 0 && tx.maybe(customers::MODULE, &customer).await?.is_some() {
        let number = s(values, "number").to_owned();
        let note = "Earned on an order";
        customers::points(tx, &customer, "earned", points, Some(&number), note).await?;
        d.points_earned = points;
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Pay {
    /// Left out: everything that is due.
    pub amount: Option<Money>,
    /// A value of the organization's "Payment methods" list.
    pub method: String,
    /// The payment's number at the bank or provider.
    pub reference: String,
    pub note: String,
}

/// Records money received for an order. Fully paid, a waiting order becomes "paid".
pub async fn pay(
    records: &Records,
    org: &str,
    id: &str,
    input: &Pay,
    actor: &Actor,
) -> ApiResult<Stored> {
    method(records, org, &input.method)?;
    let settings = Settings::of(records, org).await?;
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        pay_in(tx, &before, input, &settings).await
    })
}

/// [`pay`] as one part of a change.
pub async fn pay_in(
    tx: &mut Tx<'_>,
    before: &Stored,
    input: &Pay,
    settings: &Settings,
) -> ApiResult<Stored> {
    let mut d: Detail = before.detail()?;
    let due = d.due(s(before.values(), "status") == "cancelled");
    if due == 0 {
        return Err(conflict("Nothing is due on this order."));
    }
    let amount = input.amount.map_or(due, |m| m.0);
    if !(1..=due).contains(&amount) {
        let most = money::shown(due, &tx.records.currency(tx.org));
        return Err(bad_field(
            "amount",
            format!("Enter an amount up to {most}."),
        ));
    }
    if input.method == credit::METHOD {
        let customer = with_credit(before.values())?;
        let why = credit::Why {
            kind: "used",
            order: opt(before.values(), "number"),
            note: "Used on an order",
        };
        credit::take(tx, customer, amount, &why).await?;
        d.credit_used += amount;
    }
    // Somebody may have a page open that asks for money that is no longer due.
    online::close(tx, before.id()).await?;
    received(tx, before, d, amount, input, settings).await
}

/// Counts money that came in: on the order, its timeline and the log, and for what a finished order earns.
pub async fn received(
    tx: &mut Tx<'_>,
    before: &Stored,
    mut d: Detail,
    amount: i64,
    input: &Pay,
    settings: &Settings,
) -> ApiResult<Stored> {
    let mut values = before.values().clone();
    d.paid += amount;
    if s(&values, "status") == "pending" && d.due(false) == 0 {
        values.insert("status".into(), json!("paid"));
    }
    let text = money_text(tx, "Paid", amount, &input.method);
    d.event(tx, "payment", &text, &input.reference);
    finished(tx, &values, &mut d, settings).await?;
    record(
        tx,
        before,
        "payment",
        amount,
        &input.method,
        &input.reference,
        &input.note,
    )
    .await?;
    keep(tx, before, values, &d).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Step {
    /// The version read before changing it.
    pub version: Option<i64>,
    /// packed, shipped or delivered. "shipped" again changes the tracking.
    pub status: String,
    /// A value of the organization's "Couriers" list, when shipped.
    pub courier: Option<String>,
    pub tracking_number: Option<String>,
    /// A link starting with https://.
    pub tracking_url: Option<String>,
    pub note: String,
}

/// The cancel reason of an order whose parcel came back.
const NOT_DELIVERED: &str = "not-delivered";
/// An order's way; a cancelled one left it.
const WAY: [&str; 5] = ["pending", "paid", "packed", "shipped", "delivered"];

/// Whether an order at `from` still has `to` before it.
pub fn ahead(from: &str, to: &str) -> bool {
    let at = |s: &str| WAY.iter().position(|w| *w == s);
    at(from).is_some_and(|from| at(to).is_some_and(|to| to > from))
}

/// Packs, ships or delivers an order. Only forward, and only paid orders unless they are paid on delivery.
pub async fn step(
    records: &Records,
    org: &str,
    id: &str,
    input: &Step,
    actor: &Actor,
) -> ApiResult<Stored> {
    let to = input.status.as_str();
    if !ahead("paid", to) {
        return Err(bad_field(
            "status",
            if to == "paid" {
                "Record the payment instead: the order is paid when nothing is due."
            } else if to == "cancelled" {
                "Cancel the order instead."
            } else {
                "Choose packed, shipped or delivered."
            },
        ));
    }
    let note = clean(&input.note, 1000, "note")?;
    let settings = Settings::of(records, org).await?;
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        same_version(&before, input.version)?;
        let mut values = before.values().clone();
        if to == "shipped" {
            for (k, v) in [
                ("courier", &input.courier),
                ("trackingNumber", &input.tracking_number),
                ("trackingUrl", &input.tracking_url),
            ] {
                if let Some(v) = v {
                    values.insert(k.into(), json!(v.trim()));
                }
            }
        }
        forward(tx, &before, values, to, &note, &settings).await
    })
}

/// Moves an order on to `to` with `values` (its own, with other tracking maybe).
pub async fn forward(
    tx: &mut Tx<'_>,
    before: &Stored,
    mut values: Values,
    to: &str,
    note: &str,
    settings: &Settings,
) -> ApiResult<Stored> {
    let mut d: Detail = before.detail()?;
    let from = s(before.values(), "status");
    if !WAY.contains(&from) {
        return Err(conflict("This order was cancelled."));
    }
    let again = from == to && to == "shipped";
    if !ahead(from, to) && !again {
        return Err(conflict(format!("The order is already {from}.")));
    }
    if d.due(false) > 0 && !yes(&values, "payOnDelivery") {
        return Err(conflict(
            "The order is not paid yet. Record the payment, or mark it as paid on delivery.",
        ));
    }
    values.insert("status".into(), json!(to));
    let now = now_iso();
    if to == "shipped" && !again {
        values.insert("shippedAt".into(), json!(now));
    }
    if to == "delivered" {
        if opt(&values, "shippedAt").is_none() {
            values.insert("shippedAt".into(), json!(now));
        }
        values.insert("deliveredAt".into(), json!(now));
    }
    let text = match to {
        "packed" => "Packed".to_owned(),
        "delivered" => "Delivered".to_owned(),
        _ if again => "Tracking changed".to_owned(),
        _ => match opt(&values, "trackingNumber") {
            Some(n) => format!("Shipped, tracking number {n}"),
            None => "Shipped".to_owned(),
        },
    };
    d.event(tx, to, &text, note);
    finished(tx, &values, &mut d, settings).await?;
    keep(tx, before, values, &d).await
}

/// Money for a refund, and how it goes back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Refund {
    /// Left out: everything that was paid and not given back yet.
    pub amount: Option<Money>,
    /// A value of the organization's "Payment methods" list for money somebody already gave back, or `original`: the
    /// payment gateway sends it back to where an online payment came from.
    pub method: String,
    /// The refund's number at the bank or provider.
    pub reference: String,
    pub note: String,
}

/// The customer of an order whose store credit is used or added to.
fn with_credit(values: &Values) -> ApiResult<&str> {
    opt(values, "customer").ok_or_else(|| {
        bad_field(
            "method",
            "This order has no customer who could have store credit.",
        )
    })
}

/// Counts a refund on the order: its money, the timeline, the log and the points the refunded part had earned.
pub async fn give_back(
    tx: &mut Tx<'_>,
    order: &Stored,
    values: &Values,
    d: &mut Detail,
    amount: i64,
    input: &Refund,
) -> ApiResult<()> {
    if d.paid <= d.refunded {
        return Err(conflict("No money of this order is left to give back."));
    }
    let left = d.refundable(&input.method);
    if left == 0 {
        return Err(bad_field(
            "method",
            "The rest was paid with store credit, so it goes back as store credit.",
        ));
    }
    if !(1..=left).contains(&amount) {
        let most = money::shown(left, &tx.records.currency(tx.org));
        return Err(bad_field(
            "amount",
            format!("Enter an amount up to {most}."),
        ));
    }
    d.refunded += amount;
    if input.method == credit::METHOD {
        let customer = with_credit(values)?;
        let settings = Settings::of(tx.records, tx.org).await?;
        let why = credit::Why {
            kind: if s(values, "status") == "cancelled" {
                "given-back"
            } else {
                "refund"
            },
            order: opt(values, "number"),
            note: input.note.trim(),
        };
        credit::give(tx, customer, amount, &why, credit::until(&settings)).await?;
        d.credit_back += amount;
    }
    let text = money_text(tx, "Gave back", amount, &input.method);
    gave_back(tx, order, values, d, amount, input, &text).await
}

/// The timeline, the points and the log of money that went back.
pub async fn gave_back(
    tx: &mut Tx<'_>,
    order: &Stored,
    values: &Values,
    d: &mut Detail,
    amount: i64,
    input: &Refund,
    text: &str,
) -> ApiResult<()> {
    d.event(tx, "refund", text, &input.note);
    if let (Some(customer), true) = (opt(values, "customer"), d.points_earned > d.points_taken) {
        let back = (d.refunded - d.refunding).min(d.total);
        let gone = (d.points_earned * back) / d.total.max(1);
        let balance = match tx.maybe(customers::MODULE, customer).await? {
            Some(c) => int(c.values(), "points"),
            None => 0,
        };
        let take = (gone - d.points_taken).clamp(0, balance);
        if take > 0 {
            let number = s(values, "number").to_owned();
            let note = "Earned on money that was given back";
            customers::points(tx, customer, "taken-back", -take, Some(&number), note).await?;
            d.points_taken += take;
        }
    }
    record(
        tx,
        order,
        "refund",
        amount,
        &input.method,
        &input.reference,
        &input.note,
    )
    .await
}

/// Gives money back: through the gateway it came by, or as somebody already did.
pub async fn send_back(
    tx: &mut Tx<'_>,
    order: &Stored,
    values: &Values,
    d: &mut Detail,
    amount: Option<Money>,
    input: &Refund,
    returned: Option<&str>,
) -> ApiResult<()> {
    let amount = amount.map_or_else(|| d.refundable(&input.method), |m| m.0);
    if input.method == online::ORIGINAL {
        online::give_back(tx, order, d, amount, &input.note, returned).await
    } else {
        give_back(tx, order, values, d, amount, input).await
    }
}

/// Records money given back to the customer.
pub async fn refund(
    records: &Records,
    org: &str,
    id: &str,
    input: &Refund,
    actor: &Actor,
) -> ApiResult<Stored> {
    way_back(records, org, &input.method)?;
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        let mut d: Detail = before.detail()?;
        let values = before.values().clone();
        send_back(tx, &before, &values, &mut d, input.amount, input, None).await?;
        keep(tx, &before, values, &d).await
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Cancel {
    /// The version read before changing it.
    pub version: Option<i64>,
    /// A value of the organization's "Cancel reasons" list.
    pub why: Option<String>,
    pub note: String,
    /// Put the products back in stock. Left out: as the shop settings say.
    pub restock: Option<bool>,
    /// Give back what was paid, this way. Left out: nothing is given back now.
    pub refund: Option<Refund>,
}

/// Cancels an order that was not sent yet: stock and points go back, and the money too when asked. A parcel that waits
/// for its courier is called back first; the order is cancelled when the courier agrees ([`parcels::on_event`]).
pub async fn cancel(
    records: &Records,
    org: &str,
    id: &str,
    input: &Cancel,
    actor: &Actor,
) -> ApiResult<Stored> {
    if let Some(r) = &input.refund {
        way_back(records, org, &r.method)?;
    }
    let note = clean(&input.note, 1000, "note")?;
    let settings = Settings::of(records, org).await?;
    let restock = input.restock.unwrap_or(settings.restock_on_cancel);
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        same_version(&before, input.version)?;
        let mut d: Detail = before.detail()?;
        let values = before.values();
        match s(values, "status") {
            "cancelled" => return Err(conflict("This order is already cancelled.")),
            "shipped" | "delivered" => {
                return Err(conflict(
                    "The order was already sent. Make a return instead.",
                ));
            }
            _ => {}
        }
        let back = parcels::call_back(tx, &before, input).await?;
        if back == CallBack::Waits {
            return Ok(before);
        }
        if back == CallBack::Asked {
            let text = "Asked the courier to cancel the parcel, to cancel the order";
            d.event(tx, "parcel", text, &note);
            return tx
                .save(MODULE, &before, values, Some(&d), Save::Figure)
                .await;
        }
        undo(tx, &before, d, input, &note, restock, &settings).await
    })
}

/// Takes an order back: stock, points, coupon and store credit, and the money as `input` or the shop settings say. The
/// caller checked that it may be.
async fn undo(
    tx: &mut Tx<'_>,
    before: &Stored,
    mut d: Detail,
    input: &Cancel,
    note: &str,
    restock: bool,
    settings: &Settings,
) -> ApiResult<Stored> {
    let mut values = before.values().clone();
    let came_back = s(&values, "status") == "shipped";
    let ready = news::to_send(before);
    online::close(tx, before.id()).await?;
    let number = s(&values, "number").to_owned();
    let back: Vec<stock::Change> = d
        .lines
        .iter()
        .map(|l| {
            let mut c = l.change(l.quantity);
            if !restock {
                c.pieces = 0;
            }
            c
        })
        .collect();
    let why = Why {
        kind: "cancelled",
        order: Some(&number),
        ..Why::default()
    };
    if !d.test {
        stock::shift(tx, &back, &why, settings).await?;
    }
    if let (Some(c), true) = (opt(&values, "customer"), d.points_used > 0)
        && tx.maybe(customers::MODULE, c).await?.is_some()
    {
        let note = "The order was cancelled";
        customers::points(tx, c, "given-back", d.points_used, Some(&number), note).await?;
    }
    if let Some(c) = d.coupon.as_ref().filter(|_| !d.test) {
        coupons::count(tx, c, -1).await?;
    }
    d.event(
        tx,
        "cancelled",
        &format!(
            "{}{}",
            if came_back { CLOSED } else { "Cancelled" },
            if restock { ", back in stock" } else { "" }
        ),
        note,
    );
    values.insert("status".into(), json!("cancelled"));
    values.insert("cancelledAt".into(), json!(now_iso()));
    values.insert("cancelReason".into(), json!(input.why));
    // Store credit goes back by itself, as points do.
    let credit = (d.credit_used - d.credit_back).min(d.paid - d.refunded);
    if credit > 0 && has_customer(tx, &values).await? {
        let back = Refund {
            method: credit::METHOD.into(),
            note: "The order was cancelled".into(),
            ..Refund::default()
        };
        give_back(tx, before, &values, &mut d, credit, &back).await?;
    }
    if let Some(r) = input.refund.as_ref().filter(|_| d.paid > d.refunded) {
        send_back(tx, before, &values, &mut d, r.amount, r, None).await?;
    } else if settings.online.refunds == Refunds::Auto {
        online::all_back(tx, before, &mut d).await?;
    }
    if let Some(id) = d.subscription.as_ref().filter(|_| d.quiet) {
        subscriptions::unpaid(tx, id, &number, settings).await?;
    }
    let saved = keep(tx, before, values, &d).await?;
    if !came_back && !d.quiet && (ready || s(before.values(), "status") == "packed") {
        news::called_off(tx, settings, &saved, &d).await?;
    }
    if tx.actor.email == SHOPPER && !d.quiet {
        let subject = format!("Order {number} was cancelled by the customer");
        let mut lines = vec![s(saved.values(), "items").to_owned()];
        if d.paid > d.refunded {
            lines.push("It was paid: give the money back on the order's page.".into());
        }
        notices::team(tx, settings, subject, lines, &saved).await?;
    }
    Ok(saved)
}

/// Closes an order whose parcels all came back undelivered, as a cancelled one: the goods are in the shop again and the
/// buyer has nothing to pay for.
pub async fn came_back(
    tx: &mut Tx<'_>,
    before: &Stored,
    note: &str,
    settings: &Settings,
) -> ApiResult<Stored> {
    let offered = tx.records.choices(tx.org, MODULE, "cancelReason");
    let known = offered.iter().any(|(v, _)| v == NOT_DELIVERED);
    let input = Cancel {
        why: known.then(|| NOT_DELIVERED.to_owned()),
        ..Cancel::default()
    };
    let d: Detail = before.detail()?;
    let restock = settings.restock_on_cancel;
    undo(tx, before, d, &input, note, restock, settings).await
}

async fn has_customer(tx: &mut Tx<'_>, values: &Values) -> ApiResult<bool> {
    match opt(values, "customer") {
        Some(c) => Ok(tx.maybe(customers::MODULE, c).await?.is_some()),
        None => Ok(false),
    }
}

/// Cancels an order nobody paid, as it was read before: somebody who pays in this moment keeps it.
pub async fn not_paid(records: &Records, org: &str, o: &Stored, by: &Actor) -> ApiResult<Stored> {
    let why = "payment-failed";
    let offered = records.offered(org, MODULE, "cancelReason");
    let known = offered.iter().any(|(v, _)| v == why);
    let input = Cancel {
        version: Some(o.view.version),
        why: known.then(|| why.to_owned()),
        note: "Not paid in time.".into(),
        ..Cancel::default()
    };
    cancel(records, org, o.id(), &input, by).await
}

/// Cancels orders of the shop page that waited too long for their payment. Orders paid on delivery do not wait, and
/// what was paid in part is for a person to decide. Answers how many.
pub async fn cancel_unpaid(records: &Records, org: &str) -> ApiResult<u32> {
    let settings = Settings::of(records, org).await?;
    let days = settings.page.hold_days;
    if days == 0 {
        return Ok(0);
    }
    let before = DateTime::from_millis(DateTime::now().timestamp_millis() - days * 86_400_000);
    let waiting = doc! {
        "orgId": org, "deletedAt": Bson::Null, "detail.web": true,
        // Nothing but store credit, which goes back.
        "$expr": { "$eq": ["$detail.paid", { "$ifNull": ["$detail.creditUsed", 0_i64] }] },
        "values.status": "pending", "values.payOnDelivery": false, "detail.quiet": { "$ne": true }, "createdAt": { "$lt": before },
    };
    let late: Vec<Document> = records
        .coll(MODULE)
        .find(waiting)
        .limit(500)
        .await?
        .try_collect()
        .await?;
    let mut done = 0;
    for o in late.into_iter().map(Stored::new) {
        match not_paid(records, org, &o, &Actor::person(credit::CLOCK)).await {
            Ok(_) => done += 1,
            Err(e) if e.status.is_server_error() => return Err(e),
            Err(_) => {}
        }
    }
    Ok(done)
}

/// [`cancel_unpaid`] for every organization, on a clock.
pub async fn sweep(records: Records) -> Result<(), String> {
    own::every_shop(&records, |r, org| {
        Box::pin(async move { cancel_unpaid(r, org).await.map(drop) })
    })
    .await
}
