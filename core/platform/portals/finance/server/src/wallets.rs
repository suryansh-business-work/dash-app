//! The wallet of a payee: money that is theirs and stays with the organization until they ask for it. An approved
//! release goes there when the settings say so, or when an owner or admin puts it there; a withdrawal the payee asked
//! for in the Client portal takes it out again. So what is available is
//!
//! > the approved amounts of the releases that are `in-wallet`, less every withdrawal asked for from the wallet that
//! > was not rejected (what was asked while it waits, what was approved after that).
//!
//! Releases paid to the bank and withdrawals Finance entered itself are not part of it. A withdrawal that failed at
//! the bank keeps its money back until it is sent again or rejected.
//!
//! Other portals hear of it and ask through events only:
//!
//! | Event | What it carries |
//! | --- | --- |
//! | `finance.payee-wallets.snapshot` | One payee: what is available and the accounts money went to or was asked for |
//! | `client.withdrawal-requests.created` | A payee asks for money; heard from the Client portal alone |
//! | `finance.withdrawal-requests.updated` | What became of that request, now and at each later step |
//!
//! The accounts and the payout cycle a payee sets up themselves are in `payee_accounts.rs`.

use crate::accounts::{self, Account};
use crate::bank;
use crate::billing::{major, minor};
use crate::locks::{hold, is_duplicate};
use crate::orders::word;
use crate::payee_accounts;
use crate::payees::{self, key_of};
use crate::routes::{obj, opt_text, settings_of, status_of};
use crate::rules::{self, number, text};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, Document, doc};
use mongodb::options::{Collation, CollationStrength};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::money::money;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::schedule;
use portal_engine::seal::Sealer;
use portal_engine::vault;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

pub const REQUESTS: &str = "client.withdrawal-requests.created";
pub const SNAPSHOT: &str = "platform.snapshot.requested";
pub const WALLET: &str = "finance.payee-wallets.snapshot";
pub const ANSWER: &str = "finance.withdrawal-requests.updated";
/// The portal whose people ask; anybody else's request is dropped.
const ASKER: &str = "client";
/// A release whose money stands in the payee's wallet.
pub const IN_WALLET: &str = "in-wallet";
/// The source of a withdrawal made from a request.
const SOURCE: &str = "client.withdrawal-requests:";
const DONE: &str = "_wallet_requests";
/// Requests of one payee that may wait for a decision at the same time.
const OPEN: usize = 10;

/// Did the payee ask for this withdrawal from their wallet?
fn from_wallet(r: &RecordView) -> bool {
    r.source.as_deref().is_some_and(|s| s.starts_with(SOURCE))
}

/// What a record puts into its payee's wallet (below 0: takes out), in cents.
pub fn moves(module: &str, r: &RecordView) -> i64 {
    let v = &r.values;
    let status = status_of(r);
    match (module, status.as_str()) {
        ("payouts", IN_WALLET) => minor(number(v, "approvedAmount")),
        ("withdrawals", "rejected") => 0,
        ("withdrawals", "pending") if from_wallet(r) => -minor(number(v, "amountRequested")),
        ("withdrawals", _) if from_wallet(r) => -minor(number(v, "approvedAmount")),
        _ => 0,
    }
}

/// A payee's records in a module, whatever the case their address was typed in.
pub async fn of_payee(
    records: &Records,
    org: &str,
    module: &str,
    email: &str,
) -> ApiResult<Vec<RecordView>> {
    let any_case = Collation::builder()
        .locale("en")
        .strength(CollationStrength::Secondary)
        .build();
    let found: Vec<Document> = records
        .coll(module)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.payeeEmail": email })
        .collation(any_case)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(found.iter().map(RecordView::from_doc).collect())
}

/// An account of a payee. Its id is that of the first withdrawal that named it, so it stays the same.
struct Known {
    id: String,
    account: Account,
    verified: bool,
    payee: String,
    kind: String,
}

impl Known {
    /// The last four characters: of the number, or of a UPI id before its @.
    fn last4(&self) -> String {
        let all = match self.account.upi.split_once('@') {
            Some((name, _)) => name,
            None => &self.account.number,
        };
        let skip = all.chars().count().saturating_sub(4);
        all.chars().skip(skip).collect()
    }

    fn told(&self) -> Value {
        let what = if self.account.upi.is_empty() {
            "bank account"
        } else {
            "UPI"
        };
        json!({
            "id": self.id, "label": format!("{} ({what})", self.account.holder).trim(), "last4": self.last4(),
            "verified": self.verified,
        })
    }
}

/// The accounts a payee's withdrawals named, oldest first; one whose last check failed is not offered.
async fn accounts_of(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    email: &str,
    withdrawals: &[RecordView],
) -> ApiResult<Vec<Known>> {
    let ids: Vec<&str> = withdrawals.iter().map(|r| r.id.as_str()).collect();
    let checked = payees::last_checks(records, org, &ids).await?;
    let mut all: Vec<(Known, bool)> = Vec::new();
    for r in withdrawals {
        let mut account = crate::routes::account_of(r);
        if account.method == "upi" {
            account.number = String::new();
        } else {
            account.upi = String::new();
            let full = vault::number(&records.db, sealer, org, "withdrawals", &r.id).await?;
            account.number = full.unwrap_or_default();
        }
        if !accounts::problems(&account).is_empty() {
            continue;
        }
        let verified = rules::flag(&r.values, "accountVerified") == Some(true);
        let failed = checked.get(&r.id).map(|outcome| outcome == "failed");
        let same = |k: &Known| {
            let (a, b) = (&k.account, &account);
            (&a.number, &a.ifsc, &a.upi) == (&b.number, &b.ifsc, &b.upi)
        };
        if let Some((known, wrong)) = all.iter_mut().find(|(k, _)| same(k)) {
            known.verified |= verified;
            *wrong = failed.unwrap_or(*wrong);
        } else {
            let known = Known {
                id: r.id.clone(),
                account,
                verified,
                payee: text(&r.values, "payee").unwrap_or_default(),
                kind: text(&r.values, "payeeType").unwrap_or_default(),
            };
            all.push((known, failed.unwrap_or(false)));
        }
    }
    // Those the payee added themselves, once they are checked.
    for (id, account) in payee_accounts::verified(records, sealer, org, email).await? {
        let same = |k: &Known| {
            let (a, b) = (&k.account, &account);
            (&a.number, &a.ifsc, &a.upi) == (&b.number, &b.ifsc, &b.upi)
        };
        if let Some((known, wrong)) = all.iter_mut().find(|(k, _)| same(k)) {
            known.verified = true;
            *wrong = false;
            continue;
        }
        let before = match withdrawals.last() {
            Some(r) => Some(r.clone()),
            None => of_payee(records, org, "payouts", email).await?.pop(),
        };
        let values = before.map(|r| r.values).unwrap_or_default();
        let kind = Some(payees::kind_of(&values)).filter(|k| !k.is_empty());
        let known = Known {
            id,
            verified: true,
            payee: text(&values, "payee").unwrap_or_else(|| account.holder.clone()),
            kind: kind.unwrap_or_else(|| "partner".into()),
            account,
        };
        all.push((known, false));
    }
    let right = all.into_iter().filter(|(_, wrong)| !wrong);
    Ok(right.map(|(known, _)| known).collect())
}

struct Wallet {
    /// In cents; never below 0.
    available: i64,
    /// Requests that wait for a decision.
    waiting: usize,
    accounts: Vec<Known>,
}

async fn wallet_of(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    email: &str,
) -> ApiResult<Wallet> {
    let releases = of_payee(records, org, "payouts", email).await?;
    let withdrawals = of_payee(records, org, "withdrawals", email).await?;
    let into: i64 = releases.iter().map(|r| moves("payouts", r)).sum();
    let out: i64 = withdrawals.iter().map(|r| moves("withdrawals", r)).sum();
    let waits = |r: &&RecordView| from_wallet(r) && status_of(r) == "pending";
    Ok(Wallet {
        available: (into + out).max(0),
        waiting: withdrawals.iter().filter(waits).count(),
        accounts: accounts_of(records, sealer, org, email, &withdrawals).await?,
    })
}

// ---- Events out ----

/// Queues an event. One with the same id that still waits there stands for it.
pub async fn send(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let outbox = records.db.collection::<Document>(OUTBOX);
    match outbox.insert_one(ev.outbox_doc()).await {
        Err(e) if !is_duplicate(&e) => Err(e.into()),
        _ => {
            records.outbox_ready.notify_one();
            Ok(())
        }
    }
}

/// Tells what one payee may take out and where to. Whole account numbers never leave Finance.
pub async fn tell(records: &Records, sealer: &Sealer, org: &str, email: &str) -> ApiResult<()> {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return Ok(());
    }
    // One at a time, so the last one told is the last one read.
    hold(records, org, &format!("wallet-told:{email}"), async {
        let w = wallet_of(records, sealer, org, &email).await?;
        let settings = settings_of(records, org).await?;
        let kind = w.accounts.first().map_or("partner", |a| a.kind.as_str());
        let paid = payee_accounts::cycle_of(records, org, &email, kind).await?;
        let mut values = json!({
            "email": email, "available": major(w.available), "currency": records.currency(org),
            "minimum": rules::minimum_for(&settings, kind),
            "accounts": w.accounts.iter().map(Known::told).collect::<Vec<_>>(),
        });
        for key in ["cycle", "day", "nextPayout"] {
            values[key] = paid[key].clone();
        }
        let data =
            json!({ "id": email, "title": email, "org": org, "values": values, "changed": [] });
        send(
            records,
            &Envelope::new(WALLET, "finance", org, "finance@events", 0, data),
        )
        .await
    })
    .await
}

/// Tells the wallet of every payee of an organization who has an address.
async fn tell_all(records: &Records, sealer: &Sealer, org: &str) -> ApiResult<()> {
    let mut emails = BTreeSet::new();
    for module in ["payouts", "withdrawals"] {
        let here = doc! { "orgId": org, "deletedAt": Bson::Null };
        let found = records
            .coll(module)
            .distinct("values.payeeEmail", here)
            .await?;
        emails.extend(found.iter().filter_map(Bson::as_str).map(str::to_lowercase));
    }
    for email in &emails {
        tell(records, sealer, org, email).await?;
    }
    Ok(())
}

/// The Client portal started and asks what it missed.
pub async fn retell(records: &Records, sealer: &Sealer, ev: &Envelope) -> ApiResult<()> {
    if ev.source != ASKER {
        return Ok(());
    }
    let orgs = schedule::orgs(records).await;
    for org in orgs.map_err(portal_engine::error::ApiError::bad_request)? {
        tell_all(records, sealer, &org).await?;
    }
    Ok(())
}

/// After a change of Finance's own records: the payee's wallet is told anew, and a request hears what became of it.
pub async fn on_own(records: &Records, sealer: &Sealer, ev: &Envelope) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    match ev.kind.split('.').nth(1) {
        Some("payouts" | "withdrawals") => {}
        Some("settings") => {
            let changed = ev.data["changed"].as_array().into_iter().flatten();
            let mut keys = changed.filter_map(Value::as_str);
            if keys.any(|k| k.starts_with("minWithdrawal")) {
                tell_all(records, sealer, org).await?;
            }
            return Ok(());
        }
        _ => return Ok(()),
    }
    payee_accounts::warn_changed(records, sealer, ev).await?;
    let email = ev.data["values"]["payeeEmail"].as_str();
    tell(records, sealer, org, email.unwrap_or_default()).await?;
    let request = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix(SOURCE));
    if let (Some(request), Some(id)) = (request, ev.data["id"].as_str())
        && let Some(now) = records.get(org, "withdrawals", id).await?
    {
        answer(records, org, request, &Said::of(&now)).await?;
    }
    Ok(())
}

/// What a request is told: the status of its withdrawal, or `rejected` with the reason it made none.
struct Said {
    status: String,
    reason: Option<String>,
    email: String,
    amount: f64,
    withdrawal: Option<String>,
    version: i64,
}

impl Said {
    fn of(r: &RecordView) -> Self {
        let v = &r.values;
        let status = status_of(r);
        let why = if status == "failed" {
            "failureReason"
        } else {
            "decisionReason"
        };
        Self {
            reason: text(v, why),
            email: key_of(v),
            amount: number(
                v,
                if status == "pending" {
                    "amountRequested"
                } else {
                    "approvedAmount"
                },
            ),
            withdrawal: Some(r.id.clone()),
            version: r.version,
            status,
        }
    }
}

async fn answer(records: &Records, org: &str, request: &str, s: &Said) -> ApiResult<()> {
    let values = json!({
        "requestId": request, "email": s.email, "status": s.status, "reason": s.reason, "amount": s.amount,
        "withdrawal": s.withdrawal,
    });
    let data = json!({ "id": request, "title": request, "values": values, "changed": ["status"] });
    let mut ev = Envelope::new(ANSWER, "finance", org, "finance@events", 0, data);
    ev.id = format!("withdrawal-request-{org}-{request}-{}", s.version);
    send(records, &ev).await
}

// ---- A request ----

fn done(records: &Records) -> Collection<Document> {
    records.db.collection(DONE)
}

/// Why a request makes no withdrawal, in words for the payee; else the account it goes to.
fn problem<'a>(
    w: &'a Wallet,
    settings: &Map<String, Value>,
    currency: &str,
    (amount, account): (f64, &str),
) -> Result<&'a Known, String> {
    let cash = |x: f64| money(x, currency);
    if !amount.is_finite()
        || amount <= 0.0
        || (amount * 100.0 - (amount * 100.0).round()).abs() > 1e-6
    {
        return Err("Enter an amount above 0 with at most two decimal places.".into());
    }
    if minor(amount) > w.available {
        return Err(format!(
            "You can withdraw up to {}.",
            cash(major(w.available))
        ));
    }
    let Some(to) = w.accounts.iter().find(|a| a.id == account) else {
        return Err("Choose one of your accounts.".into());
    };
    let least = rules::minimum_for(settings, &to.kind);
    if amount < least {
        return Err(format!("The minimum withdrawal is {}.", cash(least)));
    }
    if w.waiting >= OPEN {
        return Err(format!(
            "{OPEN} of your requests wait for a decision. Ask again after that."
        ));
    }
    Ok(to)
}

/// The withdrawal of a request, in its starting state. It takes the account as it was checked before.
fn withdrawal(to: &Known, email: &str, amount: f64, note: &str) -> Map<String, Value> {
    let a = &to.account;
    let asked = json!([{
        "at": rules::now_rfc3339(), "by": email, "action": "asked for from the wallet", "note": opt_text(note),
    }]);
    obj(json!({
        "payee": to.payee, "payeeEmail": email, "payeeType": to.kind, "amountRequested": amount, "status": "pending",
        "method": a.method, "accountHolder": opt_text(&a.holder), "accountNumber": opt_text(&a.number),
        "ifsc": opt_text(&a.ifsc), "upiId": opt_text(&a.upi), "accountVerified": to.verified, "log": asked.to_string(),
    }))
}

/// Takes a payee's request: one withdrawal for each event however often it arrives, never more than the wallet holds,
/// and the same answer again when the event comes again.
pub async fn take(records: &Records, sealer: &Sealer, ev: &Envelope) -> ApiResult<()> {
    let (org, v) = (ev.org_id.as_str(), &ev.data["values"]);
    let request = ev.data["id"].as_str().unwrap_or_default();
    let email = v["email"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let odd = org.is_empty() || request.is_empty() || request.len() > 100 || email.is_empty();
    if ev.source != ASKER || odd {
        tracing::warn!(org, source = %ev.source, "a request for a withdrawal nobody may make is dropped");
        return Ok(());
    }
    let amount = v["amount"].as_f64().unwrap_or(0.0);
    let account = v["accountId"].as_str().unwrap_or_default();
    let note: String = v["note"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(500)
        .collect();
    let source = format!("{SOURCE}{request}");
    hold(records, org, &format!("wallet:{email}"), async {
        let key = format!("{org}|{request}");
        if let Some(before) = done(records)
            .find_one(doc! { "_id": &key, "orgId": org })
            .await?
        {
            let why = word(&before, "reason").to_owned();
            return answer(records, org, request, &refused(&email, amount, why)).await;
        }
        if let Some(made) = records.find_by_source(org, "withdrawals", &source).await? {
            let kept = vault::number(&records.db, sealer, org, "withdrawals", &made.id).await?;
            let all = of_payee(records, org, "withdrawals", &email).await?;
            let known = accounts_of(records, sealer, org, &email, &all).await?;
            // The server stopped between the record and its sealed account number.
            if let Some(to) = known.iter().find(|a| kept.is_none() && a.id == account) {
                let number = to.account.number.as_str();
                vault::put(&records.db, sealer, org, "withdrawals", &made.id, number).await?;
            }
            return answer(records, org, request, &Said::of(&made)).await;
        }
        let w = wallet_of(records, sealer, org, &email).await?;
        let settings = settings_of(records, org).await?;
        match problem(&w, &settings, &records.currency(org), (amount, account)) {
            Ok(to) => {
                let values = withdrawal(to, &email, amount, &note);
                let by = Actor::person(&email);
                let made = bank::create_from(
                    records,
                    sealer,
                    (org, "withdrawals"),
                    values,
                    &by,
                    Some(source.clone()),
                )
                .await?;
                answer(records, org, request, &Said::of(&made)).await
            }
            Err(why) => {
                // A refusal stands: the same event must not make a withdrawal later, when there is more money.
                let row =
                    doc! { "_id": &key, "orgId": org, "reason": &why, "at": rules::now_rfc3339() };
                done(records).insert_one(row).await?;
                answer(records, org, request, &refused(&email, amount, why)).await
            }
        }
    })
    .await
}

fn refused(email: &str, amount: f64, why: String) -> Said {
    Said {
        status: "rejected".into(),
        reason: Some(why),
        email: email.to_owned(),
        amount,
        withdrawal: None,
        version: 0,
    }
}

// ---- Into the wallet ----

/// Do approved releases of this organization go to the wallet by themselves?
pub fn by_default(settings: &Map<String, Value>) -> bool {
    text(settings, "payoutsTo").as_deref() == Some("wallet")
}
