//! Money back to the card or account it came from. It is taken off the order at once, so nobody gives it back twice;
//! when the gateway refuses, it is put back and the shop hears of it. A refund made in Finance or at the gateway
//! itself is heard too and counted once.

use super::{GATEWAY, MISSING, Try, find, listed, minor, paid_ones};
use crate::in_tx;
use crate::money;
use crate::notices;
use crate::orders::{self, Detail, steps};
use crate::returns;
use crate::settings::{Refunds, Settings};
use crate::tx::{Stored, Tx};
use crate::util::{Values, bad_field, conflict, new_id, now_ms, opt, s};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use serde_json::Value;

/// The way of a refund that goes back as the money came.
pub const ORIGINAL: &str = "original";
const PLACE: &str = "to the card or account it came from";

pub fn on_its_way(tx: &Tx<'_>, amount: i64) -> String {
    let shown = money::shown(amount, &tx.records.currency(tx.org));
    format!("{shown} is on its way {PLACE}")
}

/// Sends `amount` back through the gateway. The caller saves the order.
pub async fn give_back(
    tx: &mut Tx<'_>,
    order: &Stored,
    d: &mut Detail,
    amount: i64,
    note: &str,
    returned: Option<&str>,
) -> ApiResult<()> {
    let settings = Settings::of(tx.records, tx.org).await?;
    if settings.online.refunds == Refunds::Off {
        let why = "The shop settings say that money does not go back through the gateway.";
        return Err(bad_field("method", why));
    }
    let all = paid_ones(tx, order.id()).await?;
    let Some(mut paid) = all.into_iter().max_by_key(Try::left) else {
        return Err(bad_field("method", "This order was not paid online."));
    };
    let most = paid.left().min(d.refundable(ORIGINAL));
    if most == 0 {
        let why = "Nothing of the online payment is left to give back.";
        return Err(bad_field("method", why));
    }
    if !(1..=most).contains(&amount) {
        let most = money::shown(most, &tx.records.currency(tx.org));
        return Err(bad_field(
            "amount",
            format!("Enter an amount up to {most}."),
        ));
    }
    let id = new_id();
    let mut t = Try {
        kind: "refund".into(),
        status: "waiting".into(),
        amount,
        payment: None,
        refund: None,
        of: Some(paid.id.clone()),
        back: 0,
        returned: returned.map(str::to_owned),
        record: None,
        live: None,
        requests: vec![id.clone()],
        by: tx.actor.email.clone(),
        events: vec![],
        created_at: now_ms(),
        id,
        ..paid.clone()
    };
    let by = t.by.clone();
    t.event(&by, "asked", "Asked the gateway to give it back", note);
    t.send(tx, paid.payment.as_deref()).await?;
    t.add(tx).await?;
    paid.back += amount;
    paid.save(tx).await?;
    reserve(tx, d, amount, note);
    Ok(())
}

fn reserve(tx: &Tx<'_>, d: &mut Detail, amount: i64, note: &str) {
    d.refunded += amount;
    d.refunding += amount;
    let text = on_its_way(tx, amount);
    d.event(tx, "refunding", &text, note);
}

/// Everything that was paid online goes back, from every payment there is. The caller saves the order.
pub async fn all_back(tx: &mut Tx<'_>, order: &Stored, d: &mut Detail) -> ApiResult<()> {
    loop {
        let all = paid_ones(tx, order.id()).await?;
        let most = all.iter().map(Try::left).max().unwrap_or(0);
        let amount = most.min(d.refundable(ORIGINAL));
        if amount < 1 {
            return Ok(());
        }
        give_back(tx, order, d, amount, "The order was cancelled", None).await?;
    }
}

/// What the gateway said about a refund: one of ours (`request`), or one somebody made elsewhere.
pub(super) async fn heard(
    records: &Records,
    org: &str,
    request: Option<&str>,
    v: &Values,
) -> ApiResult<()> {
    let by = Actor::person(GATEWAY);
    let settings = Settings::of(records, org).await?;
    let number = opt(v, "providerRefundId");
    in_tx!(records, org, &by, |tx| {
        let mut ours = match request {
            Some(r) => find(tx, doc! { "requests": r, "kind": "refund" }).await?,
            None => None,
        };
        if let (None, Some(n)) = (&ours, number) {
            ours = find(tx, doc! { "refund": n }).await?;
        }
        match ours {
            Some(t) => answered(tx, t, v, &settings).await,
            None if s(v, "status") == "refunded" => elsewhere(tx, v).await,
            None => Ok(()),
        }
    })
}

async fn answered(tx: &mut Tx<'_>, mut t: Try, v: &Values, settings: &Settings) -> ApiResult<()> {
    let was = t.status.clone();
    if was == "refunded" || t.record.is_some() {
        return Ok(());
    }
    if let Some(n) = opt(v, "providerRefundId") {
        t.refund = Some(n.to_owned());
    }
    let missing = || ApiError::not_found(orders::MISSING);
    match s(v, "status") {
        "processing" if was == "waiting" => {
            t.status = "processing".into();
            t.event(GATEWAY, "processing", "The gateway has it", "");
            t.save(tx).await
        }
        "refunded" => {
            t.status = "refunded".into();
            t.error.clear();
            let number = t.refund.clone().unwrap_or_default();
            t.event(GATEWAY, "refunded", "Given back", &number);
            t.save(tx).await?;
            let order = tx.maybe(orders::MODULE, &t.order).await?;
            let order = order.ok_or_else(missing)?;
            let mut d: Detail = order.detail()?;
            if was == "failed" {
                // It went through all the same.
                keep_back(tx, &t, t.amount).await?;
                d.refunded += t.amount;
            } else {
                d.refunding = (d.refunding - t.amount).max(0);
            }
            count(tx, &order, d, &t).await
        }
        "failed" if was != "failed" => {
            let error = s(v, "error");
            t.status = "failed".into();
            error.clone_into(&mut t.error);
            t.event(GATEWAY, "failed", "The gateway did not give it back", error);
            t.save(tx).await?;
            keep_back(tx, &t, -t.amount).await?;
            let order = tx.maybe(orders::MODULE, &t.order).await?;
            let order = order.ok_or_else(missing)?;
            let mut d: Detail = order.detail()?;
            d.refunded = (d.refunded - t.amount).max(0);
            d.refunding = (d.refunding - t.amount).max(0);
            let shown = money::shown(t.amount, &t.currency);
            let text = format!("The gateway did not give {shown} back");
            d.event(tx, "note", &text, error);
            let saved = steps::keep(tx, &order, order.values().clone(), &d).await?;
            if let Some(id) = &t.returned {
                returns::money_moved(tx, id, false, error).await?;
            }
            let subject = format!("{shown} did not go back for order {}", t.order_number);
            let lines = vec![
                format!("The payment gateway said: {error}"),
                "Try again under Online payments, or give the money back another way.".into(),
            ];
            notices::team(tx, settings, subject, lines, &saved).await
        }
        _ => Ok(()),
    }
}

/// What of the payment is taken by refunds.
async fn keep_back(tx: &mut Tx<'_>, t: &Try, amount: i64) -> ApiResult<()> {
    let of = t.of.clone().unwrap_or_default();
    if let Some(mut paid) = find(tx, doc! { "_id": of }).await? {
        paid.back = (paid.back + amount).max(0);
        paid.save(tx).await?;
    }
    Ok(())
}

/// Writes a refund that arrived into the order and the log.
async fn count(tx: &mut Tx<'_>, order: &Stored, mut d: Detail, t: &Try) -> ApiResult<()> {
    let values = order.values().clone();
    let input = steps::Refund {
        method: listed(tx, &t.method),
        reference: t.refund.clone().unwrap_or_default(),
        ..steps::Refund::default()
    };
    let shown = money::shown(t.amount, &t.currency);
    let text = format!("Gave back {shown} {PLACE}");
    steps::gave_back(tx, order, &values, &mut d, t.amount, &input, &text).await?;
    steps::keep(tx, order, values, &d).await?;
    Ok(())
}

/// A refund nobody asked for here: Finance sent it, or somebody at the gateway itself.
async fn elsewhere(tx: &mut Tx<'_>, v: &Values) -> ApiResult<()> {
    let (Some(number), Some(payment)) = (opt(v, "providerRefundId"), opt(v, "providerPaymentId"))
    else {
        return Ok(());
    };
    let one = doc! { "payment": payment, "kind": "payment", "status": "paid" };
    let Some(paid) = find(tx, one).await? else {
        return Ok(());
    };
    let amount = v.get("amount").and_then(Value::as_i64);
    let amount = amount.and_then(|a| minor(a, &paid.currency)).unwrap_or(0);
    if amount < 1 || amount > paid.amount {
        return Ok(());
    }
    // One of ours whose number the gateway told us here first.
    let waiting = doc! { "of": &paid.id, "kind": "refund", "amount": amount, "refund": Bson::Null, "status": { "$in": ["waiting", "processing"] } };
    if let Some(t) = find(tx, waiting).await? {
        let settings = Settings::of(tx.records, tx.org).await?;
        return answered(tx, t, v, &settings).await;
    }
    let Some(order) = tx.maybe(orders::MODULE, &paid.order).await? else {
        return Ok(());
    };
    let mut t = Try {
        id: new_id(),
        kind: "refund".into(),
        status: "refunded".into(),
        amount,
        payment: None,
        refund: Some(number.to_owned()),
        of: Some(paid.id.clone()),
        back: 0,
        record: by_hand(tx, order.id(), number, amount).await?,
        requests: vec![],
        by: GATEWAY.into(),
        events: vec![],
        created_at: now_ms(),
        ..paid.clone()
    };
    t.event(GATEWAY, "refunded", "Given back outside the shop", number);
    t.add(tx).await?;
    keep_back(tx, &t, amount).await?;
    if t.record.is_some() {
        return Ok(());
    }
    let mut d: Detail = order.detail()?;
    d.refunded = (d.refunded + amount).min(d.paid);
    count(tx, &order, d, &t).await
}

/// The refund somebody already wrote down on the order by hand: the same money is not counted again.
async fn by_hand(
    tx: &mut Tx<'_>,
    order: &str,
    number: &str,
    amount: i64,
) -> ApiResult<Option<String>> {
    let theirs = doc! { "values.order": order, "values.kind": "refund" };
    for r in tx.all("payments", theirs).await? {
        let reference = s(r.values(), "reference");
        let same = money::of(r.values().get("amount")) == Some(amount);
        let fits = reference == number || (reference.is_empty() && same);
        let credit = s(r.values(), "method") == crate::credit::METHOD;
        if fits && !credit && find(tx, doc! { "record": r.id() }).await?.is_none() {
            return Ok(Some(r.id().to_owned()));
        }
    }
    Ok(None)
}

/// Sends a refund once more that the gateway did not make.
pub async fn retry(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    let sent: ApiResult<Try> = in_tx!(records, org, actor, |tx| {
        let one = doc! { "_id": id, "kind": "refund" };
        let t = find(tx, one).await?;
        let mut t = t.ok_or_else(|| ApiError::not_found(MISSING))?;
        if t.status != "failed" {
            return Err(conflict(
                "Only a refund the gateway did not make can be sent once more.",
            ));
        }
        let paid = find(tx, doc! { "_id": &t.of }).await?;
        let paid = paid.ok_or_else(|| ApiError::not_found(MISSING))?;
        let order = tx.live(orders::MODULE, &t.order, orders::MISSING).await?;
        let mut d: Detail = order.detail()?;
        if t.amount > paid.left().min(d.refundable(ORIGINAL)) {
            return Err(conflict(
                "This money went back another way meanwhile, so it is not sent once more.",
            ));
        }
        keep_back(tx, &t, t.amount).await?;
        reserve(tx, &mut d, t.amount, "Sent once more");
        steps::keep(tx, &order, order.values().clone(), &d).await?;
        if let Some(r) = &t.returned {
            returns::money_moved(tx, r, true, "").await?;
        }
        t.requests
            .push(format!("{}-{}", t.id, t.requests.len() + 1));
        t.status = "waiting".into();
        (t.refund, t.error) = (None, String::new());
        t.event(&actor.email, "asked", "Sent once more", "");
        t.send(tx, paid.payment.as_deref()).await?;
        t.save(tx).await?;
        Ok(t)
    });
    Ok(sent?.json())
}
