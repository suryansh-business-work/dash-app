//! Asking for money from the wallet. Finance keeps the wallet and decides; this portal shows what it said
//! (`finance.payee-wallets.snapshot`) and asks with `client.withdrawal-requests.created`. Finance trusts the address in
//! that event, so it is always that of the signed-in person ([`Partner::email`]), never one from the request: nobody
//! asks for a colleague's money, and nobody for a partner they do not work for now.

use super::area::Partner;
use super::{WALLETS, WITHDRAWALS, coll, text};
use crate::store::{field_error, refuse};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::links::token_hash;
use portal_engine::money::money;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const REQUEST: &str = "client.withdrawal-requests.created";
/// Finance did not answer yet.
const SENT: &str = "sent";
/// Requests of one person that may wait at once; Finance takes no more either.
const WAITING: usize = 10;
/// One request after the other, so that two at once never ask for more than there is.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Where money may go: a name and the last four characters, never the whole number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub last4: String,
    pub verified: bool,
}

/// The wallet of one address, as Finance told it last.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Wallet {
    pub available: f64,
    pub currency: String,
    /// The smallest withdrawal.
    pub minimum: f64,
    pub accounts: Vec<Account>,
    #[serde(skip_serializing)]
    at: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Asked {
    _id: String,
    amount: f64,
    /// What Finance approved, or still looks at.
    answered: f64,
    account: Document,
    note: String,
    status: String,
    reason: String,
    made: Option<DateTime>,
    /// When Finance answered first, in milliseconds.
    heard: Option<i64>,
}

impl Asked {
    /// Is the wallet Finance told last one without this request? Then its money is not free any more.
    fn held(&self, told: i64) -> bool {
        self.status != "rejected" && self.heard.is_none_or(|h| h >= told)
    }

    fn shown(&self) -> Value {
        let word = |k: &str| self.account.get_str(k).unwrap_or_default();
        let amount = if self.answered > 0.0 {
            self.answered
        } else {
            self.amount
        };
        json!({
            "id": self._id, "asked": self.amount, "amount": amount, "status": self.status, "reason": self.reason,
            "note": self.note, "label": word("label"), "last4": word("last4"), "at": self.made.map(stamp),
        })
    }
}

#[allow(clippy::cast_possible_truncation)]
fn minor(amount: f64) -> i64 {
    (amount * 100.0).round() as i64
}

#[allow(clippy::cast_precision_loss)]
fn major(cents: i64) -> f64 {
    cents as f64 / 100.0
}

async fn asked(records: &Records, me: &Partner) -> ApiResult<Vec<Asked>> {
    let mine = doc! { "orgId": &me.org, "email": &me.email };
    super::rows(records, WITHDRAWALS, mine, doc! { "made": -1 }).await
}

/// The person's own wallet with what is still free in it, and what they asked for. None: Finance keeps no wallet for
/// this address.
async fn own(records: &Records, me: &Partner) -> ApiResult<(Option<Wallet>, Vec<Asked>)> {
    let wallets = records.db.collection::<Wallet>(WALLETS);
    let mine = doc! { "_id": format!("{}:{}", me.org, me.email), "orgId": &me.org };
    let (mut wallet, all) = (wallets.find_one(mine).await?, asked(records, me).await?);
    if let Some(w) = wallet.as_mut() {
        let held = all.iter().filter(|a| a.held(w.at));
        let held: i64 = held.map(|a| minor(a.amount)).sum();
        w.available = major((minor(w.available) - held).max(0));
    }
    Ok((wallet, all))
}

pub async fn shown(records: &Records, me: &Partner) -> ApiResult<Value> {
    let (wallet, all) = own(records, me).await?;
    let requests: Vec<Value> = all.iter().map(Asked::shown).collect();
    Ok(json!({ "wallet": wallet, "requests": requests }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    /// Made by the page when the form opens: the same one again is the same request.
    key: String,
    amount: f64,
    account_id: String,
    note: String,
}

/// The account the money goes to, or what is wrong.
fn checked<'a>(w: &'a Wallet, b: &Input) -> ApiResult<&'a Account> {
    let wrong = |m: String| Err(field_error("amount", m));
    let odd = (b.amount * 100.0 - (b.amount * 100.0).round()).abs() > 1e-6;
    if !b.amount.is_finite() || b.amount <= 0.0 || odd {
        return wrong("Enter an amount above 0 with at most two decimal places.".into());
    }
    if b.amount < w.minimum {
        let least = money(w.minimum, &w.currency);
        return wrong(format!("The minimum withdrawal is {least}."));
    }
    if minor(b.amount) > minor(w.available) {
        let most = money(w.available, &w.currency);
        return wrong(format!("You can withdraw up to {most}."));
    }
    let to = w.accounts.iter().find(|a| a.id == b.account_id);
    let to = to.ok_or_else(|| field_error("accountId", "Choose one of your accounts."))?;
    if !to.verified {
        let m = "This account is not checked yet. Choose another one.";
        return Err(field_error("accountId", m));
    }
    Ok(to)
}

/// Asks Finance for money from the signed-in person's own wallet.
pub async fn ask(records: &Records, me: &Partner, b: &Input) -> ApiResult<Value> {
    let key = b.key.trim();
    if !(8..=64).contains(&key.len()) {
        return Err(refuse("Open the form again."));
    }
    let note = text("note", &b.note, 500, None)?;
    let id = token_hash(&format!("{}|{}|{key}", me.org, me.email));
    let _turn = ONE_AT_A_TIME.lock().await;
    let (wallet, all) = own(records, me).await?;
    if let Some(before) = all.iter().find(|a| a._id == id) {
        let same = minor(before.amount) == minor(b.amount)
            && before.account.get_str("id") == Ok(b.account_id.as_str());
        return if same {
            Ok(before.shown())
        } else {
            Err(refuse("This request was sent already."))
        };
    }
    let wallet = wallet.ok_or_else(|| refuse("There is nothing to withdraw yet."))?;
    let to = checked(&wallet, b)?;
    let waits = |a: &&Asked| [SENT, "pending"].contains(&a.status.as_str());
    if all.iter().filter(waits).count() >= WAITING {
        return Err(refuse(format!(
            "{WAITING} of your requests wait for a decision. Ask again after that."
        )));
    }
    let made = DateTime::now();
    let row = doc! {
        "_id": &id, "orgId": &me.org, "email": &me.email, "partner": &me.id, "amount": b.amount, "note": &note, "status": SENT,
        "account": { "id": &to.id, "label": &to.label, "last4": &to.last4 }, "made": made, "at": 0_i64,
    };
    let data = json!({
        "id": id, "title": "Withdrawal request", "source": null, "changed": [],
        "values": { "email": me.email, "amount": b.amount, "accountId": to.id, "note": note },
    });
    let ev = Envelope::new(REQUEST, "client", &me.org, &me.email, 0, data);
    // Both or neither: a request Finance never hears of would hold its money here for ever.
    let mut tx = records.client.start_session().await?;
    tx.start_transaction().await?;
    let kept = coll(records, WITHDRAWALS);
    kept.insert_one(row).session(&mut tx).await?;
    let outbox = coll(records, OUTBOX);
    outbox.insert_one(ev.outbox_doc()).session(&mut tx).await?;
    tx.commit_transaction().await?;
    records.outbox_ready.notify_one();
    let new = Asked {
        _id: id,
        amount: b.amount,
        account: doc! { "label": &to.label, "last4": &to.last4 },
        note,
        status: SENT.into(),
        made: Some(made),
        ..Asked::default()
    };
    Ok(new.shown())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_holds_its_money_until_finance_tells_a_wallet_that_knows_it() {
        let a = |status: &str, heard| Asked {
            status: status.into(),
            heard,
            ..Asked::default()
        };
        assert!(a(SENT, None).held(50));
        assert!(
            a("pending", Some(60)).held(50),
            "the wallet is an older one"
        );
        assert!(!a("pending", Some(40)).held(50));
        assert!(!a("rejected", Some(60)).held(50));
    }

    #[test]
    fn an_amount_is_checked_to_the_cent() {
        let w = Wallet {
            available: 0.3,
            currency: "USD".into(),
            minimum: 0.1,
            accounts: vec![Account {
                id: "a".into(),
                verified: true,
                ..Account::default()
            }],
            at: 0,
        };
        let b = |amount| Input {
            amount,
            account_id: "a".into(),
            ..Input::default()
        };
        assert!(checked(&w, &b(0.1 + 0.2)).is_ok());
        for bad in [0.0, -1.0, 0.05, 0.31, 0.155, f64::NAN, f64::INFINITY] {
            assert!(checked(&w, &b(bad)).is_err(), "{bad}");
        }
    }
}
