//! Invoices from draft to paid. A draft can change and has no number. Issuing gives it the next number of its series
//! and freezes it: after that it can be emailed, paid and cancelled, never edited or deleted. What was paid is the
//! sum of the payments matched to it (`_invoice_payments`, whole minor units), so the status and the balance are
//! always worked out, never typed.

use crate::billing::{self, Line, LineInput, TaxRate, major, minor};
use crate::documents::{self, Desk, Paper, invoice_paper};
use crate::gst;
use crate::locks::{hold, is_duplicate, numbered};
use crate::notices::{self, Notice, letter};
use crate::routes::{check, obj, one, one_error, opt_text, refuse, save, status_of};
use crate::rules::{self, flag, number, text};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::calendar::{add_days, day_number};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::links::NewLink;
use portal_engine::money::money;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::time::Duration;

/// The public page of an invoice.
pub const PAGE: &str = "invoice";
const MATCHES: &str = "_invoice_payments";
const REMINDED: &str = "_invoice_reminders";
/// The lock everything that moves money between payments and invoices takes.
pub const MONEY_LOCK: &str = "money";
/// The invoices that still wait for money.
const OPEN: [&str; 3] = ["sent", "partially-paid", "overdue"];
/// A reminder step that could not go out (the portal was down, reminders were off) is dropped after this many days.
const REMIND_LATE_DAYS: i64 = 3;
const LINK_DAYS: u64 = 365;

pub fn is_open(r: &RecordView) -> bool {
    OPEN.contains(&status_of(r).as_str())
}

pub async fn desk(records: &Records, org: &str) -> ApiResult<Desk> {
    let finance = crate::routes::settings_of(records, org).await?;
    Desk::open(records, org, &finance).await
}

// ---- Drafts ----

/// An invoice as typed. Totals and tax are worked out by the server.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct InvoiceInput {
    pub customer: String,
    pub customer_email: String,
    pub customer_phone: String,
    pub billing_address: String,
    /// The customer's own tax number.
    pub customer_tax_id: String,
    /// The customer's order or contract number.
    pub reference: String,
    pub lines: Vec<LineInput>,
    /// The prices have the tax inside.
    pub tax_inclusive: bool,
    /// `YYYY-MM-DD`; empty for the day it is issued.
    pub issue_date: String,
    /// `YYYY-MM-DD`; empty for the organization's payment terms.
    pub due_date: String,
    /// Where the customer can pay online (https).
    pub payment_url: String,
    pub terms: String,
    pub notes: String,
    /// For a business with a GSTIN: the two digits of the state the supply is made in. Empty takes the state of the
    /// customer's own GSTIN.
    pub place_of_supply: String,
}

/// What a draft keeps of `i`, with its totals; every problem at once.
pub fn draft_values(
    i: &InvoiceInput,
    desk: &Desk,
    kept: &[Line],
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    if i.customer.trim().is_empty() {
        e.insert("customer".into(), "Say who the invoice is for.".into());
    }
    let (issue, due) = (i.issue_date.trim(), i.due_date.trim());
    for (key, day) in [("issueDate", issue), ("dueDate", due)] {
        if !day.is_empty() && !rules::is_day(day) {
            e.insert(key.into(), "Pick a day.".into());
        }
    }
    if rules::is_day(issue) && rules::is_day(due) && due < issue {
        e.insert(
            "dueDate".into(),
            "The due day is before the invoice.".into(),
        );
    }
    if !documents::is_email(&i.customer_email) && !i.customer_email.trim().is_empty() {
        e.insert("customerEmail".into(), "Enter an email address.".into());
    }
    if !i.payment_url.trim().is_empty() && !i.payment_url.trim().starts_with("https://") {
        e.insert(
            "paymentUrl".into(),
            "Use a link that starts with https://.".into(),
        );
    }
    let place = match gst::place(&i.place_of_supply, &i.customer_tax_id) {
        Ok(p) => p,
        Err(why) => {
            e.insert("placeOfSupply".into(), why.into());
            String::new()
        }
    };
    let own = gst::own_state(&desk.tax);
    let priced =
        billing::price(&i.lines, &desk.docs.rates(&desk.tax), kept).and_then(|mut lines| {
            gst::split(&mut lines, own.as_deref(), &place);
            billing::totals(&lines, i.tax_inclusive, desk.docs.round_total).map(|t| (lines, t))
        });
    let (lines, totals) = match priced {
        Ok(p) if e.is_empty() => p,
        Ok(_) => return Err(e),
        Err(more) => {
            e.extend(more);
            return Err(e);
        }
    };
    let mut v = obj(json!({
        "customer": i.customer.trim(), "customerEmail": opt_text(&i.customer_email),
        "customerPhone": opt_text(&i.customer_phone), "billingAddress": opt_text(&i.billing_address),
        "customerTaxId": opt_text(&i.customer_tax_id), "reference": opt_text(&i.reference),
        "issueDate": opt_text(issue), "dueDate": opt_text(due), "paymentUrl": opt_text(&i.payment_url),
        "terms": opt_text(&i.terms), "notes": opt_text(&i.notes), "gstRate": null,
        "placeOfSupply": if own.is_some() { opt_text(&place) } else { Value::Null },
    }));
    v.extend(obj(billing::record_values(
        &lines,
        &totals,
        i.tax_inclusive,
    )));
    v.extend(unissued(totals.total));
    Ok(v)
}

/// The fields a draft has not filled yet.
fn unissued(total: f64) -> Map<String, Value> {
    obj(json!({
        "status": "draft", "number": null, "amountPaid": 0, "balanceDue": total, "paidOn": null, "sentAt": null,
        "cancelReason": null, "issuer": null,
    }))
}

pub async fn create(
    records: &Records,
    org: &str,
    by: &str,
    i: &InvoiceInput,
) -> ApiResult<RecordView> {
    let values = draft_values(i, &desk(records, org).await?, &[]).map_err(ApiError::invalid)?;
    records
        .create(org, "invoices", &values, None, &Actor::person(by))
        .await
}

pub async fn edit(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    version: i64,
    i: &InvoiceInput,
) -> ApiResult<RecordView> {
    let current = one(records, org, "invoices", id).await?;
    must_be_draft(&current)?;
    if current.version != version {
        return Err(ApiError::conflict(current.json()));
    }
    let kept = billing::lines_of(current.values.get("items"));
    let set = draft_values(i, &desk(records, org).await?, &kept).map_err(ApiError::invalid)?;
    save(records, org, "invoices", &current, set, by).await
}

fn must_be_draft(r: &RecordView) -> ApiResult<()> {
    if status_of(r) == "draft" {
        return Ok(());
    }
    Err(refuse(
        "This invoice is issued, so it cannot change. Cancel it and make a new one from it instead.",
    ))
}

/// A new draft with the same customer and lines.
pub async fn duplicate(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<RecordView> {
    let from = one(records, org, "invoices", id).await?;
    let mut values = from.values.clone();
    values.extend(unissued(number(&from.values, "amount")));
    values.extend(obj(json!({ "issueDate": null, "dueDate": null })));
    records
        .create(org, "invoices", &values, None, &Actor::person(by))
        .await
}

/// One line for an invoice that came as an amount only (a won deal, a workflow): the amount, with the tax inside.
fn single_line(v: &mut Map<String, Value>, tax_name: &str) -> Result<(), FieldErrors> {
    let pct = number(v, "gstRate");
    let rates = [TaxRate {
        id: "own".into(),
        name: tax_name.to_owned(),
        pct,
        parts: Vec::new(),
    }];
    let line = LineInput {
        description: text(v, "reference").unwrap_or_else(|| "As agreed".into()),
        quantity: 1.0,
        unit_price: number(v, "amount"),
        tax: if pct > 0.0 {
            "own".into()
        } else {
            String::new()
        },
        ..LineInput::default()
    };
    let lines = billing::price(&[line], &rates, &[])?;
    let totals = billing::totals(&lines, true, false)?;
    v.extend(obj(billing::record_values(&lines, &totals, true)));
    v.insert("balanceDue".into(), json!(totals.total));
    Ok(())
}

/// Holds every write from outside these functions (the module API, MCP, workflows, other portals' events) to the
/// same rules: it makes and changes drafts only, and the totals stay the server's.
pub async fn before_write(records: &Records, d: &mut Draft) -> ApiResult<()> {
    if let Some(current) = &d.current {
        if d.kind != WriteKind::Restore {
            must_be_draft(current)?;
        }
        if matches!(d.kind, WriteKind::Delete | WriteKind::Restore) {
            return Ok(());
        }
        if d.via == Via::Reaction {
            // A won deal makes the draft once. From then on it belongs to the people who work on it.
            d.values = current.values.clone();
            return Ok(());
        }
    }
    if !matches!(d.text("status"), "" | "draft") {
        return Err(refuse(
            "Only Issue, a payment or Cancel changes the status of an invoice.",
        ));
    }
    let was = d.current.as_ref().map(|c| &c.values);
    let amount = number(&d.values, "amount");
    let same = |k: &str| was.is_some_and(|w| w.get(k) == d.values.get(k));
    let untouched =
        same("amount") && same("gstRate") && was.is_some_and(|w| text(w, "items").is_some());
    let mut keep = Map::new();
    for key in [
        "items",
        "taxInclusive",
        "subtotal",
        "discount",
        "tax",
        "taxBreakdown",
        "roundOff",
        "placeOfSupply",
    ] {
        keep.insert(
            key.into(),
            was.and_then(|w| w.get(key)).cloned().unwrap_or(Value::Null),
        );
    }
    d.values.extend(keep);
    d.values.extend(unissued(amount));
    // An amount that is missing or not a number is the engine's to refuse.
    if !untouched && d.values.get("amount").is_some_and(Value::is_number) {
        let tax = desk(records, &d.org).await?.tax;
        single_line(&mut d.values, &tax.name).map_err(|e| {
            let why = e.into_values().next().unwrap_or_default();
            one_error("amount", &why)
        })?;
    }
    Ok(())
}

// ---- Issuing ----

/// Gives a draft its number and freezes it. `day`: the invoice's date (its own, or today, when empty).
pub async fn issue(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    day: &str,
) -> ApiResult<RecordView> {
    let draft = one(records, org, "invoices", id).await?;
    must_be_draft(&draft)?;
    let day = match day.trim() {
        "" => text(&draft.values, "issueDate").unwrap_or_else(rules::today),
        d if rules::is_day(d) => d.to_owned(),
        _ => return Err(one_error("issueDate", "Pick a day.")),
    };
    let due = text(&draft.values, "dueDate");
    if due.as_ref().is_some_and(|d| *d < day) {
        return Err(one_error("dueDate", "The due day is before the invoice."));
    }
    let desk = desk(records, org).await?;
    let (series, prefix) = desk.docs.series(&day);
    let digits = desk.docs.number_digits;
    let format = |n: i64| format!("{prefix}{n:0digits$}");
    numbered(
        records,
        org,
        &series,
        ("invoices", "number"),
        format,
        |number| async move {
            // Read again under the lock: two people may have pressed Issue together.
            let current = one(records, org, "invoices", id).await?;
            must_be_draft(&current)?;
            let total = rules::number(&current.values, "amount");
            if billing::lines_of(current.values.get("items")).is_empty() || total <= 0.0 {
                return Err(one_error(
                    "items",
                    "Add a line with an amount before you issue the invoice.",
                ));
            }
            let due = due.unwrap_or_else(|| add_days(&day, desk.docs.payment_terms_days));
            let terms = text(&current.values, "terms")
                .unwrap_or_else(|| desk.docs.template("invoice", &desk.tax).terms);
            let issuer = serde_json::to_string(&desk.issuer("invoice")).unwrap_or_default();
            let set = obj(json!({
                "number": number, "status": "sent", "issueDate": day, "dueDate": due, "terms": opt_text(&terms),
                "issuer": issuer, "amountPaid": 0, "balanceDue": total,
            }));
            save(records, org, "invoices", &current, set, by).await
        },
    )
    .await
}

/// Cancels an issued invoice nobody paid. It keeps its number, so the series shows no gap.
pub async fn cancel(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    reason: &str,
) -> ApiResult<RecordView> {
    check(rules::required_note(
        reason,
        1000,
        "Say why the invoice is cancelled.",
    ))?;
    hold(records, org, MONEY_LOCK, async {
        let current = one(records, org, "invoices", id).await?;
        if status_of(&current) == "draft" {
            return Err(refuse("A draft is deleted, not cancelled."));
        }
        if !matches_of(records, org, "invoice", id).await?.is_empty() {
            return Err(refuse(
                "Money is matched to this invoice. Remove the payment from it first.",
            ));
        }
        if !is_open(&current) {
            return Err(refuse("This invoice is already closed."));
        }
        let set =
            obj(json!({ "status": "cancelled", "cancelReason": reason.trim(), "balanceDue": 0 }));
        save(records, org, "invoices", &current, set, by).await
    })
    .await
}

// ---- Money on invoices ----

/// A part of a payment that pays an invoice, in whole minor units.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub payment: String,
    pub invoice: String,
    pub amount: i64,
    pub by: String,
    pub at: String,
}

fn matches_coll(records: &Records) -> Collection<Document> {
    records.db.collection(MATCHES)
}

/// The matches of one `invoice` or `payment` (`side`), oldest first; every one of the organization with an empty id.
pub async fn matches_of(
    records: &Records,
    org: &str,
    side: &str,
    id: &str,
) -> ApiResult<Vec<Match>> {
    let mut filter = doc! { "orgId": org };
    if !id.is_empty() {
        filter.insert(side, id);
    }
    let rows: Vec<Document> = matches_coll(records)
        .find(filter)
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let s = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    Ok(rows
        .iter()
        .map(|d| Match {
            payment: s(d, "payment"),
            invoice: s(d, "invoice"),
            amount: d.get_i64("amount").unwrap_or(0),
            by: s(d, "by"),
            at: d
                .get_datetime("at")
                .ok()
                .and_then(|t| t.try_to_rfc3339_string().ok())
                .unwrap_or_default(),
        })
        .collect())
}

/// What is left of a payment to match or refund, in minor units: its total less refunds and what invoices have of it.
pub fn free_of(payment: &RecordView, matches: &[Match]) -> i64 {
    if !matches!(
        status_of(payment).as_str(),
        "success" | "partially-refunded"
    ) {
        return 0;
    }
    let v = &payment.values;
    let used: i64 = matches.iter().map(|m| m.amount).sum();
    (minor(number(v, "total")) - minor(number(v, "refundedAmount")) - used).max(0)
}

/// What an issued invoice's money fields must be: paid so far, still due, and the status that follows.
fn money_of(r: &RecordView, paid: i64, last_paid: Option<&str>, today: &str) -> Map<String, Value> {
    let total = minor(number(&r.values, "amount"));
    let due = (total - paid).max(0);
    let late = text(&r.values, "dueDate").is_some_and(|d| d.as_str() < today);
    let status = match (due, late, paid) {
        (0, _, _) => "paid",
        (_, true, _) => "overdue",
        (_, _, 0) => "sent",
        _ => "partially-paid",
    };
    obj(json!({
        "amountPaid": major(paid), "balanceDue": major(due), "status": status,
        "paidOn": if due == 0 { last_paid } else { None },
    }))
}

/// Works out what was paid on an issued invoice and saves it when it changed. Safe to run again at any time.
pub async fn settle(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<RecordView> {
    for _ in 0..5 {
        let current = one(records, org, "invoices", id).await?;
        if !is_open(&current) && status_of(&current) != "paid" {
            return Ok(current);
        }
        let matches = matches_of(records, org, "invoice", id).await?;
        let mut last: Option<String> = None;
        for m in &matches {
            if let Some(p) = records.get(org, "payments", &m.payment).await? {
                last = last
                    .max(text(&p.values, "paidAt").and_then(|d| d.get(..10).map(str::to_owned)));
            }
        }
        let paid = matches.iter().map(|m| m.amount).sum();
        let set = money_of(&current, paid, last.as_deref(), &rules::today());
        let mut values = current.values.clone();
        values.extend(set);
        let same = |k: &str| minor(number(&values, k)) == minor(number(&current.values, k));
        if same("amountPaid")
            && same("balanceDue")
            && values.get("status") == current.values.get("status")
            && values.get("paidOn") == current.values.get("paidOn")
        {
            return Ok(current);
        }
        let saved = records
            .update(
                org,
                "invoices",
                id,
                &values,
                current.version,
                &Actor::person(by),
            )
            .await?;
        if let Outcome::Done(r) = saved {
            return Ok(r);
        }
    }
    Err(refuse(
        "This invoice is changing right now. Try again in a moment.",
    ))
}

/// Matches `amount` of a payment to an invoice. Call it holding [`MONEY_LOCK`].
async fn put_match(
    records: &Records,
    org: &str,
    by: &str,
    payment: &RecordView,
    invoice: &RecordView,
    amount: i64,
) -> ApiResult<()> {
    let done = matches_coll(records)
        .insert_one(doc! {
            "_id": format!("{org}|{}|{}", payment.id, invoice.id), "orgId": org, "payment": &payment.id,
            "invoice": &invoice.id, "amount": amount, "by": by, "at": DateTime::now(),
        })
        .await;
    match done {
        Ok(_) => Ok(()),
        Err(e) if is_duplicate(&e) => {
            Err(refuse("This payment is already matched to this invoice."))
        }
        Err(e) => Err(e.into()),
    }
}

/// Money a customer paid on an invoice, as typed.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PaidInput {
    /// The same id again saves nothing new: give each payment its own.
    pub request_id: String,
    pub amount: f64,
    /// upi, card, netbanking, wallet, bank-transfer, cash or other.
    pub method: String,
    /// `YYYY-MM-DD`.
    pub paid_on: String,
    /// The bank's or gateway's reference.
    pub reference: String,
    /// Email the customer a receipt.
    pub receipt: bool,
}

/// Records a payment on an issued invoice: a payment record with its own number, matched to the invoice. The same
/// request twice records it once.
pub async fn record_payment(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    p: &PaidInput,
) -> ApiResult<(RecordView, RecordView)> {
    let request = p.request_id.trim();
    if request.is_empty() || request.len() > 100 {
        return Err(one_error("requestId", "Give the request its own id."));
    }
    let source = format!("finance.request:{request}");
    let (invoice, payment) = hold(records, org, MONEY_LOCK, async {
        let invoice = one(records, org, "invoices", id).await?;
        if let Some(done) = records.find_by_source(org, "payments", &source).await? {
            // The first try may have stopped between the payment and its match.
            let used = matches_of(records, org, "payment", &done.id).await?;
            if used.is_empty() && is_open(&invoice) {
                let amount = free_of(&done, &[]).min(minor(number(&invoice.values, "balanceDue")));
                if amount > 0 {
                    put_match(records, org, by, &done, &invoice, amount).await?;
                }
            }
            return Ok((settle(records, org, by, id).await?, done));
        }
        if !is_open(&invoice) {
            return Err(refuse(
                "Only an issued invoice that is not paid takes a payment.",
            ));
        }
        let due = minor(number(&invoice.values, "balanceDue"));
        let amount = minor(p.amount);
        let mut e = FieldErrors::new();
        if amount <= 0 {
            e.insert("amount".into(), "Enter an amount greater than 0.".into());
        } else if amount > due {
            e.insert(
                "amount".into(),
                format!("At most {:.2} is still due.", major(due)),
            );
        }
        let day = p.paid_on.trim();
        if !rules::is_day(day) || *day > *add_days(&rules::today(), 1) {
            e.insert("paidOn".into(), "Pick the day it was paid.".into());
        }
        check(e)?;
        let v = &invoice.values;
        let values = obj(json!({
            "customer": v.get("customer"), "customerEmail": v.get("customerEmail"),
            "description": format!("Invoice {}", text(v, "number").unwrap_or_default()),
            "method": if p.method.trim().is_empty() { "other" } else { p.method.trim() },
            "bankReference": opt_text(&p.reference), "total": major(amount), "status": "success",
            "paidAt": format!("{day}T00:00:00Z"), "refundedAmount": 0,
        }));
        let payment = numbered(
            records,
            org,
            "payment",
            ("payments", "reference"),
            |n| format!("PAY-{n:04}"),
            |reference| async move {
                let mut values = crate::rules::stamped("payments", values, None);
                values.insert("reference".into(), json!(reference));
                records
                    .create(org, "payments", &values, Some(source), &Actor::person(by))
                    .await
            },
        )
        .await?;
        put_match(records, org, by, &payment, &invoice, amount).await?;
        Ok((settle(records, org, by, id).await?, payment))
    })
    .await?;
    if p.receipt {
        crate::payments::send_receipt(records, org, by, &payment).await?;
    }
    Ok((invoice, payment))
}

/// Matches money already received to an invoice: `amount`, or as much as fits when it is 0.
pub async fn match_payment(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    payment: &str,
    amount: f64,
) -> ApiResult<RecordView> {
    hold(records, org, MONEY_LOCK, async {
        let invoice = one(records, org, "invoices", id).await?;
        if !is_open(&invoice) {
            return Err(refuse(
                "Only an issued invoice that is not paid takes a payment.",
            ));
        }
        let pay = one(records, org, "payments", payment).await?;
        let free = free_of(&pay, &matches_of(records, org, "payment", payment).await?);
        let most = free.min(minor(number(&invoice.values, "balanceDue")));
        let part = if amount == 0.0 { most } else { minor(amount) };
        if free <= 0 {
            return Err(one_error(
                "payment",
                "Nothing of this payment is left to match.",
            ));
        }
        if part <= 0 || part > most {
            return Err(one_error(
                "amount",
                &format!("Enter an amount up to {:.2}.", major(most)),
            ));
        }
        put_match(records, org, by, &pay, &invoice, part).await?;
        settle(records, org, by, id).await
    })
    .await
}

/// Takes a payment off an invoice; the money stays on the payment.
pub async fn unmatch(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    payment: &str,
) -> ApiResult<RecordView> {
    hold(records, org, MONEY_LOCK, async {
        one(records, org, "invoices", id).await?;
        let gone = matches_coll(records)
            .delete_one(doc! { "_id": format!("{org}|{payment}|{id}"), "orgId": org })
            .await?;
        if gone.deleted_count == 0 {
            return Err(ApiError::not_found(
                "This payment is not matched to this invoice.",
            ));
        }
        settle(records, org, by, id).await
    })
    .await
}

// ---- Sending and reminding ----

/// A new link the customer opens without signing in. Its address is shown only now.
pub async fn new_link(
    records: &Records,
    org: &str,
    by: &str,
    r: &RecordView,
) -> ApiResult<portal_engine::links::PublicLink> {
    if status_of(r) == "draft" {
        return Err(refuse("Issue the invoice before you share it."));
    }
    records
        .links()
        .create(
            org,
            NewLink::new(PAGE, &r.id, by).expires_in(Duration::from_secs(LINK_DAYS * 86_400)),
        )
        .await
}

async fn email(
    records: &Records,
    org: &str,
    by: &str,
    r: &RecordView,
    (event, to, subject, note): (&str, &str, String, &str),
    again_after: i64,
) -> ApiResult<bool> {
    let desk = desk(records, org).await?;
    let v = &r.values;
    let t = |k: &str| text(v, k).unwrap_or_default();
    let due = number(v, "balanceDue");
    let link = new_link(records, org, by, r).await?;
    let mut lines = vec![
        format!("Invoice: {}", t("number")),
        format!("Amount: {}", money(number(v, "amount"), &desk.currency)),
    ];
    if number(v, "amountPaid") > 0.0 {
        lines.push(format!("Still due: {}", money(due, &desk.currency)));
    }
    lines.push(format!("Due on: {}", t("dueDate")));
    lines.push(format!(
        "See it, download it or pay it here: {}",
        link.url.as_deref().unwrap_or_default()
    ));
    let body = letter(&t("customer"), note, &lines, &desk);
    let n = Notice {
        event,
        record: format!("invoices:{}", r.id),
        to,
        subject,
        body,
        amount: Some(due),
    };
    let queued = notices::queue(records, org, by, n, Some(again_after)).await?;
    if !queued {
        records.links().revoke(org, &link.id).await?;
    }
    Ok(queued)
}

/// Emails an issued invoice to the customer (or to `to`). Pressed twice within a minute, it goes out once.
pub async fn send(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    to: &str,
    message: &str,
) -> ApiResult<RecordView> {
    let r = one(records, org, "invoices", id).await?;
    if !is_open(&r) && status_of(&r) != "paid" {
        return Err(refuse("Only an issued invoice can be sent."));
    }
    let to = match to.trim() {
        "" => text(&r.values, "customerEmail").unwrap_or_default(),
        t => t.to_owned(),
    };
    if !documents::is_email(&to) {
        return Err(one_error("to", "Enter the customer's email address."));
    }
    if message.chars().count() > 2000 {
        return Err(one_error("message", "At most 2000 characters."));
    }
    let desk = desk(records, org).await?;
    let own = desk.docs.template("invoice", &desk.tax).note;
    let note = [message, &own, "Here is your invoice."]
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default();
    let subject = format!(
        "Invoice {} from {}",
        text(&r.values, "number").unwrap_or_default(),
        desk.business()
    );
    if !email(
        records,
        org,
        by,
        &r,
        ("invoice-sent", &to, subject, note),
        60,
    )
    .await?
    {
        return Ok(r);
    }
    let current = one(records, org, "invoices", id).await?;
    let set = obj(json!({ "sentAt": rules::now_rfc3339() }));
    save(records, org, "invoices", &current, set, by).await
}

async fn remind_now(
    records: &Records,
    org: &str,
    by: &str,
    r: &RecordView,
    again_after: i64,
) -> ApiResult<bool> {
    let v = &r.values;
    let to = text(v, "customerEmail").unwrap_or_default();
    if !documents::is_email(&to) {
        return Err(one_error("to", "This invoice has no customer email."));
    }
    let due = text(v, "dueDate").unwrap_or_default();
    let late = day_number(&rules::today()).unwrap_or(0) - day_number(&due).unwrap_or(0);
    let no = text(v, "number").unwrap_or_default();
    let (subject, note) = if late > 0 {
        (
            format!("Reminder: invoice {no} is overdue"),
            format!(
                "This invoice was due {late} day{} ago. If you have already paid it, thank you, and please tell us the reference.",
                if late == 1 { "" } else { "s" }
            ),
        )
    } else {
        (
            format!("Reminder: invoice {no} is due on {due}"),
            "This is a friendly reminder of an invoice that is due soon.".to_owned(),
        )
    };
    let what = ("invoice-reminder", to.as_str(), subject, note.as_str());
    email(records, org, by, r, what, again_after).await
}

/// Reminds the customer by hand; refused when a reminder went out in the last ten minutes.
pub async fn remind(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<RecordView> {
    let r = one(records, org, "invoices", id).await?;
    if !is_open(&r) {
        return Err(refuse(
            "Only an issued invoice that is not paid needs a reminder.",
        ));
    }
    if remind_now(records, org, by, &r, 600).await? {
        Ok(r)
    } else {
        Err(refuse("A reminder went out a few minutes ago."))
    }
}

/// The reminder day (days from the due date) that is due today, if one is: the latest that has come, unless it is
/// long past.
fn step_due(days: &[i64], due: &str, today: &str) -> Option<i64> {
    let since = day_number(today)? - day_number(due)?;
    days.iter()
        .copied()
        .filter(|d| *d <= since)
        .max()
        .filter(|d| since - d <= REMIND_LATE_DAYS)
}

/// One round over an organization's open invoices: their status and balance as of today, and the reminders that are
/// due. Each reminder day of an invoice is claimed before its email is queued, so it goes out once.
pub async fn sweep(records: &Records, org: &str) -> ApiResult<usize> {
    const BY: &str = "finance@reminders";
    let today = rules::today();
    let mut paid: HashMap<String, i64> = HashMap::new();
    for m in matches_of(records, org, "", "").await? {
        *paid.entry(m.invoice).or_default() += m.amount;
    }
    let docs = documents::load(records, org).await?.0;
    let claims: Collection<Document> = records.db.collection(REMINDED);
    let mut sent = 0;
    for status in OPEN {
        let open = obj(json!({ "status": status }));
        for mut r in records.all(org, "invoices", &open).await? {
            let so_far = paid.get(&r.id).copied().unwrap_or(0);
            let now = money_of(&r, so_far, None, &today);
            if now.get("status") != r.values.get("status")
                || so_far != minor(number(&r.values, "amountPaid"))
            {
                r = hold(records, org, MONEY_LOCK, settle(records, org, BY, &r.id)).await?;
            }
            let due = text(&r.values, "dueDate").unwrap_or_default();
            let step = step_due(&docs.reminder_days, &due, &today)
                .filter(|_| docs.reminders_on && is_open(&r));
            let (Some(step), Some(_)) = (step, text(&r.values, "customerEmail")) else {
                continue;
            };
            let id = format!("{org}|{}|{step}|{due}", r.id);
            let claim = doc! { "_id": &id, "orgId": org, "invoice": &r.id, "at": DateTime::now() };
            match claims.insert_one(claim).await {
                Ok(_) => {}
                Err(e) if is_duplicate(&e) => continue,
                Err(e) => return Err(e.into()),
            }
            match remind_now(records, org, BY, &r, 600).await {
                Ok(_) => sent += 1,
                Err(e) => {
                    claims.delete_one(doc! { "_id": &id }).await?;
                    tracing::warn!(org, invoice = %r.id, error = %e.message, "reminder not queued");
                }
            }
        }
    }
    Ok(sent)
}

// ---- Reading ----

/// Everything the page of one invoice shows.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = one(records, org, "invoices", id).await?;
    let mut paid = Vec::new();
    for m in matches_of(records, org, "invoice", id).await? {
        let p = records.get(org, "payments", &m.payment).await?;
        let of = |k: &str| p.as_ref().and_then(|p| p.values.get(k)).cloned();
        paid.push(json!({
            "payment": m.payment, "amount": major(m.amount), "by": m.by, "at": m.at, "reference": of("reference"),
            "method": of("method"), "paidAt": of("paidAt"), "bankReference": of("bankReference"),
        }));
    }
    let key = obj(json!({ "record": format!("invoices:{id}") }));
    let messages: Vec<Value> = records
        .all(org, "alert-messages", &key)
        .await?
        .iter()
        .rev()
        .map(|m| {
            let of = |k: &str| m.values.get(k).cloned();
            json!({ "id": m.id, "event": of("event"), "to": of("to"), "subject": of("subject"),
                "status": of("status"), "error": of("error"), "at": m.created_at })
        })
        .collect();
    let links = records.links().list(org, Some(PAGE), Some(id)).await?;
    let paper = invoice_paper(&r, &desk(records, org).await?);
    Ok(
        json!({ "record": r, "paper": paper, "payments": paid, "messages": messages, "links": links }),
    )
}

pub async fn paper_of(records: &Records, org: &str, id: &str) -> ApiResult<Paper> {
    let r = one(records, org, "invoices", id).await?;
    Ok(invoice_paper(&r, &desk(records, org).await?))
}

/// The payments with money left that could pay this invoice: the same customer's first, newest first.
pub async fn candidates(records: &Records, org: &str, id: &str) -> ApiResult<Vec<Value>> {
    let invoice = one(records, org, "invoices", id).await?;
    let mut used: HashMap<String, Vec<Match>> = HashMap::new();
    for m in matches_of(records, org, "", "").await? {
        used.entry(m.payment.clone()).or_default().push(m);
    }
    let who = |r: &RecordView| {
        (
            text(&r.values, "customerEmail").map(|s| s.to_lowercase()),
            text(&r.values, "customer").map(|s| s.to_lowercase()),
        )
    };
    let (email, name) = who(&invoice);
    let mut out: Vec<(bool, Value)> = Vec::new();
    for status in ["success", "partially-refunded"] {
        for p in records
            .all(org, "payments", &obj(json!({ "status": status })))
            .await?
        {
            let free = free_of(&p, used.get(&p.id).map_or(&[][..], Vec::as_slice));
            if free == 0 {
                continue;
            }
            let (e, n) = who(&p);
            let same = (e.is_some() && e == email) || (n.is_some() && n == name);
            out.push((
                same,
                json!({
                    "id": p.id, "reference": p.values.get("reference"), "customer": p.values.get("customer"),
                    "paidAt": p.values.get("paidAt").filter(|d| !d.is_null()).cloned().unwrap_or(json!(p.created_at)),
                    "method": p.values.get("method"), "total": p.values.get("total"), "free": major(free),
                    "sameCustomer": same,
                }),
            ));
        }
    }
    out.sort_by(|a, b| (b.0, b.1["paidAt"].as_str()).cmp(&(a.0, a.1["paidAt"].as_str())));
    Ok(out.into_iter().take(100).map(|(_, v)| v).collect())
}

/// Gives invoices made before issuing, line items and balances existed what they now need. Runs at start; a second
/// run finds nothing.
pub async fn migrate(records: &Records) -> ApiResult<usize> {
    let old: Vec<Document> = records
        .coll("invoices")
        .find(doc! { "values.balanceDue": null })
        .await?
        .try_collect()
        .await?;
    for d in &old {
        let r = RecordView::from_doc(d);
        let org = d.get_str("orgId").unwrap_or_default();
        let mut v = r.values.clone();
        // An amount the arithmetic refuses keeps no lines: the draft cannot be issued until someone gives it some.
        if single_line(&mut v, "Tax").is_err() {
            v.insert("items".into(), Value::Null);
        }
        let amount = number(&v, "amount");
        let (paid, due) = match status_of(&r).as_str() {
            "paid" => (amount, 0.0),
            "cancelled" => (0.0, 0.0),
            _ => (0.0, amount),
        };
        let mut set = doc! { "values.amountPaid": paid, "values.balanceDue": due };
        for key in ["items", "taxBreakdown"] {
            set.insert(format!("values.{key}"), text(&v, key));
        }
        for key in ["subtotal", "tax", "discount", "roundOff"] {
            set.insert(format!("values.{key}"), number(&v, key));
        }
        set.insert("values.taxInclusive", flag(&v, "taxInclusive"));
        records
            .coll("invoices")
            .update_one(doc! { "_id": &r.id, "orgId": org }, doc! { "$set": set })
            .await?;
    }
    Ok(old.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_come_on_their_day_and_not_long_after() {
        let days = [-3, 1, 7];
        let due = "2026-12-10";
        assert_eq!(step_due(&days, due, "2026-12-06"), None);
        assert_eq!(step_due(&days, due, "2026-12-07"), Some(-3));
        assert_eq!(step_due(&days, due, "2026-12-10"), Some(-3));
        assert_eq!(step_due(&days, due, "2026-12-11"), Some(1));
        assert_eq!(step_due(&days, due, "2026-12-15"), None);
        assert_eq!(step_due(&days, due, "2026-12-20"), Some(7));
        assert_eq!(step_due(&days, due, "2026-12-21"), None);
        assert_eq!(step_due(&days, "", "2026-12-21"), None);
    }
}
