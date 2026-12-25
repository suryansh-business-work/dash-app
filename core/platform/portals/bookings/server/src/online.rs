//! Paying a booking online, through the payment gateway the organization connected in Integrations, and money that goes
//! back the same way. This portal never sees a key or a card: it asks for a page ([`portal_engine::checkout`]) and
//! believes only what Integrations says, never a browser. A booking remembers what was paid on its pages and each
//! refund that was asked for, so all of it changes in one transaction with the booking itself.
//!
//! Money goes back by itself when a booking that was paid here is cancelled, and when money came that the booking does
//! not need: its hold ran out, or it was paid twice. The gateway is asked up to [`TRIES`] times. After that the money
//! stays on the list of refunds to give back, and the team gets a message.

use crate::bookings::{self, Booking, MODULE, Money};
use crate::change;
use crate::cx::{Cx, HOUR, MINUTE, Read, Tx, Values, new_id, now, taken};
use crate::notices::{self, note};
use crate::setup::Setup;
use mongodb::bson::{Document, doc};
use portal_engine::checkout::{self, Ask, units};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What becomes of a page to pay on, and of a refund.
pub const PAGES: &str = "integrations.checkouts.updated";
pub const REFUNDS: &str = "integrations.refunds.updated";
/// What is asked of Integrations.
const ASK: &str = "payment-requests";
/// How often a refund is asked for before a person has to look.
const TRIES: usize = 3;
/// Who writes down what the gateway said.
const GATEWAY: &str = "Payment gateway";
const WAY: &str = "to the card or account it came from";

/// Money that was paid on a page of this portal.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Paid {
    /// The gateway's number of the payment.
    pub id: String,
    pub cents: i64,
    /// What of it went back, or was asked to go back.
    pub back: i64,
}

/// One sum that goes back through the gateway.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Back {
    /// Every number it was asked under, the newest last.
    pub requests: Vec<String>,
    /// The payment it is from.
    pub payment: String,
    pub cents: i64,
    /// `sent`, `again` (the gateway said no, and is asked once more at `at`), `done`, `failed` (a person has to do it)
    /// or `dropped` (it went back another way).
    pub status: String,
    /// When it was asked for last, or is asked for next.
    pub at: i64,
}

impl Back {
    /// It may still arrive by itself.
    pub fn flies(&self) -> bool {
        matches!(self.status.as_str(), "sent" | "again")
    }
}

/// Hundredths of an amount as a gateway counts it: the other way of [`units`].
fn cents_of(n: i64, currency: &str) -> i64 {
    match units(100, currency) {
        Some(1) => n * 100,
        Some(1000) => n / 10,
        _ => n,
    }
}

/* ------------------------------------ a page to pay on ------------------------------------ */

/// Whether the visitor can pay online now, and how the newest page stands: `none`, `waiting`, `open` (with its `url`),
/// `paid`, `failed`, `ended` or `review`.
pub async fn state(cx: Cx<'_>, setup: &Setup, b: &Booking) -> ApiResult<Value> {
    let page = checkout::page(cx.r, cx.org, &b.rec.id).await?;
    Ok(shown(setup, b, page))
}

fn shown(setup: &Setup, b: &Booking, page: Option<Value>) -> Value {
    let page = page.unwrap_or_else(|| json!({ "status": "none", "url": "" }));
    json!({ "on": setup.settings.pay_online && payable(b), "status": page["status"], "url": page["url"] })
}

/// The visitor may pay: something is owed, the team does not have to say yes first, and the place is still held.
pub fn payable(b: &Booking) -> bool {
    let hold = b.rec.v.at("holdUntil");
    let open = b.live() && b.owed() > 0 && !b.detail.wait_team;
    // While the team looks for a payment by UPI, nobody pays a second time.
    open && b.claim().is_none() && (hold == 0 || hold > now())
}

/// Opens a page for what is owed, or answers the one that is open. Without a gateway it says `failed`, and the
/// organization's own way to pay is left.
pub async fn pay(cx: Cx<'_>, setup: &Setup, b: &Booking) -> ApiResult<Value> {
    if !setup.settings.pay_online || !payable(b) {
        return Err(taken("This booking cannot be paid online now."));
    }
    let v = &b.rec.v;
    #[allow(clippy::cast_precision_loss)]
    let ask = Ask {
        about: &b.rec.id,
        reference: v.s("number"),
        title: v.s("what"),
        name: v.s("name"),
        phone: v.s("phone"),
        email: v.s("email"),
        // Without the private key: the gateway must not see it.
        back: &notices::page(cx.org, "/my?paid=1"),
        amount: b.owed() as f64 / 100.0,
    };
    match checkout::ask(cx.r, cx.org, &cx.who.email, ask).await {
        Ok(_) => cx.r.outbox_ready.notify_one(),
        // The currency has no smaller coins, so the gateway cannot say this sum.
        Err(e) if e.status.is_client_error() => {
            return Ok(shown(
                setup,
                b,
                Some(json!({ "status": "failed", "url": "" })),
            ));
        }
        Err(e) => return Err(e),
    }
    let page = checkout::ready(cx.r, cx.org, &b.rec.id).await?;
    Ok(shown(setup, b, page))
}

/* ------------------------------------ what the gateway says ------------------------------------ */

/// The number of the request an event answers, when this portal asked for it.
fn request(cx: Cx<'_>, ev: &Envelope) -> Option<String> {
    let source = ev.data["source"].as_str()?;
    let mine = format!("{}.{ASK}:", cx.r.def.id);
    source.strip_prefix(&mine).map(str::to_owned)
}

/// News of a page, a payment or a refund. Only Integrations is believed.
pub async fn heard(cx: Cx<'_>, ev: &Envelope) -> ApiResult<()> {
    if ev.source != "integrations" {
        return Ok(());
    }
    let v = crate::cx::values(ev.data["values"].clone());
    let ours = request(cx, ev);
    match ev.kind.as_str() {
        REFUNDS => refund(cx, ours.as_deref(), &v).await,
        PAGES => page_news(cx, ev).await,
        _ => {
            // First the money: it is counted once, however often this is told.
            if v.s("status") == "captured" {
                captured(cx, ours.is_some(), &v).await?;
            }
            page_news(cx, ev).await
        }
    }
}

/// Keeps the page up to date. What was paid on it is counted by [`captured`].
async fn page_news(cx: Cx<'_>, ev: &Envelope) -> ApiResult<()> {
    let told = checkout::heard(cx.r, ev).await;
    told.map(|_| ()).map_err(|e| ApiError::internal(&e))
}

/// A payment the gateway took with a booking's number as its reference; `ours`: on a page of this portal.
async fn captured(cx: Cx<'_>, ours: bool, v: &Values) -> ApiResult<()> {
    let (number, payment) = (v.s("reference"), v.s("providerPaymentId"));
    if number.is_empty() || payment.is_empty() {
        return Ok(());
    }
    let found = cx
        .find(MODULE, doc! { "values.number": number }, doc! {})
        .await?;
    let Some(b) = found.first() else {
        return Ok(());
    };
    let setup = Setup::load(cx).await?;
    let currency = v.s("currency");
    if !currency.is_empty() && !currency.eq_ignore_ascii_case(&setup.currency) {
        return strange(cx, &setup, &b.id, payment, currency).await;
    }
    let method = "online-payment";
    let known = cx.r.choices(cx.org, "payments", "method");
    let m = Money {
        boss: true,
        cents: cents_of(v.n("amount"), &setup.currency),
        method: known
            .iter()
            .find(|(k, _)| k == method)
            .map_or_else(String::new, |(k, _)| k.clone()),
        reference: payment.to_owned(),
        online: ours,
        ..Money::default()
    };
    bookings::money(cx, &setup, &b.id, &m).await.map(|_| ())
}

/// Money in another currency is not counted. The team looks at it, and hears of it once.
async fn strange(
    cx: Cx<'_>,
    setup: &Setup,
    id: &str,
    payment: &str,
    currency: &str,
) -> ApiResult<()> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let what = format!("A payment in {currency} came and was not counted: {payment}");
        if b.detail.log.iter().any(|e| e.what == what) {
            return Ok(());
        }
        note(&mut b.detail, GATEWAY, &what);
        b.save(tx).await?;
        notices::team(tx, setup, &b, "Look at a payment", vec![what.clone()]).await
    })
}

/* ------------------------------------ money back ------------------------------------ */

/// What a booking does not need of `cents` that just came in, with `before` paid already.
pub fn extra(b: &Booking, before: i64, m: &Money) -> i64 {
    if b.rec.v.s("status") == "cancelled" {
        // It came after the booking was cancelled: all of it goes back.
        m.cents
    } else if m.online || b.detail.claims.iter().any(|c| c.reference == m.reference) {
        (m.cents - (b.rec.v.cents("price") - before).max(0)).max(0)
    } else {
        0
    }
}

/// Sends up to `cents` back through the gateway, from what was paid there. The caller saves the booking. Answers how
/// much is on its way.
pub async fn send_back(
    tx: &mut Tx<'_>,
    setup: &Setup,
    b: &mut Booking,
    cents: i64,
) -> ApiResult<i64> {
    let mut sum = 0;
    for i in (0..b.detail.online.len()).rev() {
        let p = &mut b.detail.online[i];
        let part = (cents - sum).min(p.cents - p.back);
        if part <= 0 {
            continue;
        }
        p.back += part;
        sum += part;
        let back = Back {
            requests: vec![new_id()],
            payment: p.id.clone(),
            cents: part,
            status: "sent".into(),
            at: now(),
        };
        ask(tx, setup, b, &back).await?;
        b.detail.backs.push(back);
    }
    if sum > 0 {
        let text = format!("{} is on its way back {WAY}", setup.money(sum));
        note(&mut b.detail, GATEWAY, text);
    }
    Ok(sum)
}

/// Asks Integrations for a refund. The same number asked twice is done once.
async fn ask(tx: &mut Tx<'_>, setup: &Setup, b: &Booking, back: &Back) -> ApiResult<()> {
    let id = back.requests.last();
    let values = json!({
        "kind": "refund", "status": "queued", "requestId": id, "reference": b.rec.v.s("number"),
        "amount": units(back.cents, &setup.currency), "currency": setup.currency, "paymentId": back.payment,
    });
    let data = json!({ "id": id, "title": "", "values": values, "changed": [], "source": null });
    tx.say(&format!("{ASK}.created"), data).await
}

/// What the gateway said about a refund: one of ours, or one that somebody made in Finance or at the gateway itself.
async fn refund(cx: Cx<'_>, ours: Option<&str>, v: &Values) -> ApiResult<()> {
    let mut found = Vec::new();
    if let Some(r) = ours {
        let of = doc! { "detail.backs.requests": r };
        found = cx.find(MODULE, of, doc! {}).await?;
    }
    let payment = v.s("providerPaymentId");
    if found.is_empty() && !payment.is_empty() {
        let of = doc! { "detail.online.id": payment };
        found = cx.find(MODULE, of, doc! {}).await?;
    }
    let Some(id) = found.first().map(|b| &b.id) else {
        return Ok(());
    };
    let setup = Setup::load(cx).await?;
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let known = |x: &Back| ours.is_some_and(|r| x.requests.iter().any(|q| q == r));
        let mut at = b.detail.backs.iter().position(known);
        if at.is_none() && v.s("status") == "refunded" {
            // One of ours whose number the gateway told first.
            let cents = cents_of(v.n("amount"), &setup.currency);
            let same = |x: &Back| x.flies() && x.payment == payment && x.cents == cents;
            at = b.detail.backs.iter().position(same);
        }
        match (v.s("status"), at) {
            ("refunded", at) => arrived(tx, &setup, &mut b, at, v).await,
            ("failed", Some(i)) => refused(tx, &setup, &mut b, i, ours, v.s("error")).await,
            _ => Ok(()),
        }
    })
}

/// Money went back: it is counted once, and the visitor hears of it.
async fn arrived(
    tx: &mut Tx<'_>,
    setup: &Setup,
    b: &mut Booking,
    at: Option<usize>,
    v: &Values,
) -> ApiResult<()> {
    let cents = match at {
        Some(i) if b.detail.backs[i].status == "done" => return Ok(()),
        Some(i) => {
            b.detail.backs[i].status = "done".into();
            b.detail.backs[i].cents
        }
        None => cents_of(v.n("amount"), &setup.currency),
    };
    let number = v.s("providerRefundId");
    let reference = if number.is_empty() {
        at.and_then(|i| b.detail.backs[i].requests.last().cloned())
    } else {
        Some(number.to_owned())
    };
    let Some(reference) = reference else {
        return Ok(());
    };
    let most = b.rec.v.cents("paid") - b.rec.v.cents("refunded");
    if cents <= 0 || cents > most {
        // Somebody wrote it down by hand already.
        let text = format!("The gateway gave {} back: {reference}", setup.money(cents));
        note(&mut b.detail, GATEWAY, text);
        return b.save(tx).await;
    }
    let m = Money {
        refund: true,
        boss: true,
        online: true,
        cents,
        reference,
        note: format!("It goes {WAY}, which can take a few days."),
        ..Money::default()
    };
    if at.is_none() {
        if bookings::told(tx, &b.rec.id, &m).await? {
            return Ok(());
        }
        let of = v.s("providerPaymentId");
        if let Some(p) = b.detail.online.iter_mut().find(|p| p.id == of) {
            p.back = (p.back + cents).min(p.cents);
        }
    }
    if !bookings::count(tx, setup, b, &m).await? {
        // Told under another number before: only this refund is over.
        b.save(tx).await?;
    }
    Ok(())
}

/// The gateway did not give it back: it is asked again a little later, and after the last try the team has to do it.
async fn refused(
    tx: &mut Tx<'_>,
    setup: &Setup,
    b: &mut Booking,
    i: usize,
    request: Option<&str>,
    error: &str,
) -> ApiResult<()> {
    let back = &mut b.detail.backs[i];
    if back.status != "sent" || back.requests.last().map(String::as_str) != request {
        // Old news about an earlier try.
        return Ok(());
    }
    let tries = back.requests.len();
    let sum = setup.money(back.cents);
    if tries < TRIES {
        back.status = "again".into();
        back.at = now() + i64::try_from(tries).unwrap_or(1) * 10 * MINUTE;
        let text = format!("The gateway did not give {sum} back, it is tried again. {error}");
        note(&mut b.detail, GATEWAY, text);
        return b.save(tx).await;
    }
    back.status = "failed".into();
    let text = format!("The gateway did not give {sum} back. {error}");
    note(&mut b.detail, GATEWAY, text);
    b.save(tx).await?;
    let lines = vec![
        format!("The payment gateway refused to give {sum} back {TRIES} times. {error}"),
        "Please give it back another way and write it down on the booking.".into(),
    ];
    notices::team(tx, setup, b, "Money to give back", lines).await
}

/// The bookings whose refunds the clock looks after.
pub fn open() -> Document {
    doc! { "detail.backs.status": { "$in": ["sent", "again"] } }
}

/// Asks again for refunds the gateway refused, and about those it said nothing of for an hour.
pub async fn tick(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<()> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let mut backs = std::mem::take(&mut b.detail.backs);
        let mut acted = false;
        for back in &mut backs {
            let late = now();
            match back.status.as_str() {
                "again" if back.at <= late && b.rec.v.cents("refundDue") < back.cents => {
                    // Somebody gave it back meanwhile.
                    back.status = "dropped".into();
                }
                "again" if back.at <= late => {
                    back.requests.push(new_id());
                    back.status = "sent".into();
                    back.at = late;
                    ask(tx, setup, &b, back).await?;
                }
                "sent" if back.at <= late - HOUR => {
                    back.at = late;
                    ask(tx, setup, &b, back).await?;
                }
                _ => continue,
            }
            acted = true;
        }
        b.detail.backs = backs;
        if acted { b.save(tx).await } else { Ok(()) }
    })
}

#[cfg(test)]
mod tests {
    use super::cents_of;

    #[test]
    fn reads_amounts_as_gateways_write_them() {
        let said = [
            cents_of(1050, "INR"),
            cents_of(10, "JPY"),
            cents_of(10_500, "KWD"),
        ];
        assert_eq!(said, [1050, 1000, 1050]);
    }
}
