//! Rented items. A booking keeps to the organization's rules (rentals on or off, how long before the start it closes).
//! It closes when the item comes back, comes back damaged or never went out, or by itself some days after its last day
//! when nobody said anything. What the renter gets back becomes one refund (`refunds`, kind `rental-deposit`): to where
//! the money came from when the rental knows its payment, else by hand. The rental follows its refund by Finance's own
//! events, and the renter and the item's owner are told.
//!
//! Closing and giving back hold a lock per rental, so two people, or a person and the job, do it once.

use crate::intake::BY;
use crate::invoices;
use crate::locks::hold;
use crate::money::{self, RentalMoney, RentalOutcome, RentalRules};
use crate::notices::{self, Notice, letter};
use crate::payments::{self, RefundRequest, free_to_refund, log_of, received, step};
use crate::routes::{
    check, fresh_id, log_line, not_own, obj, one, one_error, opt_text, refuse, save, settings_of,
    status_of, view,
};
use crate::rules::{self, flag, is_day, number, text};
use mongodb::bson::{DateTime, doc};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::money::money as cash;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

type Values = Map<String, Value>;

/// The kind of a refund that gives a rental's money back, and what such a refund is made from.
pub const KIND: &str = "rental-deposit";
const SOURCE: &str = "finance.rentals:";
const HOUR: i64 = 3_600_000;
/// One round closes at most this many of an organization; the next one goes on.
const ROUND: usize = 200;

// ---- Booking ----

/// Until when a rental may be booked: the hours before the item is handed over; without a time, before its first day
/// ends.
fn closes_at(v: &Values, hours: i64) -> Option<i64> {
    let start = match text(v, "pickUpAt") {
        Some(at) => DateTime::parse_rfc3339_str(at).ok()?.timestamp_millis(),
        None => {
            let day = add_days(&text(v, "startDate")?, 1);
            DateTime::parse_rfc3339_str(format!("{day}T00:00:00Z"))
                .ok()?
                .timestamp_millis()
        }
    };
    Some(start - hours * HOUR)
}

#[allow(clippy::cast_possible_truncation)]
fn whole(v: &Values, key: &str) -> i64 {
    number(v, key) as i64
}

/// The booking rules on a new rental. An owner or admin may write down one that is late (they make the rule); its log
/// says so.
pub async fn book(
    records: &Records,
    org: &str,
    (by, manager): (&str, bool),
    mut v: Values,
) -> ApiResult<Values> {
    let s = settings_of(records, org).await?;
    if flag(&s, "rentalsEnabled") == Some(false) {
        return Err(refuse("Rentals are switched off in the rental settings."));
    }
    let mut e = FieldErrors::new();
    let (first, last) = (text(&v, "startDate"), text(&v, "endDate"));
    if !first.as_deref().is_some_and(is_day) {
        e.insert("startDate".into(), "Pick the first day.".into());
    }
    if let (Some(a), Some(b)) = (&first, &last)
        && b < a
    {
        let why = "The last day is before the first.";
        e.insert("endDate".into(), why.into());
    }
    for key in ["rentAmount", "depositAmount"] {
        if number(&v, key) < 0.0 {
            e.insert(key.into(), "Enter an amount of 0 or more.".into());
        }
    }
    if let Some(id) = text(&v, "payment")
        && !records
            .get(org, "payments", &id)
            .await?
            .is_some_and(|p| p.deleted_at.is_none())
    {
        e.insert("payment".into(), "Choose a payment from the list.".into());
    }
    let hours = whole(&s, "rentalCutoffHours");
    let late = closes_at(&v, hours).is_some_and(|t| t <= DateTime::now().timestamp_millis());
    if late && !manager && !e.contains_key("startDate") {
        let why = match hours {
            0 => "This rental has started already.".to_owned(),
            1 => "Booking closes 1 hour before the start.".to_owned(),
            n => format!("Booking closes {n} hours before the start."),
        };
        e.insert("startDate".into(), why);
    }
    check(e)?;
    let note = if late { "after booking had closed" } else { "" };
    v.insert("log".into(), first_line(by, "booked", note));
    Ok(v)
}

fn first_line(by: &str, action: &str, note: &str) -> Value {
    let line =
        json!({ "at": rules::now_rfc3339(), "by": by, "action": action, "note": opt_text(note) });
    json!(json!([line]).to_string())
}

/// A rental as an assistant books it.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NewRental {
    pub item: String,
    pub renter: String,
    pub renter_email: String,
    /// The supplier the item belongs to; empty for the company's own.
    pub owner: String,
    pub owner_email: String,
    /// `YYYY-MM-DD`.
    pub start_date: String,
    /// `YYYY-MM-DD`.
    pub end_date: String,
    /// When the item is handed over, with the time zone; empty when only the day is known.
    pub pick_up_at: String,
    /// Left out for a thing of the desk: worked out from its price and the days.
    pub rent_amount: Option<f64>,
    /// Left out for a thing of the desk: its deposit.
    pub deposit_amount: Option<f64>,
    /// The id of the thing of the rental desk (`rental_desk`); its name becomes the item. Empty for something else.
    pub thing: String,
    /// How many pieces; one when left out.
    pub quantity: Option<i64>,
    /// The id of the payment it was paid with, so the deposit can go back the same way.
    pub payment: String,
    pub notes: String,
}

pub async fn add(records: &Records, org: &str, by: &str, r: &NewRental) -> ApiResult<Value> {
    // Something that is not on the desk has no price of its own.
    let sum = |n: Option<f64>| n.or(r.thing.trim().is_empty().then_some(0.0));
    let sent = obj(json!({
        "item": opt_text(&r.item), "renter": opt_text(&r.renter), "renterEmail": opt_text(&r.renter_email),
        "owner": opt_text(&r.owner), "ownerEmail": opt_text(&r.owner_email), "startDate": opt_text(&r.start_date),
        "endDate": opt_text(&r.end_date), "pickUpAt": opt_text(&r.pick_up_at), "rentAmount": sum(r.rent_amount),
        "depositAmount": sum(r.deposit_amount), "thing": opt_text(&r.thing), "quantity": r.quantity, "payment": opt_text(&r.payment), "notes": opt_text(&r.notes),
    }));
    let values = crate::routes::intake_values("rentals", sent, true).unwrap_or_default();
    let values = book(records, org, (by, true), values).await?;
    let saved = crate::rental_desk::take(records, org, by, values).await?;
    Ok(json!({ "record": view(&saved) }))
}

// ---- Closing ----

/// What became of a rented item.
#[derive(Debug, Clone, JsonSchema, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Close {
    pub outcome: RentalOutcome,
    /// What the damage costs; it comes out of the deposit.
    #[serde(default)]
    pub damage_claim: f64,
    #[serde(default)]
    pub notes: String,
}

fn lock(id: &str) -> String {
    format!("rental:{id}")
}

pub async fn close(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    c: &Close,
) -> ApiResult<Value> {
    let (saved, m) = hold(records, org, &lock(id), async {
        let current = one(records, org, "rentals", id).await?;
        if status_of(&current) != "booked" {
            return Err(refuse("This rental is already closed."));
        }
        if by != BY {
            let what = "close a rental of your own";
            not_own(records, org, by, &current, "renterEmail", what).await?;
        }
        if c.outcome == RentalOutcome::Damaged
            && (c.damage_claim.is_nan() || c.damage_claim <= 0.0)
        {
            return Err(one_error("damageClaim", "Enter what the damage costs."));
        }
        let s = settings_of(records, org).await?;
        let m = money::settle_rental(
            number(&current.values, "rentAmount"),
            number(&current.values, "depositAmount"),
            c.outcome,
            RentalRules {
                commission_pct: number(&s, "rentalCommissionPct"),
                deposit_refundable: flag(&s, "depositRefundable") != Some(false),
                rent_refundable_on_cancel: flag(&s, "rentRefundableOnCancel") != Some(false),
            },
            c.damage_claim,
        );
        let status = match c.outcome {
            RentalOutcome::Returned => "returned",
            RentalOutcome::Damaged => "damaged",
            RentalOutcome::Released => "released",
        };
        let notes = c.notes.trim();
        let mut set = obj(json!({
            "status": status,
            "damageClaim": m.damage_claim,
            "refundDue": m.refund_due,
            "ownerAmount": m.owner_amount,
            "commissionAmount": m.commission_amount,
            "refundStatus": if m.refund_due > 0.0 { "due" } else { "not-eligible" },
            "closedAt": rules::now_rfc3339(),
            "autoClosed": by == BY,
            "log": log_line(&current, by, if by == BY { "closed by itself" } else { status }, notes),
        }));
        if !notes.is_empty() {
            set.insert("notes".into(), json!(notes));
        }
        let saved = save(records, org, "rentals", &current, set, by).await?;
        // The rental is closed whatever happens here: the hourly round gives back what is still due.
        let saved = match give_back(records, org, by, saved.clone()).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(org, rental = id, error = %e.message, "deposit waits for the next round");
                saved
            }
        };
        Ok((saved, m))
    })
    .await?;
    tell(records, org, by, &saved, &m).await;
    Ok(json!({ "record": view(&saved), "money": m }))
}

// ---- The money back ----

async fn refunds_of(records: &Records, org: &str, id: &str) -> ApiResult<Vec<RecordView>> {
    let mine = obj(json!({ "rental": id }));
    let mut all = records.all(org, "refunds", &mine).await?;
    all.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    Ok(all)
}

/// Makes the refund of what a closed rental owes its renter, or finds the one it has. Only under the rental's lock.
async fn give_back(
    records: &Records,
    org: &str,
    by: &str,
    rental: RecordView,
) -> ApiResult<RecordView> {
    let v = &rental.values;
    let amount = number(v, "refundDue");
    if amount <= 0.0 || status_of(&rental) == "booked" {
        return Ok(rental);
    }
    let before = refunds_of(records, org, &rental.id).await?;
    if let Some(r) = before.iter().rfind(|r| status_of(r) != "dropped") {
        return follow(records, org, &rental, r).await;
    }
    // Each dropped one makes room for one more, and the same number is never used twice.
    let source = format!("{SOURCE}{}:{}", rental.id, before.len());
    let item = text(v, "item").unwrap_or_default();
    let reason = format!("Rental of {item}");
    let paid = match text(v, "payment") {
        Some(p) => records.get(org, "payments", &p).await?,
        None => None,
    };
    let paid =
        paid.filter(|p| p.deleted_at.is_none() && received(p) && free_to_refund(p) >= amount);
    let refund = if let Some(p) = paid {
        let ask = RefundRequest {
            amount,
            note: reason,
            kind: KIND.into(),
            ..RefundRequest::default()
        };
        let about = obj(json!({ "rental": rental.id }));
        payments::refund_as(records, org, by, &p.id, &ask, Some(source), about)
            .await?
            .1
    } else {
        let values = obj(json!({
            "reference": format!("RENT-{}", fresh_id()), "rental": rental.id, "customer": v.get("renter"),
            "customerEmail": v.get("renterEmail"), "kind": KIND, "amount": amount, "mode": "manual",
            "status": "requested", "attempts": 0, "reason": reason, "initiatedBy": by,
            "log": first_line(by, "asked", "The rental has no payment this much can go back to."),
        }));
        let values = rules::stamped("refunds", values, None);
        let actor = Actor::person(by);
        records
            .create(org, "refunds", &values, Some(source), &actor)
            .await?
    };
    follow(records, org, &rental, &refund).await
}

/// Writes on the rental how far its refund is.
async fn follow(
    records: &Records,
    org: &str,
    rental: &RecordView,
    refund: &RecordView,
) -> ApiResult<RecordView> {
    let f = &refund.values;
    let (to, back) = match status_of(refund).as_str() {
        "requested" | "processing" => ("in-payment", Value::Null),
        "refunded" => ("refunded", json!(number(f, "amount"))),
        _ => ("requires-review", Value::Null),
    };
    let reference = text(f, "gatewayRefundId").or_else(|| text(f, "reference"));
    let mut set =
        obj(json!({ "refundStatus": to, "refundedAmount": back, "refundReference": reference }));
    set.retain(|k, v| rental.values.get(k).unwrap_or(&Value::Null) != v);
    if set.is_empty() {
        return Ok(rental.clone());
    }
    save(records, org, "rentals", rental, set, BY).await
}

/// Finance's own news about a refund, when it is a rental's. The refund is read again, so late or repeated news does
/// no harm.
pub async fn on_refund(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !matches!(
        ev.kind.as_str(),
        "finance.refunds.created" | "finance.refunds.updated"
    ) {
        return Ok(());
    }
    let Some(id) = ev.data["values"]["rental"].as_str() else {
        return Ok(());
    };
    let org = ev.org_id.as_str();
    hold(records, org, &lock(id), async {
        let rental = records.get(org, "rentals", id).await?;
        let Some(rental) = rental.filter(|r| r.deleted_at.is_none()) else {
            return Ok(());
        };
        if let Some(last) = refunds_of(records, org, id).await?.last() {
            follow(records, org, &rental, last).await?;
        }
        Ok(())
    })
    .await
}

/// Asks again for the money back of a rental whose refund was dropped, or never made.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Again {}

pub async fn refund_again(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    _: &Again,
) -> ApiResult<Value> {
    hold(records, org, &lock(id), async {
        let rental = one(records, org, "rentals", id).await?;
        not_own(
            records,
            org,
            by,
            &rental,
            "renterEmail",
            "refund your own rental",
        )
        .await?;
        if status_of(&rental) == "booked" {
            return Err(refuse("Close the rental first."));
        }
        if number(&rental.values, "refundDue") <= 0.0 {
            return Err(refuse("This rental owes its renter nothing."));
        }
        let last = refunds_of(records, org, id).await?.pop();
        if last.is_some_and(|r| status_of(&r) != "dropped") {
            return Err(refuse(
                "This rental has its refund already. Go on with that one.",
            ));
        }
        let saved = give_back(records, org, by, rental).await?;
        Ok(json!({ "record": view(&saved) }))
    })
    .await
}

// ---- The payment and the photos ----

/// The payment a rental was paid with.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PaidWith {
    /// The payment's id; empty for none.
    pub payment: String,
}

pub async fn set_payment(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    p: &PaidWith,
) -> ApiResult<Value> {
    hold(records, org, &lock(id), async {
        let rental = one(records, org, "rentals", id).await?;
        let last = refunds_of(records, org, id).await?.pop();
        if last.is_some_and(|r| status_of(&r) != "dropped") {
            return Err(refuse(
                "Its money is on the way back, so the payment stays as it is.",
            ));
        }
        let wanted = p.payment.trim();
        let mut name = String::new();
        if !wanted.is_empty() {
            let found = records.get(org, "payments", wanted).await?;
            let found = found.filter(|p| p.deleted_at.is_none() && received(p));
            let why = "Choose a payment that was received.";
            let found = found.ok_or_else(|| one_error("payment", why))?;
            name = text(&found.values, "reference").unwrap_or_default();
        }
        let set = obj(json!({
            "payment": opt_text(wanted), "log": log_line(&rental, by, "payment chosen", &name),
        }));
        let saved = save(records, org, "rentals", &rental, set, by).await?;
        Ok(json!({ "record": view(&saved) }))
    })
    .await
}

/// Photos and papers of a rented item: how it went out, how it came back.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Photos {
    pub files: Vec<Value>,
    pub note: String,
}

/// Adds photos; what is there stays, since a claim may rest on it.
pub async fn add_photos(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    p: &Photos,
) -> ApiResult<Value> {
    let note = p.note.trim();
    let mut e = FieldErrors::new();
    if p.files.is_empty() {
        e.insert("files".into(), "Choose at least one photo.".into());
    }
    if note.chars().count() > 500 {
        e.insert("note".into(), "At most 500 characters.".into());
    }
    check(e)?;
    hold(records, org, &lock(id), async {
        let rental = one(records, org, "rentals", id).await?;
        let mut all = match rental.values.get("proof") {
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        all.extend(p.files.iter().cloned());
        let what = match p.files.len() {
            1 => "added a photo".to_owned(),
            n => format!("added {n} photos"),
        };
        let set = obj(json!({ "proof": all, "log": log_line(&rental, by, &what, note) }));
        let saved = save(records, org, "rentals", &rental, set, by)
            .await
            .map_err(|mut e| {
                // The form calls its field `files`.
                if let Some(("fields", Value::Object(f))) = &mut e.extra
                    && let Some(why) = f.remove("proof")
                {
                    f.insert("files".into(), why);
                }
                e
            })?;
        Ok(json!({ "record": view(&saved) }))
    })
    .await
}

// ---- One rental ----

/// The day a rental closes by itself; without a last day it never does.
fn releases_on(v: &Values, days: i64) -> Option<String> {
    Some(add_days(&text(v, "endDate")?, days))
}

/// Everything about one rental: its payment, its refunds and its story.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = one(records, org, "rentals", id).await?;
    let v = &r.values;
    let s = settings_of(records, org).await?;
    let payment = match text(v, "payment") {
        Some(p) => records.get(org, "payments", &p).await?,
        None => None,
    };
    let refunds = refunds_of(records, org, id).await?;
    let mut story = Vec::new();
    let lines = log_of(&r);
    if lines.is_empty() {
        let what = "Booked".to_owned();
        story.push(step(&r.created_at, "rental", what, &r.created_by, None));
    }
    let mut add = |lines: &[Value], about: &str, amount: Option<f64>| {
        for l in lines {
            let t = |k: &str| l[k].as_str().unwrap_or_default();
            let mut what = match about {
                "" => capital(t("action")),
                no => format!("Refund {no}: {}", t("action")),
            };
            if !t("note").is_empty() {
                what = format!("{what} ({})", t("note"));
            }
            story.push(step(t("at"), "rental", what, t("by"), amount));
        }
    };
    add(&lines, "", None);
    for f in &refunds {
        let no = text(&f.values, "reference").unwrap_or_default();
        add(&log_of(f), &no, Some(number(&f.values, "amount")));
    }
    let about = obj(json!({ "record": format!("rentals:{id}") }));
    for m in records.all(org, "alert-messages", &about).await? {
        let t = |k: &str| text(&m.values, k).unwrap_or_default();
        let what = format!("Email to {}: {} ({})", t("to"), t("subject"), t("status"));
        story.push(step(&m.created_at, "email", what, &m.created_by, None));
    }
    story.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    let releases = releases_on(v, whole(&s, "rentalAutoReleaseDays"));
    Ok(json!({
        "releasesOn": releases.filter(|_| status_of(&r) == "booked"), "terms": s.get("rentalTerms"),
        "payment": payment.as_ref().map(view), "refunds": refunds.iter().map(view).collect::<Vec<_>>(),
        "story": story, "record": view(&r),
    }))
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

// ---- Telling people ----

/// Tells the renter and the item's owner how the rental ended. It is closed already, so a notice that cannot be queued
/// is only logged.
async fn tell(records: &Records, org: &str, by: &str, r: &RecordView, m: &RentalMoney) {
    if let Err(e) = try_tell(records, org, by, r, m).await {
        tracing::warn!(org, rental = %r.id, error = %e.message, "nobody told about the rental");
    }
}

async fn try_tell(
    records: &Records,
    org: &str,
    by: &str,
    r: &RecordView,
    m: &RentalMoney,
) -> ApiResult<()> {
    let v = &r.values;
    let t = |k: &str| text(v, k).unwrap_or_default();
    let desk = invoices::desk(records, org).await?;
    let sum = |x: f64| cash(x, &desk.currency);
    let item = t("item");
    let what = match status_of(r).as_str() {
        "damaged" => format!("{item} came back damaged."),
        "released" => format!("The rental of {item} was cancelled."),
        _ => format!("The rental of {item} is finished."),
    };
    let mut renter = vec![what.clone()];
    if m.damage_claim > 0.0 {
        renter.push(format!(
            "{} of the deposit is kept for the damage.",
            sum(m.damage_claim)
        ));
    }
    renter.push(if m.refund_due > 0.0 {
        format!(
            "You get {} back. We will write again when it is sent.",
            sum(m.refund_due)
        )
    } else {
        "There is nothing to pay back.".into()
    });
    let mut owner = vec![what];
    if m.damage_claim > 0.0 {
        owner.push(format!("For the damage: {}", sum(m.damage_claim)));
    }
    owner.push(format!("Your share: {}", sum(m.owner_amount)));
    let subject = format!("Your rental of {item}");
    for (event, name, to, lines) in [
        ("rental-renter", t("renter"), t("renterEmail"), renter),
        ("rental-owner", t("owner"), t("ownerEmail"), owner),
    ] {
        // Payees are told when the organization has that on, like with every payout.
        if to.is_empty() || (event == "rental-owner" && !desk.docs.notify_payees) {
            continue;
        }
        let n = Notice {
            event,
            record: format!("rentals:{}", r.id),
            to: &to,
            subject: subject.clone(),
            body: letter(if name.is_empty() { &to } else { &name }, "", &lines, &desk),
            amount: None,
        };
        notices::queue(records, org, by, n, None).await?;
    }
    Ok(())
}

/// Emails the renter what they rented, what it costs and the terms.
pub async fn send_terms(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<Value> {
    let r = one(records, org, "rentals", id).await?;
    let t = |k: &str| text(&r.values, k).unwrap_or_default();
    let to = t("renterEmail");
    if to.is_empty() {
        return Err(refuse("This rental has no email address of its renter."));
    }
    let s = settings_of(records, org).await?;
    let desk = invoices::desk(records, org).await?;
    let sum = |k: &str| cash(number(&r.values, k), &desk.currency);
    let mut lines = vec![
        format!("Item: {}", t("item")),
        format!("From: {}", t("startDate")),
        format!("To: {}", t("endDate")),
        format!("Rent: {}", sum("rentAmount")),
        format!("Deposit: {}", sum("depositAmount")),
    ];
    lines.retain(|l| !l.ends_with(": "));
    if let Some(terms) = text(&s, "rentalTerms") {
        lines.push(String::new());
        lines.push(terms);
    }
    let name = t("renter");
    let n = Notice {
        event: "rental-renter",
        record: format!("rentals:{id}"),
        to: &to,
        subject: format!("You rented {}", t("item")),
        body: letter(if name.is_empty() { &to } else { &name }, "", &lines, &desk),
        amount: None,
    };
    if !notices::queue(records, org, by, n, Some(60)).await? {
        return Err(refuse("It went out a moment ago."));
    }
    Ok(json!({ "sent": true }))
}

// ---- By itself ----

/// Closes the rentals nobody closed some days after their last day, as if the item came back in good shape: until then
/// damage could be reported. Then it gives back what closed rentals still owe.
pub async fn sweep(records: &Records, org: &str) -> ApiResult<usize> {
    let s = settings_of(records, org).await?;
    let days = whole(&s, "rentalAutoReleaseDays").max(1);
    let today = rules::today();
    let booked = obj(json!({ "status": "booked" }));
    let mut done = 0;
    for r in records.all(org, "rentals", &booked).await? {
        if done == ROUND {
            break;
        }
        // Without a last day nobody knows when it should have been back.
        if !text(&r.values, "endDate").is_some_and(|d| add_days(&d, days) <= today) {
            continue;
        }
        let c = Close {
            outcome: RentalOutcome::Returned,
            damage_claim: 0.0,
            notes: String::new(),
        };
        match close(records, org, BY, &r.id, &c).await {
            Ok(_) => done += 1,
            Err(e) => {
                tracing::warn!(org, rental = %r.id, error = %e.message, "rental not closed by itself");
            }
        }
    }
    let due = obj(json!({ "refundStatus": "due" }));
    for r in records.all(org, "rentals", &due).await?.iter().take(ROUND) {
        let name = lock(&r.id);
        let again = hold(records, org, &name, async {
            let now = one(records, org, "rentals", &r.id).await?;
            give_back(records, org, BY, now).await
        });
        if let Err(e) = again.await {
            tracing::warn!(org, rental = %r.id, error = %e.message, "deposit not given back");
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> i64 {
        DateTime::parse_rfc3339_str(s).unwrap().timestamp_millis()
    }

    #[test]
    fn booking_closes_hours_before_the_start() {
        let exact = obj(json!({ "startDate": "2026-12-05", "pickUpAt": "2026-12-05T09:00:00Z" }));
        assert_eq!(closes_at(&exact, 2), Some(at("2026-12-05T07:00:00Z")));
        let day = obj(json!({ "startDate": "2026-12-05" }));
        assert_eq!(closes_at(&day, 2), Some(at("2026-12-05T22:00:00Z")));
        assert_eq!(closes_at(&day, 24), Some(at("2026-12-05T00:00:00Z")));
        assert_eq!(closes_at(&Values::new(), 2), None);
    }

    #[test]
    fn a_rental_closes_by_itself_after_its_last_day() {
        let v = obj(json!({ "startDate": "2026-12-01", "endDate": "2026-12-03" }));
        assert_eq!(releases_on(&v, 3).as_deref(), Some("2026-12-06"));
        assert_eq!(releases_on(&Values::new(), 3), None);
        assert_eq!(capital("booked"), "Booked");
        assert_eq!(capital(""), "");
    }
}
