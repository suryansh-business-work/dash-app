//! What payees set up themselves in the Client portal: the account their money goes to, and when they are paid.
//!
//! An account comes with its number sealed (`PAYEE_TRANSIT_KEY`, in the Client portal and here only). It is opened
//! once, goes into the vault, and waits: nothing can be paid to it before an owner or admin checked it, the same way as
//! the account of a withdrawal. The payee gets an email at once, so a stranger who signs in as them is noticed.

use crate::accounts::{self, Account, name_match};
use crate::locks::hold;
use crate::notices::{self, Notice, letter};
use crate::orders::word;
use crate::payees::{self, AccountCheck};
use crate::routes::{opt_text, refuse, settings_of};
use crate::rules::{self, text};
use crate::wallets;
use crate::{history, invoices};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use portal_engine::seal::{Sealer, mask, token};
use portal_engine::{tenancy, vault};
use serde_json::{Value, json};

pub const ADDED: &str = "client.payout-accounts.created";
pub const CYCLE: &str = "client.payout-cycles.created";
pub const ANSWER: &str = "finance.payout-accounts.updated";
/// The environment variable with the key account numbers travel under (32 random bytes, base64).
pub const KEY_VAR: &str = "PAYEE_TRANSIT_KEY";
const ASKER: &str = "client";
const ACCOUNTS: &str = "_payee_accounts";
/// The vault's name for them.
const MODULE: &str = "payee-accounts";
/// Accounts of one payee that may wait for a check at the same time.
const OPEN: u64 = 3;

/// What a sealed number is bound to, so it opens for this one request alone.
pub fn transit_place(org: &str, request: &str) -> String {
    format!("{org}|payee-account|{request}")
}

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(ACCOUNTS)
}

fn s(d: &Document, key: &str) -> String {
    word(d, key).to_owned()
}

/// The words of an event, cut to a length.
fn said(v: &Value, key: &str, most: usize) -> String {
    let t = v[key].as_str().unwrap_or_default().trim();
    t.chars().take(most).collect()
}

/// The last characters of an account, for people.
fn shown_as(d: &Document) -> String {
    let upi = s(d, "upi");
    if upi.is_empty() {
        s(d, "number")
    } else {
        masked_upi(&upi)
    }
}

fn masked_upi(upi: &str) -> String {
    let (name, bank) = upi.split_once('@').unwrap_or((upi, ""));
    format!("{}@{bank}", mask(name))
}

fn view(d: &Document) -> Value {
    let mut v = json!({ "id": s(d, "_id"), "match": d.get_i64("match").unwrap_or(0) });
    for key in [
        "email",
        "holder",
        "method",
        "ifsc",
        "upi",
        "number",
        "status",
        "at",
        "registeredName",
        "reference",
        "note",
        "checkedBy",
        "checkedAt",
    ] {
        v[key] = opt_text(word(d, key));
    }
    v
}

async fn answer(records: &Records, org: &str, d: &Document) -> ApiResult<()> {
    let request = s(d, "request");
    let values = json!({
        "requestId": request, "email": s(d, "email"), "status": s(d, "status"), "reason": opt_text(word(d, "reason")),
        "accountId": s(d, "_id"), "account": shown_as(d),
    });
    let data = json!({ "id": request, "title": request, "values": values, "changed": ["status"] });
    let mut ev = Envelope::new(ANSWER, "finance", org, "finance@events", 0, data);
    ev.id = format!(
        "payout-account-{org}-{request}-{}-{}",
        s(d, "status"),
        s(d, "checkedAt")
    );
    wallets::send(records, &ev).await
}

/// The email a payee gets about an account of theirs.
async fn write(
    records: &Records,
    org: &str,
    record: String,
    to: &str,
    name: &str,
    (subject, note, account): (&str, &str, &str),
) -> ApiResult<()> {
    let desk = invoices::desk(records, org).await?;
    let lines = [format!("Account: {account}")];
    let n = Notice {
        event: "payee-account",
        record,
        to,
        subject: format!("{subject} at {}", desk.business()),
        body: letter(name, note, &lines, &desk),
        amount: None,
    };
    notices::queue(records, org, "finance@events", n, None).await?;
    Ok(())
}

/// Why an account that came is not taken, in words for the payee.
async fn problem(
    records: &Records,
    org: &str,
    email: &str,
    a: &Account,
    opened: bool,
) -> ApiResult<Option<String>> {
    if !opened {
        return Ok(Some(
            "The account could not be read safely. Ask us to add it for you.".into(),
        ));
    }
    if a.holder.is_empty() {
        return Ok(Some("Enter the name of the account holder.".into()));
    }
    if let Some(why) = accounts::problems(a).into_values().next() {
        return Ok(Some(why));
    }
    let mine = doc! { "orgId": org, "email": email, "status": "waiting" };
    if coll(records).count_documents(mine).await? >= OPEN {
        return Ok(Some(
            "Some of your accounts wait to be checked. Add another one after that.".into(),
        ));
    }
    Ok(None)
}

/// Takes an account a payee added: once for each event, however often it comes. A refusal stands too.
pub async fn take(
    records: &Records,
    sealer: &Sealer,
    transit: Option<&Sealer>,
    ev: &Envelope,
) -> ApiResult<()> {
    let (org, v) = (ev.org_id.as_str(), &ev.data["values"]);
    let request = said(&ev.data, "id", 101);
    let email = said(v, "email", 200).to_lowercase();
    if ev.source != ASKER
        || org.is_empty()
        || !(1..=100).contains(&request.len())
        || email.is_empty()
    {
        tracing::warn!(org, source = %ev.source, "an account nobody may add is dropped");
        return Ok(());
    }
    hold(records, org, &format!("payee-account:{email}"), async {
        let before = coll(records)
            .find_one(doc! { "orgId": org, "request": &request })
            .await?;
        if let Some(d) = before {
            return answer(records, org, &d).await;
        }
        let method = said(v, "method", 20);
        let sealed = v["accountSealed"].as_str().unwrap_or_default();
        let number = if method == "upi" {
            Some(String::new())
        } else {
            transit.and_then(|t| t.open_text(sealed, &transit_place(org, &request)).ok())
        };
        let holder = said(v, "holder", 200);
        let mut account = accounts::tidy(&Account {
            ifsc: said(v, "code", 40),
            upi: said(v, "upi", 200),
            number: number.clone().unwrap_or_default(),
            method,
            ..Account::default()
        });
        // A UPI ID is checked against a name too.
        account.holder = holder;
        let why = problem(records, org, &email, &account, number.is_some()).await?;
        let id = token(16);
        let masked = if account.number.is_empty() {
            String::new()
        } else {
            mask(&account.number)
        };
        let d = doc! {
            "_id": &id, "orgId": org, "request": &request, "email": &email, "holder": &account.holder,
            "method": &account.method, "ifsc": &account.ifsc, "upi": &account.upi, "number": masked,
            "status": if why.is_some() { "refused" } else { "waiting" }, "reason": why.clone().unwrap_or_default(),
            "at": rules::now_rfc3339(),
        };
        if why.is_none() && !account.number.is_empty() {
            vault::put(&records.db, sealer, org, MODULE, &id, &account.number).await?;
        }
        coll(records).insert_one(&d).await?;
        if why.is_none() {
            let words = (
                "A payout account was added",
                "This account was added for your payouts. We check it before any money goes there. If this was not you, tell us at once.",
                shown_as(&d),
            );
            write(records, org, format!("payee-accounts:{id}"), &email, &account.holder, (words.0, words.1, &words.2)).await?;
        }
        answer(records, org, &d).await
    })
    .await
}

/// The accounts of a payee that were checked and are right.
pub async fn verified(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    email: &str,
) -> ApiResult<Vec<(String, Account)>> {
    let mine = doc! { "orgId": org, "email": email, "status": "verified" };
    let rows: Vec<Document> = coll(records)
        .find(mine)
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let mut out = Vec::new();
    for d in rows {
        let id = s(&d, "_id");
        let number = vault::number(&records.db, sealer, org, MODULE, &id).await?;
        let account = Account {
            method: s(&d, "method"),
            holder: s(&d, "holder"),
            number: number.unwrap_or_default(),
            ifsc: s(&d, "ifsc"),
            upi: s(&d, "upi"),
        };
        out.push((id, account));
    }
    Ok(out)
}

/// The accounts payees added: those that wait for a check first, then the latest.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut rows: Vec<Document> = coll(records)
        .find(doc! { "orgId": org, "status": { "$ne": "refused" } })
        .sort(doc! { "at": -1 })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    rows.sort_by_key(|d| word(d, "status") != "waiting");
    let waiting = rows
        .iter()
        .filter(|d| word(d, "status") == "waiting")
        .count();
    Ok(json!({ "waiting": waiting, "accounts": rows.iter().map(view).collect::<Vec<_>>() }))
}

async fn find(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    coll(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("That account no longer exists."))
}

/// The full number, for an owner or admin; who looked is written down.
pub async fn reveal(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    by: &str,
    id: &str,
) -> ApiResult<Value> {
    find(records, org, id).await?;
    let number = vault::number(&records.db, sealer, org, MODULE, id)
        .await?
        .ok_or_else(|| ApiError::not_found("No bank account number is on file."))?;
    vault::revealed(&records.db, org, MODULE, id, by).await?;
    Ok(json!({ "accountNumber": number }))
}

/// Writes down what a person found out about an account. Only a verified one can be paid to; one that failed later is
/// not offered any more.
pub async fn check(
    records: &Records,
    sealer: &Sealer,
    org: &str,
    by: &str,
    id: &str,
    c: &AccountCheck,
) -> ApiResult<Value> {
    let d = find(records, org, id).await?;
    let (email, was) = (s(&d, "email"), s(&d, "status"));
    tenancy::not_your_own(&records.db, org, by, &email, "verify your own account").await?;
    if was == "refused" || was == c.outcome {
        return Err(refuse("This account has that answer already."));
    }
    let score = name_match(word(&d, "holder"), &c.registered_name);
    payees::check_problem(c, score)?;
    let reason = if c.outcome == "failed" {
        "The bank does not know this account under your name. Check it and add it again."
    } else {
        ""
    };
    let set = doc! {
        "status": &c.outcome, "registeredName": c.registered_name.trim(), "reference": c.reference.trim(),
        "note": c.note.trim(), "reason": reason, "match": i64::from(score), "checkedBy": by,
        "checkedAt": rules::now_rfc3339(),
    };
    let mine = doc! { "_id": id, "orgId": org, "status": &was };
    let done = coll(records).update_one(mine, doc! { "$set": set }).await?;
    if done.matched_count == 0 {
        return Err(refuse("Someone else checked this account a moment ago."));
    }
    let now = find(records, org, id).await?;
    let change = json!({ "label": shown_as(&now), "from": was, "to": c.outcome });
    history::note_as(
        records,
        org,
        by,
        &format!("Payout account of {email}"),
        vec![change],
    )
    .await?;
    answer(records, org, &now).await?;
    wallets::tell(records, sealer, org, &email).await?;
    Ok(json!({ "account": view(&now) }))
}

/// Warns a payee when a withdrawal goes to an account their money never went to before. It goes out even when other
/// emails to payees are switched off: it is about safety.
pub async fn warn_changed(records: &Records, sealer: &Sealer, ev: &Envelope) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let named = ["accountNumber", "ifsc", "upiId"];
    let changed = ev.data["changed"].as_array().into_iter().flatten();
    let moved = changed
        .filter_map(Value::as_str)
        .any(|k| named.contains(&k));
    if ev.kind != "finance.withdrawals.created"
        && !(ev.kind == "finance.withdrawals.updated" && moved)
    {
        return Ok(());
    }
    let id = ev.data["id"].as_str().unwrap_or_default();
    let Some(r) = records.get(org, "withdrawals", id).await? else {
        return Ok(());
    };
    let email = text(&r.values, "payeeEmail")
        .unwrap_or_default()
        .to_lowercase();
    if email.is_empty() {
        return Ok(());
    }
    let all = wallets::of_payee(records, org, "withdrawals", &email).await?;
    let earlier: Vec<&RecordView> = all
        .iter()
        .filter(|o| o.id != r.id && o.created_at <= r.created_at)
        .collect();
    let mine = crate::routes::account_of(&r);
    let full = |id: String| async move {
        vault::number(&records.db, sealer, org, "withdrawals", &id).await
    };
    let number = full(r.id.clone()).await?;
    for o in &earlier {
        let theirs = crate::routes::account_of(o);
        let same =
            (&theirs.number, &theirs.ifsc, &theirs.upi) == (&mine.number, &mine.ifsc, &mine.upi);
        // Two numbers may end the same way: the whole ones decide when both are here.
        if same
            && (number.is_none()
                || full(o.id.clone())
                    .await?
                    .is_none_or(|n| Some(&n) == number.as_ref()))
        {
            return Ok(());
        }
    }
    if earlier.is_empty() {
        return Ok(());
    }
    let account = if mine.upi.is_empty() {
        mine.number.clone()
    } else {
        masked_upi(&mine.upi)
    };
    let words = (
        "Your payout account changed",
        "A payout to you now goes to another account than before. If you did not ask for this, tell us at once, before the money leaves.",
        account.as_str(),
    );
    let name = text(&r.values, "payee").unwrap_or_default();
    write(
        records,
        org,
        format!("withdrawals:{id}:{account}"),
        &email,
        &name,
        words,
    )
    .await
}

/// Takes the payout cycle a payee chose. The same event again changes nothing, also when staff chose another since.
pub async fn take_cycle(records: &Records, sealer: &Sealer, ev: &Envelope) -> ApiResult<()> {
    let (org, v) = (ev.org_id.as_str(), &ev.data["values"]);
    let request = said(&ev.data, "id", 101);
    let email = said(v, "email", 200).to_lowercase();
    let cycle = payees::Cycle {
        payee: email.clone(),
        cycle: said(v, "cycle", 20),
        day: said(v, "day", 3),
        note: "The payee chose it themselves.".into(),
    };
    if ev.source != ASKER
        || org.is_empty()
        || !(1..=100).contains(&request.len())
        || email.is_empty()
    {
        tracing::warn!(org, source = %ev.source, "a payout cycle nobody may choose is dropped");
        return Ok(());
    }
    hold(records, org, &format!("wallet:{email}"), async {
        let key = doc! { "_id": format!("{org}|cycle|{request}"), "orgId": org };
        let done: Collection<Document> = records.db.collection("_wallet_requests");
        if done.find_one(key.clone()).await?.is_some() {
            return Ok(());
        }
        if let Err(e) = payees::set_cycle(records, org, &email, &cycle).await {
            tracing::warn!(org, error = %e.message, "a payee's payout cycle is not taken");
        }
        done.insert_one(key).await?;
        Ok(())
    })
    .await?;
    wallets::tell(records, sealer, org, &email).await
}

/// How a payee is paid now: their cycle, its day of the week and the next day, for their wallet.
pub async fn cycle_of(records: &Records, org: &str, email: &str, kind: &str) -> ApiResult<Value> {
    let settings = settings_of(records, org).await?;
    let (cycle, day, next) = payees::cycle_told(records, org, &settings, email, kind).await?;
    Ok(json!({ "cycle": cycle, "day": day, "nextPayout": next }))
}
