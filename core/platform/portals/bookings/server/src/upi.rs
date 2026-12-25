//! Paying by UPI without a gateway: the page shows a QR code with the organization's UPI ID, the sum and the number of
//! the booking, and the guest types the reference of their bank. What a guest types proves nothing: the place is only
//! kept until somebody of the team has looked at the bank account and says yes or no. Then the money is counted like any
//! other the team writes down.

use crate::bookings::{self, Booking, MODULE, Money};
use crate::change;
use crate::cx::{Cx, Read, Tx, amount, bad, iso, now, taken, text};
use crate::notices::{self, about, note};
use crate::online;
use crate::setup::Setup;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write;

/// How often a guest may enter a reference for one booking, so that nobody keeps a place for nothing.
const TRIES: usize = 3;
/// The option of the payment methods for it.
const METHOD: &str = "wallet";

/// A payment a guest says they made.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Claim {
    /// The reference of their bank.
    pub reference: String,
    pub cents: i64,
    pub at: String,
    /// `waiting`, `confirmed` or `rejected`.
    pub status: String,
    /// Who of the team looked, and why they said no.
    pub by: String,
    pub note: String,
}

impl Booking {
    /// The payment the team still has to look for.
    pub fn claim(&self) -> Option<&Claim> {
        self.detail.claims.iter().find(|c| c.status == "waiting")
    }
}

/// Is this a UPI ID, such as name@bank?
pub fn is_id(id: &str) -> bool {
    let plain = |t: &str, more: &str| {
        (2..=64).contains(&t.len())
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || more.contains(char::from(b)))
    };
    id.split_once('@')
        .is_some_and(|(name, bank)| plain(name, ".-_") && plain(bank, "."))
}

fn escaped(t: &str) -> String {
    t.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// Can the guest of this booking pay by UPI now?
fn on(setup: &Setup, b: &Booking) -> bool {
    !setup.settings.upi_id.is_empty()
        && setup.currency == "INR"
        && online::payable(b)
        && b.detail.claims.len() < TRIES
}

/// What the QR code says, as every UPI app reads it; empty when it cannot be paid this way now.
pub fn code(setup: &Setup, b: &Booking) -> String {
    if !on(setup, b) {
        return String::new();
    }
    let owed = b.owed();
    format!(
        "upi://pay?pa={}&pn={}&am={}.{:02}&cu=INR&tn={}",
        setup.settings.upi_id,
        escaped(&setup.name),
        owed / 100,
        owed % 100,
        b.rec.v.s("number")
    )
}

/// How it stands, for the guest: whether they can pay this way, what waits, and what the team said last.
pub fn json(setup: &Setup, b: &Booking) -> Value {
    let code = code(setup, b);
    let last = b.detail.claims.last();
    let no = last.filter(|c| c.status == "rejected");
    json!({
        "code": code, "id": if code.is_empty() { "" } else { &setup.settings.upi_id }, "amount": amount(b.owed()),
        "waiting": b.claim().map(|c| &c.reference), "rejected": no.map(|c| json!({ "reference": c.reference, "note": c.note })),
    })
}

/// Letters and digits of a reference, in capitals.
fn clean(reference: &str) -> ApiResult<String> {
    let kept: String = reference.chars().filter(|c| !c.is_whitespace()).collect();
    let fits = (8..=35).contains(&kept.len()) && kept.bytes().all(|b| b.is_ascii_alphanumeric());
    if fits {
        return Ok(kept.to_uppercase());
    }
    Err(bad(
        "reference",
        "Enter the reference of your bank: 8 to 35 letters and digits, often 12 digits.",
    ))
}

/// Was this reference given before, on any booking? One payment pays one booking.
async fn used(tx: &mut Tx<'_>, reference: &str) -> ApiResult<bool> {
    tx.lock(&[format!("upi:{reference}")]).await?;
    let claimed = doc! { "detail.claims": { "$elemMatch": { "reference": reference, "status": { "$ne": "rejected" } } } };
    let paid = doc! { "values.reference": reference, "values.kind": "payment" };
    Ok(!tx.recs(MODULE, claimed, doc! {}).await?.is_empty()
        || !tx.recs("payments", paid, doc! {}).await?.is_empty())
}

/// The guest says that they paid. The place is kept until the team answers, at the latest until the start.
pub async fn claim(cx: Cx<'_>, setup: &Setup, id: &str, reference: &str) -> ApiResult<Booking> {
    let reference = clean(reference)?;
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if b.claim().is_some_and(|c| c.reference == reference) {
            return Ok(b);
        }
        if !on(setup, &b) {
            return Err(taken("This booking cannot be paid by UPI now."));
        }
        if used(tx, &reference).await? {
            return Err(bad(
                "reference",
                "This reference was given already. Look for the one of this payment.",
            ));
        }
        let cents = b.owed();
        b.detail.claims.push(Claim {
            reference: reference.clone(),
            cents,
            at: iso(now()),
            status: "waiting".into(),
            ..Claim::default()
        });
        b.set("upiReference", reference.clone());
        b.set("holdUntil", Value::Null);
        let name = b.rec.v.s("name").to_owned();
        let sum = setup.money(cents);
        let said = format!("Says that {sum} was paid by UPI: {reference}");
        note(&mut b.detail, &name, &said);
        b.save(tx).await?;
        let lines = vec![
            format!("{name} says that {sum} was paid by UPI with the reference {reference}."),
            "Look for it in the bank account, then confirm or reject it on the booking.".into(),
        ];
        notices::team(tx, setup, &b, "Look for a payment", lines).await?;
        Ok(b)
    })
}

/// Marks what waits as looked at. Answers the claim.
fn close(b: &mut Booking, who: &str, status: &str, why: &str) -> ApiResult<Claim> {
    let open = b.detail.claims.iter_mut().find(|c| c.status == "waiting");
    let c = open.ok_or_else(|| taken("No UPI payment waits for an answer."))?;
    status.clone_into(&mut c.status);
    who.clone_into(&mut c.by);
    why.clone_into(&mut c.note);
    let c = c.clone();
    b.set("upiReference", Value::Null);
    Ok(c)
}

/// The team found the money: `cents` of it, or what was to be paid. It is counted once, also when somebody wrote it down
/// by hand before; what the booking does not need any more is marked to give back.
pub async fn confirm(cx: Cx<'_>, setup: &Setup, id: &str, cents: i64) -> ApiResult<Booking> {
    let known = cx.r.choices(cx.org, "payments", "method");
    let method = known.iter().find(|(k, _)| k == METHOD);
    let method = method.map_or_else(String::new, |(k, _)| k.clone());
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let c = close(&mut b, &cx.who.email, "confirmed", "")?;
        // With too little money it goes on waiting for the rest.
        b.hold(setup);
        let m = Money {
            cents: if cents > 0 { cents } else { c.cents },
            method: method.clone(),
            reference: c.reference,
            ..Money::default()
        };
        if !bookings::count(tx, setup, &mut b, &m).await? {
            b.save(tx).await?;
        }
        Ok(b)
    })
}

/// The money is not there. The guest hears of it, and has the usual time to pay again.
pub async fn reject(cx: Cx<'_>, setup: &Setup, id: &str, why: &str) -> ApiResult<Booking> {
    let why = text("note", why, 1000)?;
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let c = close(&mut b, &cx.who.email, "rejected", &why)?;
        b.hold(setup);
        let said = format!("Did not find the UPI payment {}", c.reference);
        note(&mut b.detail, &cx.who.email, said);
        let lines = vec![
            format!(
                "We did not find your UPI payment with the reference {}.",
                c.reference
            ),
            why.clone(),
        ];
        let kind = if b.owed() > 0 && b.live() {
            "pending"
        } else {
            "message"
        };
        let letter = about(tx, setup, &mut b, kind, lines);
        b.save(tx).await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await?;
        Ok(b)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_an_id_and_a_reference() {
        assert!(is_id("aurora.studio@okhdfcbank") && is_id("9876543210@upi"));
        assert!(!is_id("aurora") && !is_id("a b@upi") && !is_id("aurora@") && !is_id("a@b&am=1"));
        assert_eq!(clean(" 4123 4567 8901 ").unwrap(), "412345678901");
        assert!(clean("1234567").is_err() && clean("12345678-9").is_err());
        assert_eq!(escaped("Auró & Co"), "Aur%C3%B3%20%26%20Co");
    }
}
