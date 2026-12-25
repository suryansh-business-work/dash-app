//! Payees: everyone money goes out to. Releases and withdrawals of one person stand together with what they asked for,
//! what is to be paid and what they got; a payee may have a payout day of their own, and a person checks the bank
//! account their money goes to. The record of a check holds the account's last four characters and nothing more.

use crate::accounts::name_match;
use crate::billing::{major, minor};
use crate::gateway;
use crate::history;
use crate::orders::word;
use crate::routes::{
    check, every, log_line, not_own, obj, one, one_error, opt_text, save, status_of, view,
};
use crate::rules::{self, flag, number, text};
use crate::wallets;
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

const CYCLES: &str = "_payee_cycles";
const CHECKS: &str = "_bank_checks";
/// Below this the two names are too far apart to call an account verified without saying why.
pub const CLOSE: u32 = 60;

const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Who a release or withdrawal pays: the email address, else the name, in small letters.
pub fn key_of(v: &Map<String, Value>) -> String {
    text(v, "payeeEmail")
        .or_else(|| text(v, "payee"))
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

pub fn kind_of(v: &Map<String, Value>) -> String {
    text(v, "payeeType")
        .or_else(|| text(v, "kind"))
        .unwrap_or_default()
}

// ---- Payout cycles ----

async fn cycles(records: &Records, org: &str) -> ApiResult<HashMap<String, Document>> {
    let coll: Collection<Document> = records.db.collection(CYCLES);
    let all: Vec<Document> = coll
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    Ok(all
        .into_iter()
        .map(|d| (word(&d, "payee").to_owned(), d))
        .collect())
}

/// The day a payee is paid next: by their own cycle, else by the one of their kind.
fn next_day(
    own: Option<&Document>,
    settings: &Map<String, Value>,
    kind: &str,
    today: &str,
) -> String {
    match own {
        Some(d) => rules::cycle_day(word(d, "cycle"), word(d, "day"), today),
        None => rules::payout_day(settings, kind, today),
    }
}

/// The day the money of a release or withdrawal approved today goes out.
pub async fn due_day(
    records: &Records,
    org: &str,
    settings: &Map<String, Value>,
    v: &Map<String, Value>,
) -> ApiResult<String> {
    let coll: Collection<Document> = records.db.collection(CYCLES);
    let own = coll
        .find_one(doc! { "_id": format!("{org}|{}", key_of(v)), "orgId": org })
        .await?;
    Ok(next_day(
        own.as_ref(),
        settings,
        &kind_of(v),
        &rules::today(),
    ))
}

/// A payee's cycle (`default` for that of their kind), its day of the week and the next day they are paid.
pub async fn cycle_told(
    records: &Records,
    org: &str,
    settings: &Map<String, Value>,
    payee: &str,
    kind: &str,
) -> ApiResult<(String, String, String)> {
    let coll: Collection<Document> = records.db.collection(CYCLES);
    let own = coll
        .find_one(doc! { "_id": format!("{org}|{payee}"), "orgId": org })
        .await?;
    let of = |k: &str| own.as_ref().map(|d| word(d, k).to_owned());
    Ok((
        of("cycle").unwrap_or_else(|| "default".into()),
        of("day").unwrap_or_default(),
        next_day(own.as_ref(), settings, kind, &rules::today()),
    ))
}

/// When one payee is paid.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Cycle {
    /// The payee's key, from the list of payees.
    pub payee: String,
    /// immediate, weekly, month-end, or default for the cycle of their kind.
    pub cycle: String,
    /// For weekly: mon, tue, wed, thu, fri, sat or sun.
    pub day: String,
    /// Why; it is kept in the change history.
    pub note: String,
}

pub async fn set_cycle(records: &Records, org: &str, by: &str, c: &Cycle) -> ApiResult<Value> {
    check(rules::required_note(&c.note, 500, "Say why."))?;
    if !matches!(
        c.cycle.as_str(),
        "immediate" | "weekly" | "month-end" | "default"
    ) {
        return Err(one_error("cycle", "Choose when payouts go out."));
    }
    if c.cycle == "weekly" && !DAYS.contains(&c.day.as_str()) {
        return Err(one_error("day", "Choose a day of the week."));
    }
    let payee = c.payee.trim().to_lowercase();
    let all = people(records, org).await?;
    let Some(p) = all.get(&payee) else {
        return Err(one_error(
            "payee",
            "Nobody by that name was ever paid or asked to be.",
        ));
    };
    let coll: Collection<Document> = records.db.collection(CYCLES);
    let id = format!("{org}|{payee}");
    let before = coll.find_one(doc! { "_id": &id, "orgId": org }).await?;
    let was = before.as_ref().map_or("default", |d| word(d, "cycle"));
    if c.cycle == "default" {
        coll.delete_one(doc! { "_id": &id, "orgId": org }).await?;
    } else {
        let day = if c.cycle == "weekly" { &c.day } else { "" };
        let set = doc! {
            "orgId": org, "payee": &payee, "cycle": &c.cycle, "day": day,
            "note": c.note.trim(), "by": by, "at": rules::now_rfc3339(),
        };
        coll.update_one(doc! { "_id": &id }, doc! { "$set": set })
            .upsert(true)
            .await?;
    }
    let change = json!({ "label": "Payout cycle", "from": was, "to": c.cycle });
    let title = format!("Payee: {}", p.name);
    history::note_why(records, org, by, &title, change, &c.note).await?;
    list(records, org, &rules::today()).await
}

// ---- The list ----

#[derive(Default)]
struct Payee {
    name: String,
    email: String,
    kind: String,
    asked: i64,
    to_pay: i64,
    paid: i64,
    /// What stands in their wallet and nobody asked for yet.
    wallet: i64,
    items: Vec<Value>,
    account: Option<RecordView>,
}

impl Payee {
    fn take(&mut self, module: &str, r: RecordView) {
        let v = &r.values;
        if self.name.is_empty() {
            self.name = text(v, "payee").unwrap_or_default();
            self.email = text(v, "payeeEmail").unwrap_or_default();
            self.kind = kind_of(v);
        }
        let asked = minor(number(v, "amountRequested"));
        let approved = minor(number(v, "approvedAmount"));
        let status = status_of(&r);
        self.wallet += wallets::moves(module, &r);
        let amount = match status.as_str() {
            wallets::IN_WALLET => approved,
            "pending" => {
                self.asked += asked;
                asked
            }
            "approved" | "partially-approved" | "processing" | "failed" => {
                self.to_pay += approved;
                approved
            }
            "paid" => {
                self.paid += approved;
                approved
            }
            _ => asked,
        };
        self.items.push(json!({
            "module": module, "id": r.id, "amount": major(amount), "status": status, "dueOn": v.get("dueOn"),
            "day": r.created_at.get(..10), "what": text(v, "requestTitle").or_else(|| text(v, "description")),
        }));
        if module == "withdrawals" && self.account.is_none() {
            self.account = Some(r);
        }
    }
}

/// Everyone with a release or a withdrawal, the latest first on each.
async fn people(records: &Records, org: &str) -> ApiResult<BTreeMap<String, Payee>> {
    let mut all: BTreeMap<String, Payee> = BTreeMap::new();
    for module in ["withdrawals", "payouts"] {
        let mut rows = every(records, org, module).await?;
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        for r in rows {
            all.entry(key_of(&r.values)).or_default().take(module, r);
        }
    }
    Ok(all)
}

fn account_of(r: &RecordView) -> Value {
    let v = &r.values;
    json!({
        "withdrawal": r.id, "holder": v.get("accountHolder"), "method": v.get("method"),
        "account": text(v, "upiId").or_else(|| text(v, "accountNumber")),
        "verified": flag(v, "accountVerified") == Some(true),
    })
}

/// `GET …/payees`: each payee with what they asked for, what is to be paid and what they got, their payout cycle and
/// the account of their last withdrawal.
pub async fn list(records: &Records, org: &str, today: &str) -> ApiResult<Value> {
    let settings = crate::routes::settings_of(records, org).await?;
    let own = cycles(records, org).await?;
    let all = people(records, org).await?;
    let sum = |pick: &dyn Fn(&Payee) -> i64| major(all.values().map(pick).sum());
    let totals = json!({
        "asked": sum(&|p| p.asked), "toPay": sum(&|p| p.to_pay), "paid": sum(&|p| p.paid),
        "wallet": sum(&|p| p.wallet.max(0)),
    });
    let mut rows: Vec<(i64, Value)> = all
        .iter()
        .map(|(key, p)| {
            let cycle = own.get(key);
            let balance = p.asked + p.to_pay + p.wallet.max(0);
            let row = json!({
                "key": key, "name": p.name, "email": p.email, "kind": p.kind, "asked": major(p.asked),
                "toPay": major(p.to_pay), "paid": major(p.paid), "wallet": major(p.wallet.max(0)), "balance": major(balance), "items": p.items,
                "account": p.account.as_ref().map(account_of),
                "cycle": cycle.map_or("default", |d| word(d, "cycle")),
                "day": cycle.map_or("", |d| word(d, "day")),
                "next": next_day(cycle, &settings, &p.kind, today),
            });
            (balance, row)
        })
        .collect();
    rows.sort_by_key(|(balance, _)| std::cmp::Reverse(*balance));
    let rows: Vec<Value> = rows.into_iter().map(|(_, r)| r).collect();
    Ok(json!({ "totals": totals, "rows": rows }))
}

// ---- Bank account checks ----

/// What a person found out about the account of a withdrawal.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountCheck {
    /// verified (the account is the payee's) or failed (it is not, or the bank does not know it).
    pub outcome: String,
    /// The name the bank holds for the account; needed for verified.
    pub registered_name: String,
    /// The bank's reference of the check, like a test transfer's.
    pub reference: String,
    /// What you found; needed for failed, and for verified when the names are far apart.
    pub note: String,
}

pub fn check_problem(c: &AccountCheck, score: u32) -> ApiResult<()> {
    let long = |s: &str, max: usize| s.chars().count() > max;
    if long(&c.registered_name, 200) || long(&c.reference, 200) || long(&c.note, 500) {
        return Err(one_error(
            "note",
            "At most 500 characters, and 200 for the name and the reference.",
        ));
    }
    match c.outcome.as_str() {
        "verified" if c.registered_name.trim().is_empty() => Err(one_error(
            "registeredName",
            "Enter the name the bank holds.",
        )),
        "verified" if score < CLOSE && c.note.trim().is_empty() => Err(one_error(
            "note",
            &format!("The names match only {score}%. Say why the account is still right."),
        )),
        "verified" => Ok(()),
        "failed" => check(rules::required_note(&c.note, 500, "Say what is wrong.")),
        _ => Err(one_error("outcome", "Choose verified or failed.")),
    }
}

/// Writes down the check of a withdrawal's account and marks the account verified or not.
pub async fn check_account(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    c: &AccountCheck,
) -> ApiResult<Value> {
    let current = one(records, org, "withdrawals", id).await?;
    let v = &current.values;
    let what = "verify your own account";
    not_own(records, org, by, &current, "payeeEmail", what).await?;
    let holder = text(v, "accountHolder")
        .or_else(|| text(v, "payee"))
        .unwrap_or_default();
    let score = name_match(&holder, &c.registered_name);
    check_problem(c, score)?;
    let verified = c.outcome == "verified";
    let action = if verified {
        "account verified"
    } else {
        "account check failed"
    };
    let set = obj(json!({
        "accountVerified": verified, "log": log_line(&current, by, action, &c.note),
    }));
    let saved = save(records, org, "withdrawals", &current, set, by).await?;
    let line = doc! {
        "_id": portal_engine::seal::token(16), "orgId": org, "withdrawal": id,
        "payee": text(v, "payee"), "holder": &holder, "registeredName": c.registered_name.trim(),
        "account": text(v, "upiId").or_else(|| text(v, "accountNumber")), "method": text(v, "method"),
        "outcome": &c.outcome, "match": i64::from(score), "reference": c.reference.trim(), "note": c.note.trim(),
        "by": by, "at": rules::now_rfc3339(),
    };
    let coll: Collection<Document> = records.db.collection(CHECKS);
    coll.insert_one(line).await?;
    Ok(json!({ "record": view(&saved), "match": score }))
}

/// What the last check of each of these withdrawals' accounts said: verified or failed.
pub async fn last_checks(
    records: &Records,
    org: &str,
    withdrawals: &[&str],
) -> ApiResult<HashMap<String, String>> {
    let coll: Collection<Document> = records.db.collection(CHECKS);
    let mine = doc! { "orgId": org, "withdrawal": { "$in": withdrawals } };
    let made: Vec<Document> = coll
        .find(mine)
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let said = |d: &Document| (word(d, "withdrawal").into(), word(d, "outcome").into());
    Ok(made.iter().map(said).collect())
}

/// `GET …/bank-checks`: the accounts money is to go to that nobody checked, and the checks made, the latest first.
pub async fn checks(records: &Records, org: &str) -> ApiResult<Value> {
    let open = ["pending", "approved", "partially-approved", "failed"];
    let waiting: Vec<Value> = every(records, org, "withdrawals")
        .await?
        .iter()
        .filter(|r| {
            open.contains(&status_of(r).as_str())
                && flag(&r.values, "accountVerified") != Some(true)
        })
        .map(|r| {
            let mut row = account_of(r);
            row["payee"] = r.values["payee"].clone();
            row["amount"] = r.values["amountRequested"].clone();
            row["day"] = json!(r.created_at.get(..10));
            row
        })
        .collect();
    let coll: Collection<Document> = records.db.collection(CHECKS);
    let made: Vec<Document> = coll
        .find(doc! { "orgId": org })
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    let checks: Vec<Value> = made
        .iter()
        .map(|d| {
            let t = |k: &str| opt_text(word(d, k));
            json!({
                "id": t("_id"), "withdrawal": t("withdrawal"), "payee": t("payee"), "holder": t("holder"),
                "registeredName": t("registeredName"), "account": t("account"), "method": t("method"),
                "outcome": t("outcome"), "match": d.get_i64("match").unwrap_or(0), "reference": t("reference"),
                "note": t("note"), "by": t("by"), "at": t("at"),
            })
        })
        .collect();
    let by_bank = gateway::rules_of(records, org).await?.payouts != "off";
    Ok(json!({ "waiting": waiting, "checks": checks, "byBank": by_bank }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payee_is_their_email_or_their_name() {
        let key = |j: Value| key_of(&obj(j));
        assert_eq!(
            key(json!({ "payee": "Asha", "payeeEmail": "Asha@X.co" })),
            "asha@x.co"
        );
        assert_eq!(key(json!({ "payee": " Asha Rao " })), "asha rao");
        assert_eq!(
            kind_of(&obj(json!({ "payeeType": "supplier" }))),
            "supplier"
        );
        assert_eq!(kind_of(&obj(json!({ "kind": "affiliate" }))), "affiliate");
    }

    #[test]
    fn far_names_need_a_reason() {
        let fine = |outcome: &str, name: &str, note: &str, score: u32| {
            let c = AccountCheck {
                outcome: outcome.into(),
                registered_name: name.into(),
                note: note.into(),
                ..AccountCheck::default()
            };
            check_problem(&c, score).is_ok()
        };
        let (long_note, long_name) = ("x".repeat(501), "x".repeat(201));
        assert!(fine("verified", "Asha Rao", "", 100));
        assert!(!fine("verified", "Someone", "", 10));
        assert!(fine("verified", "Someone", "Maiden name", 10));
        assert!(!fine("verified", "", "", 0));
        assert!(!fine("failed", "", "", 0));
        assert!(fine("failed", "", "Closed account", 0));
        assert!(!fine("maybe", "", "", 0));
        assert!(!fine("failed", "", &long_note, 0));
        assert!(!fine("verified", &long_name, "y", 0));
    }
}
