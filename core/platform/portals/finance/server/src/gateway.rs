//! Money that goes out through the connected gateway: refunds, releases, withdrawals, transfers and salaries, when the
//! organization switched that on (it is off at first, and money moves by hand). Integrations holds the keys and does
//! the sending; Finance asks with one `finance.payment-requests.created` event and hears what became of it.
//!
//! One record has one open request at a time (`_gateway_sends`), so a double click, a restart or the same event again
//! never pays twice. Amount and payee are read from the record when it is sent. No answer is not a "no": the record
//! stays processing and the same request, with the same number, is asked about again. An account number leaves only
//! sealed, with the key Finance and Integrations share ([`KEY_VAR`]).

use crate::accounts::{self, Account, name_match};
use crate::billing::{major, minor};
use crate::gateway_news::{self as news, to_units};
use crate::history;
use crate::intake::BY;
use crate::locks::{hold, is_duplicate};
use crate::notices;
use crate::orders::word;
use crate::pay_pages;
use crate::payees::{self, AccountCheck};
use crate::payments::{self, RefundStep};
use crate::routes::{check, log_line, obj, one, one_error, opt_text, refuse, save, status_of};
use crate::rules::{self, flag, number, text};
use crate::salaries;
use crate::steps::{self, Verified};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, Regex, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{RecordView, Records};
use portal_engine::seal::{Sealer, token};
use portal_engine::values::FieldErrors;
use portal_engine::{money::money, tenancy, vault};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The environment variable of the key accounts travel under to Integrations. Without it payouts go by hand.
pub const KEY_VAR: &str = "PAYOUT_TRANSIT_KEY";
pub const REQUESTS: &str = "finance.payment-requests.created";
pub const SOURCE: &str = "finance.payment-requests:";
const SENDS: &str = "_gateway_sends";
const SETTINGS: &str = "_gateway_settings";
const LOCK: &str = "gateway";
const MINUTE: i64 = 60_000;
/// After this a person may settle by hand what the gateway still says nothing about.
const PATIENCE: i64 = 7 * 24 * 60 * MINUTE;
/// How long sending by itself rests after something kept a request from leaving at all.
const REST: i64 = 6 * 60 * MINUTE;
/// What can go through the gateway.
const MODULES: [&str; 5] = ["refunds", "withdrawals", "payouts", "transfers", "salaries"];
/// One round sends at most this much of each kind.
const ROUND: usize = 50;
/// What Integrations says about money.
pub const EVENTS: [&str; 7] = [
    "integrations.checkouts.updated",
    "integrations.payments.updated",
    "integrations.refunds.updated",
    "integrations.payouts.updated",
    "integrations.account-checks.updated",
    "integrations.settlements.created",
    "integrations.payment-answers.created",
];

type Values = Map<String, Value>;

/// The keys of account numbers: Finance's own, and the one shared with Integrations.
#[derive(Clone)]
pub struct Keys {
    pub sealer: Sealer,
    pub transit: Option<Sealer>,
}

fn sends(records: &Records) -> Collection<Document> {
    records.db.collection(SENDS)
}

fn in_ms(ms: i64) -> DateTime {
    DateTime::from_millis(DateTime::now().timestamp_millis() + ms)
}

pub async fn ensure_indexes(records: &Records) -> ApiResult<()> {
    let one_open = IndexOptions::builder()
        .unique(true)
        .partial_filter_expression(doc! { "open": true })
        .build();
    let by = |keys: Document| IndexModel::builder().keys(keys).build();
    let once = IndexModel::builder()
        .keys(doc! { "orgId": 1, "module": 1, "record": 1, "kind": 1 })
        .options(one_open)
        .build();
    sends(records)
        .create_indexes([
            once,
            by(doc! { "askAt": 1 }),
            by(doc! { "orgId": 1, "at": -1 }),
            by(doc! { "orgId": 1, "record": 1, "at": -1 }),
        ])
        .await?;
    news::ensure_indexes(records).await
}

// ---- Settings ----

/// What goes through the gateway, and how much.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Rules {
    /// Refunds of payments that came through the gateway: off (by hand), ask (a person sends each) or auto.
    pub refunds: String,
    /// Releases, withdrawals, transfers and salaries: off (by hand), ask (a person sends each) or auto (what is
    /// approved goes out on its day).
    pub payouts: String,
    /// The most one payout may be.
    pub payout_limit: f64,
    /// The most all payouts of one day may be together.
    pub day_limit: f64,
    /// Write what the gateway keeps of each settlement into the expense ledger.
    pub book_fees: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            refunds: "off".into(),
            payouts: "off".into(),
            payout_limit: 0.0,
            day_limit: 0.0,
            book_fees: true,
        }
    }
}

impl Rules {
    fn problems(&self) -> FieldErrors {
        let mut e = FieldErrors::new();
        for (key, v) in [("refunds", &self.refunds), ("payouts", &self.payouts)] {
            if !matches!(v.as_str(), "off" | "ask" | "auto") {
                e.insert(key.into(), "Choose off, ask or auto.".into());
            }
        }
        let on = self.payouts != "off";
        for (key, v) in [
            ("payoutLimit", self.payout_limit),
            ("dayLimit", self.day_limit),
        ] {
            if !(0.0..=1e10).contains(&v) || (on && v == 0.0) {
                e.insert(key.into(), "Enter an amount greater than 0.".into());
            }
        }
        if e.is_empty() && self.day_limit < self.payout_limit {
            e.insert(
                "dayLimit".into(),
                "Not less than the limit of one payout.".into(),
            );
        }
        e
    }
}

async fn kept(records: &Records, org: &str) -> ApiResult<Document> {
    let coll: Collection<Document> = records.db.collection(SETTINGS);
    Ok(coll
        .find_one(doc! { "_id": org })
        .await?
        .unwrap_or_default())
}

async fn keep(records: &Records, org: &str, change: Document) -> ApiResult<()> {
    let coll: Collection<Document> = records.db.collection(SETTINGS);
    coll.update_one(doc! { "_id": org }, change)
        .upsert(true)
        .await?;
    Ok(())
}

fn rules_in(d: &Document) -> Rules {
    serde_json::from_str(word(d, "rules")).unwrap_or_default()
}

pub async fn rules_of(records: &Records, org: &str) -> ApiResult<Rules> {
    Ok(rules_in(&kept(records, org).await?))
}

/// What went out today, and what may still: payouts that did not come back.
async fn sent_today(records: &Records, org: &str) -> ApiResult<(usize, i64)> {
    let today = doc! {
        "orgId": org, "kind": "payout", "day": rules::today(), "status": { "$nin": ["failed", "unsent"] },
    };
    let rows: Vec<Document> = sends(records).find(today).await?.try_collect().await?;
    let sum = rows.iter().map(|d| d.get_i64("amount").unwrap_or(0)).sum();
    Ok((rows.len(), sum))
}

/// The settings with how sending goes. What was sent, with its amounts, only for owners and admins (`money`).
pub async fn page(records: &Records, org: &str, keyed: bool, money: bool) -> ApiResult<Value> {
    let d = kept(records, org).await?;
    let mut out = json!({
        "settings": rules_in(&d), "keyed": keyed, "problem": opt_text(word(&d, "problem")),
        "problemAt": opt_text(word(&d, "problemDay")),
        "heard": news::any(records, org).await?, "today": null, "recent": [], "skipped": [],
    });
    if !money {
        return Ok(out);
    }
    let (count, sum) = sent_today(records, org).await?;
    out["today"] = json!({ "count": count, "total": major(sum) });
    out["skipped"] = serde_json::from_str(word(&d, "skipped")).unwrap_or(json!([]));
    let rows: Vec<Document> = sends(records)
        .find(doc! { "orgId": org, "kind": { "$ne": "status" } })
        .sort(doc! { "at": -1 })
        .limit(30)
        .await?
        .try_collect()
        .await?;
    out["recent"] = rows
        .iter()
        .map(|d| {
            json!({
                "id": word(d, "_id"), "kind": word(d, "kind"), "module": word(d, "module"), "record": word(d, "record"),
                "who": word(d, "who"), "amount": major(d.get_i64("amount").unwrap_or(0)), "at": word(d, "at"),
                "by": word(d, "by"), "status": word(d, "status"), "error": opt_text(word(d, "error")),
                "reference": opt_text(word(d, "reference")),
            })
        })
        .collect();
    Ok(out)
}

/// Changes what goes through the gateway; the change history keeps it.
pub async fn set(
    records: &Records,
    keys: &Keys,
    org: &str,
    by: &str,
    r: &Rules,
) -> ApiResult<Value> {
    let mut problems = r.problems();
    if r.payouts != "off" && keys.transit.is_none() {
        problems.insert(
            "payouts".into(),
            "This server has no key to send bank accounts with, so payouts go by hand.".into(),
        );
    }
    check(problems)?;
    let was = json!(rules_of(records, org).await?);
    let now = json!(r);
    let changes: Vec<Value> = [
        ("refunds", "Refunds"),
        ("payouts", "Payouts"),
        ("payoutLimit", "One payout up to"),
        ("dayLimit", "All payouts of a day up to"),
        ("bookFees", "Fees go into the ledger"),
    ]
    .iter()
    .filter(|(k, _)| was[*k] != now[*k])
    .map(|(k, label)| json!({ "label": label, "from": was[*k], "to": now[*k] }))
    .collect();
    let change = doc! {
        "$set": { "rules": now.to_string(), "refunds": &r.refunds, "payouts": &r.payouts },
        "$unset": { "problem": "", "problemAt": "", "problemDay": "", "skipped": "" },
    };
    keep(records, org, change).await?;
    if !changes.is_empty() {
        history::note_as(records, org, by, "Payment gateway", changes).await?;
    }
    page(records, org, keys.transit.is_some(), true).await
}

/// Something kept a request from leaving. People see it at the settings, and sending by itself rests.
async fn trouble(records: &Records, org: &str, why: &str) -> ApiResult<()> {
    let set = doc! { "$set": { "problem": why, "problemAt": DateTime::now(), "problemDay": rules::now_rfc3339() } };
    keep(records, org, set).await
}

// ---- What is to be sent ----

/// One record's money, as the record says it right now.
struct Due {
    kind: &'static str,
    /// In hundredths, like everything Finance adds up.
    amount: i64,
    purpose: &'static str,
    who: String,
    /// Everyone who gets this money: none of them may send it.
    payees: Vec<String>,
    /// Who let it go out; asked when it is sent by itself.
    approver: String,
    /// The gateway's payment, for a refund.
    payment: String,
    /// The record that holds the bank account, for a payout.
    account: Option<(&'static str, RecordView)>,
}

impl Due {
    fn payout(amount: f64, who: Option<String>, email: Option<String>) -> Self {
        Self {
            kind: "payout",
            amount: minor(amount),
            purpose: "payout",
            who: who.unwrap_or_default(),
            payees: email.into_iter().collect(),
            approver: String::new(),
            payment: String::new(),
            account: None,
        }
    }
}

fn verified(r: &RecordView) -> bool {
    flag(&r.values, "accountVerified") == Some(true)
}

/// The latest records of a module that match, at most `most`.
async fn latest(
    records: &Records,
    org: &str,
    module: &str,
    more: Document,
    most: i64,
) -> ApiResult<Vec<RecordView>> {
    let mut mine = doc! { "orgId": org, "deletedAt": Bson::Null };
    mine.extend(more);
    let coll = records.coll(module);
    let found = coll
        .find(mine)
        .sort(doc! { "createdAt": -1, "_id": 1 })
        .limit(most);
    let found: Vec<Document> = found.await?.try_collect().await?;
    Ok(found.iter().map(RecordView::from_doc).collect())
}

/// The checked account of a person, from their last withdrawal that has one.
async fn account_of_person(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<(&'static str, RecordView)> {
    let exact = Regex {
        pattern: format!("^{}$", regex::escape(email)),
        options: "i".into(),
    };
    let mine = doc! { "values.accountVerified": true, "values.payeeEmail": exact };
    let found = latest(records, org, "withdrawals", mine, 1).await?.pop();
    let found = found.filter(|_| !email.is_empty());
    found.map(|r| ("withdrawals", r)).ok_or_else(|| {
        refuse("Finance knows no checked bank account of this person. Pay this one by hand.")
    })
}

async fn withdrawal(r: &RecordView, auto: bool) -> ApiResult<Due> {
    let v = &r.values;
    let known = !auto && flag(v, "acknowledgedUnverified") == Some(true);
    if !verified(r) && !known {
        return Err(refuse("Nobody checked this bank account yet."));
    }
    Ok(Due {
        approver: text(v, "decidedBy").unwrap_or_default(),
        account: Some(("withdrawals", r.clone())),
        ..Due::payout(
            number(v, "approvedAmount"),
            text(v, "payee"),
            text(v, "payeeEmail"),
        )
    })
}

async fn release(records: &Records, org: &str, r: &RecordView) -> ApiResult<Due> {
    let v = &r.values;
    let email = text(v, "payeeEmail");
    Ok(Due {
        approver: text(v, "reviewedBy").unwrap_or_default(),
        account: Some(account_of_person(records, org, email.as_deref().unwrap_or_default()).await?),
        ..Due::payout(number(v, "approvedAmount"), text(v, "payee"), email)
    })
}

async fn transfer(records: &Records, org: &str, r: &RecordView, auto: bool) -> ApiResult<Due> {
    let v = &r.values;
    if auto && flag(v, "customAccount") == Some(true) {
        return Err(refuse(
            "Its account was typed in, so a person has to send it.",
        ));
    }
    let mut due = Due::payout(
        number(v, "amount"),
        text(v, "recipient"),
        text(v, "recipientEmail"),
    );
    // Whose account is it really? The name on a transfer is only what somebody typed.
    let mut same = Document::new();
    for key in ["accountNumber", "ifsc", "upiId"] {
        let mine = text(v, key).map_or(Bson::Null, Bson::String);
        same.insert(format!("values.{key}"), mine);
    }
    let same = latest(records, org, "withdrawals", same, 50).await?;
    due.payees
        .extend(same.iter().filter_map(|w| text(&w.values, "payeeEmail")));
    due.purpose = match text(v, "category").as_deref() {
        Some("salary") => "salary",
        Some("refund") => "refund",
        _ => "payout",
    };
    due.approver = text(v, "initiatedBy").unwrap_or_default();
    due.account = Some(("transfers", r.clone()));
    Ok(due)
}

async fn salary(records: &Records, org: &str, r: &RecordView) -> ApiResult<Due> {
    let (run, net) = salaries::to_pay(records, org, r).await?;
    let email = text(&r.values, "employeeEmail");
    Ok(Due {
        purpose: "salary",
        approver: text(&run.values, "releasedBy").unwrap_or_default(),
        account: Some(account_of_person(records, org, email.as_deref().unwrap_or_default()).await?),
        ..Due::payout(major(net), text(&r.values, "employee"), email)
    })
}

async fn refund(records: &Records, org: &str, r: &RecordView) -> ApiResult<Due> {
    let v = &r.values;
    if text(v, "mode").is_some_and(|m| m != "to-source") {
        return Err(refuse(
            "Only a refund to where the money came from goes through the gateway.",
        ));
    }
    let payment = match text(v, "payment") {
        Some(p) => records.get(org, "payments", &p).await?,
        None => None,
    };
    let id = payment.and_then(|p| text(&p.values, "gatewayPaymentId"));
    Ok(Due {
        kind: "refund",
        payment: id.ok_or_else(|| {
            refuse("The gateway's id of this payment is not known, so it is refunded by hand.")
        })?,
        approver: text(v, "initiatedBy").unwrap_or_default(),
        ..Due::payout(
            number(v, "amount"),
            text(v, "customer"),
            text(v, "customerEmail"),
        )
    })
}

/// The statuses a record of each kind is sent in by itself; a failed one only by a person.
fn payable(module: &str) -> &'static [&'static str] {
    match module {
        "withdrawals" => &["approved", "partially-approved"],
        "payouts" => &["approved"],
        "transfers" => &["queued"],
        "salaries" => &["waiting"],
        "refunds" => &["requested"],
        _ => &[],
    }
}

fn sendable(module: &str, status: &str, auto: bool) -> bool {
    payable(module).contains(&status) || (!auto && status == "failed")
}

async fn due_of(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
    auto: bool,
) -> ApiResult<Due> {
    let status = status_of(r);
    if !sendable(module, &status, auto) {
        return Err(refuse(format!("This is {status}, so it is not sent.")));
    }
    let due = match module {
        "withdrawals" => withdrawal(r, auto).await?,
        "payouts" => release(records, org, r).await?,
        "transfers" => transfer(records, org, r, auto).await?,
        "salaries" => salary(records, org, r).await?,
        _ => refund(records, org, r).await?,
    };
    if due.amount <= 0 {
        return Err(refuse("There is nothing to pay on this."));
    }
    Ok(due)
}

/// Is the gateway switched on for this, and does the amount stay within the limits?
async fn allowed(records: &Records, org: &str, by: &str, due: &Due, auto: bool) -> ApiResult<()> {
    let rules = rules_of(records, org).await?;
    let mode = if due.kind == "refund" {
        &rules.refunds
    } else {
        &rules.payouts
    };
    if mode == "off" || (auto && mode != "auto") {
        return Err(refuse(
            "Sending through the gateway is switched off. Switch it on in Settings, or do it by hand.",
        ));
    }
    let asks = if auto { due.approver.as_str() } else { by };
    for payee in &due.payees {
        let what = "send money to yourself";
        tenancy::not_your_own(&records.db, org, asks, payee, what).await?;
    }
    if due.kind == "refund" {
        return Ok(());
    }
    let cash = |x: f64| money(x, &records.currency(org));
    if due.amount > minor(rules.payout_limit) {
        return Err(refuse(format!(
            "One payout may be up to {}. Pay this one by hand, or raise the limit in Settings.",
            cash(rules.payout_limit)
        )));
    }
    let (_, sent) = sent_today(records, org).await?;
    if sent + due.amount > minor(rules.day_limit) {
        return Err(refuse(format!(
            "Payouts of one day may be up to {}, and {} went out today. Send it tomorrow, or raise the limit in Settings.",
            cash(rules.day_limit),
            cash(major(sent))
        )));
    }
    Ok(())
}

/// The bank account, sealed for Integrations and for this one request, and its last four characters.
async fn sealed(
    records: &Records,
    keys: &Keys,
    org: &str,
    request: &str,
    (module, r): &(&'static str, RecordView),
    who: &str,
) -> ApiResult<(String, String)> {
    let transit = keys.transit.as_ref().ok_or_else(|| {
        refuse("This server has no key to send bank accounts with, so payouts go by hand.")
    })?;
    let v = &r.values;
    let get = |k: &str| text(v, k).unwrap_or_default();
    let mut a = Account {
        method: get("method"),
        holder: get("accountHolder"),
        number: String::new(),
        ifsc: get("ifsc"),
        upi: get("upiId"),
    };
    if a.method != "upi" {
        a.number = vault::number(&records.db, &keys.sealer, org, module, &r.id)
            .await?
            .unwrap_or_default();
    }
    if !accounts::problems(&a).is_empty() {
        return Err(refuse(
            "The bank account is not complete, so it cannot be paid through the gateway.",
        ));
    }
    let all = if a.upi.is_empty() { &a.number } else { &a.upi };
    let last4 = all
        .chars()
        .skip(all.chars().count().saturating_sub(4))
        .collect();
    let email = text(v, "payeeEmail").or_else(|| text(v, "recipientEmail"));
    let plain = json!({
        "method": a.method, "holder": a.holder, "number": a.number, "code": a.ifsc, "upi": a.upi,
        "name": who, "email": email.unwrap_or_default(),
    });
    let text = transit
        .seal_text(&plain.to_string(), &format!("{org}|payout|{request}"))
        .map_err(|e| ApiError::internal(&e))?;
    Ok((text, last4))
}

// ---- Sending ----

/// Puts a request on its way. Integrations sends each number once, so the same one again is only a question.
async fn queue(records: &Records, d: &Document) -> ApiResult<()> {
    let id = word(d, "_id");
    let tries = d.get_i64("tries").unwrap_or(0);
    let values: Value = serde_json::from_str(word(d, "values")).unwrap_or_default();
    let mut ev = Envelope::new(
        REQUESTS,
        "finance",
        word(d, "orgId"),
        word(d, "by"),
        0,
        json!({ "id": id, "title": id, "changed": [], "values": values }),
    );
    ev.id = format!("pay-{id}-{tries}");
    let outbox = records.db.collection::<Document>(OUTBOX);
    match outbox.insert_one(ev.outbox_doc()).await {
        Err(e) if !is_duplicate(&e) => return Err(e.into()),
        _ => records.outbox_ready.notify_one(),
    }
    let set = doc! { "$set": { "queued": true, "askAt": in_ms(10 * MINUTE) }, "$inc": { "tries": 1_i64 } };
    sends(records).update_one(doc! { "_id": id }, set).await?;
    Ok(())
}

/// A request as it is kept, open until it ended.
fn request(
    records: &Records,
    (org, by): (&str, &str),
    id: &str,
    (kind, module, record): (&str, &str, &str),
    more: Value,
) -> Document {
    let mut values = json!({ "status": "queued", "kind": kind, "requestId": id, "reference": id });
    if let (Some(v), Value::Object(more)) = (values.as_object_mut(), more) {
        v.extend(more);
    }
    doc! {
        "_id": id, "orgId": org, "kind": kind, "module": module, "record": record, "by": by,
        "currency": records.currency(org), "at": rules::now_rfc3339(), "day": rules::today(), "status": "processing",
        "open": true, "queued": false, "tries": 0_i64, "askAt": in_ms(2 * MINUTE), "values": values.to_string(),
    }
}

async fn open(records: &Records, d: &Document) -> ApiResult<bool> {
    match sends(records).insert_one(d).await {
        Ok(_) => Ok(true),
        Err(e) if is_duplicate(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// The field each module writes a problem into.
fn error_field(module: &str) -> &'static str {
    match module {
        "withdrawals" | "transfers" => "failureReason",
        "payouts" => "notes",
        _ => "error",
    }
}

/// Sends one record's money. `auto`: nobody pressed a button; whoever approved it let it go out.
async fn send(
    records: &Records,
    keys: &Keys,
    org: &str,
    (by, auto): (&str, bool),
    module: &str,
    id: &str,
) -> ApiResult<()> {
    hold(records, org, LOCK, async {
        let r = one(records, org, module, id).await?;
        let due = due_of(records, org, module, &r, auto).await?;
        allowed(records, org, by, &due, auto).await?;
        let request_id = token(24);
        let currency = records.currency(org);
        let mut more = json!({
            "amount": to_units(major(due.amount), &currency), "currency": currency, "purpose": due.purpose,
        });
        if let Some(a) = &due.account {
            let (account, last4) = sealed(records, keys, org, &request_id, a, &due.who).await?;
            // Other portals that listen do not get to read whom or where.
            more["secret"] = json!(true);
            more["account"] = json!(account);
            more["last4"] = json!(last4);
        } else {
            more["paymentId"] = json!(due.payment);
            more["reference"] = json!(text(&r.values, "reference"));
        }
        let attempts = number(&r.values, "attempts");
        let mut d = request(records, (org, by), &request_id, (due.kind, module, id), more);
        d.extend(doc! { "amount": due.amount, "who": &due.who, "before": status_of(&r), "attempts": attempts });
        if !open(records, &d).await? {
            return Err(refuse(
                "This was sent already. Its answer comes by itself.",
            ));
        }
        let note = if auto { "by itself" } else { "" };
        let mut set = obj(json!({
            "status": "processing", "attempts": attempts + 1.0,
            "log": log_line(&r, by, "sent to the gateway", note),
        }));
        set.insert(error_field(module).into(), Value::Null);
        if let Err(e) = save(records, org, module, &r, set, by).await {
            // Somebody changed it in this very moment. Nothing left yet.
            sends(records).delete_one(doc! { "_id": &request_id }).await?;
            return Err(e);
        }
        queue(records, &d).await
    })
    .await
}

/// What to send through the gateway.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ToSend {
    /// refunds, payouts, withdrawals, transfers or salaries.
    pub module: String,
    /// The records' ids, at most 200.
    pub ids: Vec<String>,
}

pub async fn send_all(
    records: &Records,
    keys: &Keys,
    org: &str,
    by: &str,
    s: &ToSend,
) -> ApiResult<Value> {
    if !MODULES.contains(&s.module.as_str()) {
        return Err(one_error("module", "Choose what to send."));
    }
    if s.ids.is_empty() || s.ids.len() > 200 {
        return Err(one_error("ids", "Choose between 1 and 200."));
    }
    let mut skipped = Vec::new();
    for id in &s.ids {
        match send(records, keys, org, (by, false), &s.module, id).await {
            Ok(()) => {}
            Err(e) if s.ids.len() == 1 => return Err(e),
            Err(e) => skipped.push(json!({ "id": id, "why": e.message })),
        }
    }
    Ok(json!({ "sent": s.ids.len() - skipped.len(), "skipped": skipped }))
}

/// Refuses to settle by hand what the gateway has in hand. After a week without an end a person may.
pub async fn free(records: &Records, org: &str, by: &str, module: &str, id: &str) -> ApiResult<()> {
    if by == BY {
        return Ok(());
    }
    let mine = doc! {
        "orgId": org, "module": module, "record": id, "open": true, "kind": { "$in": ["refund", "payout"] },
    };
    let Some(d) = sends(records).find_one(mine).await? else {
        return Ok(());
    };
    if age(&d) < PATIENCE {
        return Err(refuse(
            "This was sent through the gateway and has no end yet. The answer comes by itself.",
        ));
    }
    close(records, &d, doc! { "status": "by-hand" }).await
}

fn age(d: &Document) -> i64 {
    let at = DateTime::parse_rfc3339_str(word(d, "at")).map_or(0, DateTime::timestamp_millis);
    DateTime::now().timestamp_millis() - at
}

async fn close(records: &Records, d: &Document, set: Document) -> ApiResult<()> {
    let change = doc! { "$set": set, "$unset": { "open": "", "askAt": "" } };
    sends(records)
        .update_one(doc! { "_id": word(d, "_id") }, change)
        .await?;
    Ok(())
}

// ---- Questions ----

/// What to ask the gateway about.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Question {
    /// payments, or failed-payments for a customer's case.
    pub module: String,
    pub id: String,
}

/// Asks the gateway what a payment is now. The answer comes as an event and moves the payment (or the case) on.
pub async fn ask(records: &Records, org: &str, by: &str, q: &Question) -> ApiResult<Value> {
    let r = match q.module.as_str() {
        "payments" | "failed-payments" => one(records, org, &q.module, &q.id).await?,
        _ => return Err(one_error("module", "Choose a payment or a case.")),
    };
    let id = match (q.module.as_str(), text(&r.values, "payment")) {
        ("payments", _) => text(&r.values, "gatewayPaymentId"),
        (_, Some(p)) => records
            .get(org, "payments", &p)
            .await?
            .and_then(|p| text(&p.values, "gatewayPaymentId")),
        _ => None,
    };
    let Some(id) = id else {
        return Err(refuse(
            "The gateway's id of this payment is not known, so it cannot be asked.",
        ));
    };
    let more = json!({ "paymentId": id });
    let about = ("status", q.module.as_str(), q.id.as_str());
    let d = request(records, (org, by), &token(24), about, more);
    if open(records, &d).await? {
        queue(records, &d).await?;
    }
    Ok(json!({ "asked": true }))
}

/// Asks the bank whose account a withdrawal goes to. It costs a fee, and the answer comes as an event.
pub async fn check_account(
    records: &Records,
    keys: &Keys,
    org: &str,
    by: &str,
    id: &str,
) -> ApiResult<Value> {
    let r = one(records, org, "withdrawals", id).await?;
    if rules_of(records, org).await?.payouts == "off" {
        return Err(refuse(
            "Payouts through the gateway are switched off, so the account is checked by hand.",
        ));
    }
    let payee = text(&r.values, "payeeEmail").unwrap_or_default();
    tenancy::not_your_own(&records.db, org, by, &payee, "verify your own account").await?;
    let request_id = token(24);
    let who = text(&r.values, "payee").unwrap_or_default();
    let from = ("withdrawals", r.clone());
    let (account, last4) = sealed(records, keys, org, &request_id, &from, &who).await?;
    let more = json!({ "secret": true, "account": account, "last4": last4 });
    let about = ("account-check", "withdrawals", id);
    let mut d = request(records, (org, by), &request_id, about, more);
    d.insert("who", who);
    if open(records, &d).await? {
        queue(records, &d).await?;
    }
    Ok(json!({ "asked": true }))
}

// ---- Answers ----

/// Takes in what Integrations says about money.
pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(v) = ev.data["values"].as_object() else {
        return Ok(());
    };
    let org = ev.org_id.as_str();
    let source = ev.data["source"].as_str();
    if ev.kind == pay_pages::HEARD {
        return pay_pages::heard(records, ev, v).await;
    }
    let mine = match source.and_then(|s| s.strip_prefix(SOURCE)) {
        Some(id) => {
            let mine = doc! { "_id": id, "orgId": org };
            sends(records).find_one(mine).await?
        }
        None => None,
    };
    match (ev.kind.as_str(), mine) {
        ("integrations.payments.updated", _) => news::payment(records, org, v).await,
        ("integrations.settlements.created", _) => {
            let book = rules_of(records, org).await?.book_fees;
            news::settlement(records, org, v, book).await
        }
        ("integrations.payment-answers.created", Some(d)) => answered(records, org, &d, v).await,
        ("integrations.account-checks.updated", Some(d)) => checked(records, org, &d, v).await,
        ("integrations.refunds.updated", None) if source.is_none() => {
            news::refund(records, org, v).await
        }
        ("integrations.refunds.updated" | "integrations.payouts.updated", Some(d)) => {
            outcome(records, org, &d, v).await
        }
        _ => Ok(()),
    }
}

async fn answered(records: &Records, org: &str, d: &Document, v: &Values) -> ApiResult<()> {
    let payment = v.get("payment").and_then(Value::as_object);
    let said = payment.and_then(|p| text(p, "status"));
    if text(v, "status").as_deref() == Some("failed") {
        let why = text(v, "error").unwrap_or_default();
        return close(records, d, doc! { "status": "failed", "error": why }).await;
    }
    if let Some(p) = payment.filter(|_| said.as_deref() != Some("pending")) {
        news::payment(records, org, p).await?;
    }
    let found = match said.as_deref() {
        Some("captured") => Some("captured"),
        Some("failed") | None => Some("not-captured"),
        _ => None,
    };
    if let (Some(verification), "failed-payments") = (found, word(d, "module")) {
        let case = records
            .get(org, "failed-payments", word(d, "record"))
            .await?;
        let waits = case.is_some_and(|c| status_of(&c) == "open" && c.deleted_at.is_none());
        if waits {
            let note = match &said {
                Some(s) => format!("The gateway says: {s}."),
                None => "The gateway does not know this payment.".into(),
            };
            let verification = verification.to_owned();
            let r = Verified { verification, note };
            steps::verify(records, org, BY, word(d, "record"), &r).await?;
        }
    }
    let said = said.unwrap_or_else(|| "unknown".into());
    close(records, d, doc! { "status": "answered", "said": said }).await
}

/// How far a request is; a later word never takes it back.
fn rank(status: &str) -> i32 {
    match status {
        "failed" | "unsent" | "by-hand" => 1,
        "paid" | "refunded" | "verified" => 2,
        "reversed" => 3,
        _ => 0,
    }
}

/// The word of the gateway about a request, when it ends it; what it says on the way is only kept.
async fn final_word(
    records: &Records,
    org: &str,
    d: &Document,
    v: &Values,
) -> ApiResult<Option<(String, String, Document)>> {
    let mut status = text(v, "status").unwrap_or_default();
    let why = text(v, "error").unwrap_or_default();
    let get = |k: &str| text(v, k);
    let id = get("providerPayoutId")
        .or_else(|| get("providerRefundId"))
        .or_else(|| get("providerCheckId"));
    let bank = get("bankReference").or_else(|| id.clone());
    let set = doc! { "error": &why, "providerId": id.unwrap_or_default(), "reference": bank.unwrap_or_default() };
    if status == "failed" && v.get("sent") == Some(&json!(false)) {
        status = "unsent".into();
        trouble(records, org, &why).await?;
    }
    if rank(&status) == 0 {
        let mut set = set;
        set.insert("askAt", in_ms(24 * 60 * MINUTE));
        let open = doc! { "_id": word(d, "_id"), "open": true };
        sends(records)
            .update_one(open, doc! { "$set": set })
            .await?;
        return Ok(None);
    }
    if status != "unsent" {
        keep(
            records,
            org,
            doc! { "$unset": { "problem": "", "problemAt": "", "problemDay": "" } },
        )
        .await?;
    }
    if rank(&status) <= rank(word(d, "status")) && word(d, "status") != "by-hand" {
        return Ok(None);
    }
    Ok(Some((status, why, set)))
}

async fn checked(records: &Records, org: &str, d: &Document, v: &Values) -> ApiResult<()> {
    let Some((status, why, mut set)) = final_word(records, org, d, v).await? else {
        return Ok(());
    };
    let record = records.get(org, "withdrawals", word(d, "record")).await?;
    let there = record.filter(|r| r.deleted_at.is_none() && status != "unsent");
    if let Some(r) = there {
        let holder = text(&r.values, "accountHolder").or_else(|| text(&r.values, "payee"));
        let name = text(v, "registeredName").unwrap_or_default();
        let score = name_match(&holder.unwrap_or_default(), &name);
        let same = status == "verified" && score >= payees::CLOSE;
        let note = match (same, status.as_str()) {
            (true, _) => "Checked with the bank.".into(),
            (_, "verified") => {
                format!("The names match only {score}%. Look at it and decide yourself.")
            }
            _ if why.is_empty() => "The bank does not know this account.".into(),
            _ => why,
        };
        let c = AccountCheck {
            outcome: if same { "verified" } else { "failed" }.into(),
            registered_name: name,
            reference: word(&set, "providerId").to_owned(),
            note,
        };
        payees::check_account(records, org, BY, &r.id, &c).await?;
    }
    set.insert("status", status);
    close(records, d, set).await
}

/// What a record's fields say once its money has an end.
fn ended(r: &RecordView, module: &str, status: &str, why: &str, reference: &str) -> Values {
    let now = rules::now_rfc3339();
    let paid = status == "paid";
    let to = if module == "transfers" || paid {
        status
    } else {
        "failed"
    };
    let mut set = obj(json!({
        "status": to, "paidAt": if paid { json!(now) } else { Value::Null },
        "log": log_line(r, BY, status, if paid { reference } else { why }),
    }));
    if paid {
        let key = match module {
            "payouts" => "payoutReference",
            "salaries" => "reference",
            _ => "utr",
        };
        set.insert(key.into(), json!(reference));
    }
    let problem = if paid { Value::Null } else { json!(why) };
    set.insert(error_field(module).into(), problem);
    set
}

/// The end of a refund or payout: written on its record, and the request is closed.
async fn outcome(records: &Records, org: &str, d: &Document, v: &Values) -> ApiResult<()> {
    let Some((status, why, mut set)) = final_word(records, org, d, v).await? else {
        return Ok(());
    };
    let (module, id) = (word(d, "module"), word(d, "record"));
    let record = records.get(org, module, id).await?;
    if let Some(r) = record.filter(|r| r.deleted_at.is_none()) {
        let mine = doc! { "orgId": org, "record": id, "kind": word(d, "kind") };
        let last = sends(records)
            .find_one(mine)
            .sort(doc! { "at": -1, "_id": 1 })
            .await?
            .unwrap_or_default();
        let replaced = word(&last, "_id") != word(d, "_id") && word(&last, "at") > word(d, "at");
        // It had failed, and a person went on with it since.
        let went_on = rank(word(d, "status")) == 1 && status_of(&r) != "failed";
        let why = if why.is_empty() && status != "paid" {
            match status.as_str() {
                "reversed" => "The bank sent the money back.".to_owned(),
                _ => "The gateway refused it.".to_owned(),
            }
        } else {
            why
        };
        let reference = word(&set, "reference");
        if replaced || went_on {
            late(records, org, module, &r, &status, reference).await?;
        } else if status == "unsent" {
            put_back(records, org, module, &r, d, &why).await?;
        } else if module == "refunds" {
            // Later news about this refund is found by the gateway's own id.
            refunded(records, org, &r, &status, &why, word(&set, "providerId")).await?;
        } else {
            paid_out(records, org, module, &r, &status, &why, reference).await?;
        }
    }
    set.insert("status", status);
    close(records, d, set).await
}

/// News about a request somebody settled another way since: nothing is changed, but people have to know.
async fn late(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
    status: &str,
    reference: &str,
) -> ApiResult<()> {
    let note = format!("An earlier request ended {status} {reference}");
    let log = obj(json!({ "log": log_line(r, BY, "the gateway wrote late", note.trim()) }));
    save(records, org, module, r, log, BY).await?;
    if matches!(status, "paid" | "refunded") {
        let name = ["reference", "payee", "recipient", "employee"];
        let name = name.iter().find_map(|k| text(&r.values, k));
        let why = format!(
            "Money may have gone out twice: the gateway {status} {} after it was settled another way.",
            name.unwrap_or_default()
        );
        trouble(records, org, &why).await?;
    }
    Ok(())
}

/// The request never left, so the record is what it was before.
async fn put_back(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
    d: &Document,
    why: &str,
) -> ApiResult<()> {
    if status_of(r) != "processing" {
        return Ok(());
    }
    let set = obj(json!({
        "status": word(d, "before"), "attempts": d.get_f64("attempts").unwrap_or(0.0),
        "log": log_line(r, BY, "not sent", why),
    }));
    save(records, org, module, r, set, BY).await.map(|_| ())
}

async fn refunded(
    records: &Records,
    org: &str,
    r: &RecordView,
    status: &str,
    why: &str,
    reference: &str,
) -> ApiResult<()> {
    let step = |outcome: &str, note: &str| RefundStep {
        outcome: outcome.to_owned(),
        reference: reference.to_owned(),
        note: note.to_owned(),
    };
    match (status_of(r).as_str(), status) {
        ("refunded", "refunded") | ("failed", "failed") => return Ok(()),
        ("dropped", _) => return late(records, org, "refunds", r, status, reference).await,
        // It was given up, and went through after all.
        ("failed", _) => {
            payments::refund_step(records, org, BY, &r.id, &step("processing", "")).await?;
        }
        _ => {}
    }
    let note = if status == "refunded" { "" } else { why };
    payments::refund_step(records, org, BY, &r.id, &step(status, note)).await?;
    Ok(())
}

async fn paid_out(
    records: &Records,
    org: &str,
    module: &str,
    r: &RecordView,
    status: &str,
    why: &str,
    reference: &str,
) -> ApiResult<()> {
    let set = ended(r, module, status, why, reference);
    if set.get("status") == r.values.get("status") {
        return Ok(()); // The same news again.
    }
    if module == "salaries" {
        return salaries::bank_said(records, org, r, set).await;
    }
    let saved = save(records, org, module, r, set, BY).await?;
    notices::payee(records, org, BY, module, &saved).await;
    Ok(())
}

/// What the gateway was asked about a payment and what it said, for the payment's story.
pub async fn asked(records: &Records, org: &str, payment: &str) -> ApiResult<Vec<Value>> {
    let mine = doc! { "orgId": org, "record": payment, "kind": "status" };
    let rows: Vec<Document> = sends(records)
        .find(mine)
        .sort(doc! { "at": -1 })
        .limit(20)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| {
            let said = match (word(d, "status"), word(d, "said")) {
                ("processing", _) => "no answer yet".to_owned(),
                ("failed", _) => format!("no answer ({})", word(d, "error")),
                (_, "unknown") => "it does not know this payment".to_owned(),
                (_, said) => said.to_owned(),
            };
            json!({ "at": word(d, "at"), "by": word(d, "by"), "said": said })
        })
        .collect())
}

// ---- By itself ----

/// Asks again about requests without an answer, and finishes those a restart cut in two.
pub async fn sweep(records: &Records) -> ApiResult<()> {
    for _ in 0..100 {
        let due = sends(records)
            .find_one_and_update(
                doc! { "askAt": { "$lte": DateTime::now() } },
                doc! { "$set": { "askAt": in_ms(10 * MINUTE) } },
            )
            .await?;
        let Some(d) = due else { break };
        if let Err(e) = again(records, &d).await {
            tracing::warn!(org = word(&d, "orgId"), error = %e.message, "asking the gateway again failed");
        }
    }
    Ok(())
}

async fn again(records: &Records, d: &Document) -> ApiResult<()> {
    let kind = word(d, "kind");
    if kind == "status" && age(d) > 24 * 60 * MINUTE {
        let set = doc! { "status": "failed", "error": "nobody answered" };
        return close(records, d, set).await;
    }
    let moves = matches!(kind, "refund" | "payout");
    if moves && d.get_bool("queued") == Ok(false) {
        let (org, module) = (word(d, "orgId"), word(d, "module"));
        let r = records.get(org, module, word(d, "record")).await?;
        if r.is_none_or(|r| status_of(&r) != "processing") {
            // It broke off before the record knew of it, so nothing ever left.
            sends(records)
                .delete_one(doc! { "_id": word(d, "_id") })
                .await?;
            return Ok(());
        }
    }
    queue(records, d).await
}

/// Records of one kind that stand in one of `statuses`, the latest first; salaries only of released runs.
async fn standing(
    records: &Records,
    org: &str,
    module: &str,
    statuses: &[&str],
) -> ApiResult<Vec<RecordView>> {
    let mut mine = doc! { "values.status": { "$in": statuses.to_vec() } };
    if module == "salaries" {
        let released = obj(json!({ "status": "released" }));
        let runs = records.all(org, "payroll", &released).await?;
        let today = rules::today();
        let due = |r: &&RecordView| text(&r.values, "payOn").is_none_or(|d| d <= today);
        let runs: Vec<&str> = runs.iter().filter(due).map(|r| r.id.as_str()).collect();
        mine.insert("values.run", doc! { "$in": runs });
    }
    latest(records, org, module, mine, 1000).await
}

/// Approved money whose day has come, of one kind.
async fn ready(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    let today = rules::today();
    let mut all = standing(records, org, module, payable(module)).await?;
    all.retain(|r| {
        let on = text(&r.values, "dueOn");
        on.is_none_or(|d| d.get(..10).unwrap_or_default() <= today.as_str())
    });
    all.reverse();
    Ok(all)
}

/// `GET …/gateway/ready`: what could be sent now, also what failed, each with why it cannot be when it cannot.
pub async fn waiting(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    let rules = rules_of(records, org).await?;
    let mut rows = Vec::new();
    for module in MODULES {
        let mode = if module == "refunds" {
            &rules.refunds
        } else {
            &rules.payouts
        };
        if mode == "off" {
            continue;
        }
        let statuses = [payable(module), &["failed"]].concat();
        let all = standing(records, org, module, &statuses).await?;
        for r in all.iter().take(ROUND) {
            let (amount, why) = match due_of(records, org, module, r, false).await {
                Ok(d) => {
                    let why = allowed(records, org, by, &d, false).await.err();
                    (Some(major(d.amount)), why)
                }
                Err(e) => (None, Some(e)),
            };
            let names = ["payee", "recipient", "employee", "customer"];
            let who = names.iter().find_map(|k| text(&r.values, k));
            rows.push(json!({
                "module": module, "id": r.id, "who": who, "amount": amount, "status": status_of(r),
                "dueOn": text(&r.values, "dueOn"), "why": why.map(|e| e.message),
            }));
        }
    }
    Ok(json!({ "rows": rows }))
}

/// Sends what is due for every organization that has that switched on.
pub async fn round(records: &Records, keys: &Keys) -> ApiResult<()> {
    let coll: Collection<Document> = records.db.collection(SETTINGS);
    let on = doc! { "$or": [{ "refunds": "auto" }, { "payouts": "auto" }] };
    let all: Vec<Document> = coll.find(on).await?.try_collect().await?;
    let rested = DateTime::from_millis(DateTime::now().timestamp_millis() - REST);
    for d in all {
        if d.get_datetime("problemAt").is_ok_and(|at| *at > rested) {
            continue;
        }
        if let Err(e) = round_of(records, keys, &d).await {
            tracing::warn!(org = word(&d, "_id"), error = %e.message, "sending by itself failed");
        }
    }
    Ok(())
}

async fn round_of(records: &Records, keys: &Keys, d: &Document) -> ApiResult<()> {
    let org = word(d, "_id");
    let mut modules = Vec::new();
    if word(d, "refunds") == "auto" {
        modules.push("refunds");
    }
    if word(d, "payouts") == "auto" {
        modules.extend(&MODULES[1..]);
    }
    let mut skipped = Vec::new();
    for module in modules {
        let mut sent = 0;
        for r in ready(records, org, module).await? {
            if sent == ROUND {
                break;
            }
            match send(records, keys, org, (BY, true), module, &r.id).await {
                Ok(()) => sent += 1,
                Err(e) => skipped.push(json!({ "module": module, "id": r.id, "why": e.message })),
            }
        }
    }
    skipped.truncate(ROUND);
    let skipped = json!(skipped).to_string();
    if skipped != word(d, "skipped") {
        keep(records, org, doc! { "$set": { "skipped": skipped } }).await?;
    }
    Ok(())
}

/// Once a day: asks about payments that failed or wait, since a gateway may still take the money later, and about the
/// cases of customers who say they paid.
pub async fn reverify(records: &Records) -> ApiResult<()> {
    let today = rules::today();
    for org in news::orgs(records).await? {
        if word(&kept(records, &org).await?, "asked") == today {
            continue;
        }
        keep(records, &org, doc! { "$set": { "asked": &today } }).await?;
        let recent = |status: &str, days: i64| {
            doc! {
                "values.status": status, "values.gatewayPaymentId": { "$ne": Bson::Null },
                "values.statusAt": { "$gte": add_days(&today, -days) },
            }
        };
        let cases = doc! { "values.status": "open", "values.verification": "pending" };
        for (module, which) in [
            ("payments", recent("failed", 3)),
            ("payments", recent("pending", 14)),
            ("failed-payments", cases),
        ] {
            for r in latest(records, &org, module, which, 200).await? {
                let module = module.to_owned();
                // A case whose payment is not known is left for a person.
                let _ = ask(records, &org, BY, &Question { module, id: r.id }).await;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(payouts: &str, one: f64, day: f64) -> Rules {
        Rules {
            payouts: payouts.into(),
            payout_limit: one,
            day_limit: day,
            ..Rules::default()
        }
    }

    #[test]
    fn limits_are_needed_before_money_goes_out() {
        assert!(Rules::default().problems().is_empty(), "off at first");
        assert!(rules("ask", 100.0, 500.0).problems().is_empty());
        for (r, key) in [
            (rules("ask", 0.0, 500.0), "payoutLimit"),
            (rules("auto", 100.0, 0.0), "dayLimit"),
            (rules("auto", 100.0, 50.0), "dayLimit"),
            (rules("off", f64::NAN, 0.0), "payoutLimit"),
            (rules("yes", 1.0, 1.0), "payouts"),
        ] {
            assert!(r.problems().contains_key(key), "{r:?}");
        }
    }

    #[test]
    fn only_a_person_sends_what_failed() {
        for module in ["withdrawals", "payouts", "transfers", "salaries", "refunds"] {
            assert!(sendable(module, "failed", false) && !sendable(module, "failed", true));
            assert!(!sendable(module, "paid", false) && !sendable(module, "processing", false));
        }
        assert!(sendable("withdrawals", "partially-approved", true));
        assert!(!sendable("withdrawals", "pending", false));
        assert!(!sendable("invoices", "approved", false));
    }

    #[test]
    fn a_later_word_wins() {
        assert!(rank("processing") < rank("failed") && rank("failed") < rank("paid"));
        assert!(rank("paid") < rank("reversed") && rank("refunded") == rank("paid"));
    }
}
