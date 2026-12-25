//! What Finance's forms may send: the same limits and messages the pages check, enforced again here because these
//! are the decisions that move money. Each check answers the cleaned input, or the messages by field.

use crate::accounts::{self, Account};
use crate::money::{compensation_status, round2};
use portal_engine::calendar::{add_days, day_number, last_day_of, weekday};
use portal_engine::values::FieldErrors;
use regex::Regex;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

static TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([01]\d|2[0-3]):[0-5]\d$").expect("time"));

const SECONDS_A_DAY: u64 = 86_400;

fn since_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Today (UTC) as a day key.
pub fn today() -> String {
    add_days(
        "1970-01-01",
        i64::try_from(since_epoch() / SECONDS_A_DAY).unwrap_or(0),
    )
}

/// Now as RFC 3339 (UTC, whole seconds).
pub fn now_rfc3339() -> String {
    let secs = since_epoch();
    let rest = secs % SECONDS_A_DAY;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        today(),
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Text of a value, trimmed; None when absent or blank.
pub fn text(values: &Map<String, Value>, key: &str) -> Option<String> {
    values
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn number(values: &Map<String, Value>, key: &str) -> f64 {
    values
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
}

pub fn flag(values: &Map<String, Value>, key: &str) -> Option<bool> {
    values.get(key).and_then(Value::as_bool)
}

fn too_long(max: usize) -> String {
    format!("At most {max} characters.")
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// More than two decimal places is not a rupee amount.
fn has_paise_only(raw: &str) -> bool {
    raw.split_once('.').is_none_or(|(_, d)| d.len() <= 2)
}

/// A money amount typed as text: the number, or None when it is not one.
fn amount_of(raw: &str) -> Option<f64> {
    raw.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

pub fn is_day(s: &str) -> bool {
    day_number(s).is_some()
}

/// Whether `day` is a day key at most one day from `today`.
pub fn within_a_day(day: &str, today: &str) -> bool {
    matches!((day_number(day), day_number(today)), (Some(d), Some(t)) if (d - t).abs() <= 1)
}

/// The modules whose records say since when they have their status (`statusAt`), for the portals that follow money by
/// Finance's events.
const STAMPED: [&str; 9] = [
    "payments",
    "refunds",
    "failed-payments",
    "payouts",
    "withdrawals",
    "transfers",
    "payroll",
    "salaries",
    "rentals",
];

/// Values about to be saved, with the time their status became what it is (and, for a payment, the time it was paid
/// when nobody said).
pub fn stamped(
    module: &str,
    mut values: Map<String, Value>,
    before: Option<&Map<String, Value>>,
) -> Map<String, Value> {
    if !STAMPED.contains(&module) {
        return values;
    }
    let status = text(&values, "status");
    let kept = before
        .filter(|b| text(b, "status") == status)
        .and_then(|b| b.get("statusAt").cloned());
    values.insert(
        "statusAt".into(),
        kept.unwrap_or_else(|| json!(now_rfc3339())),
    );
    if module == "payouts" {
        // What the payee gets: what was approved, until then what was asked for.
        let net = ["approvedAmount", "amountRequested"]
            .iter()
            .find_map(|k| values.get(*k).filter(|n| n.is_number()));
        values.insert("net".into(), net.cloned().unwrap_or(Value::Null));
    }
    if module == "payments"
        && status.as_deref() == Some("success")
        && text(&values, "paidAt").is_none()
    {
        values.insert("paidAt".into(), json!(now_rfc3339()));
    }
    values
}

/// What is wrong with how a release of `amount` came about: `gross` less `commission` and `tax` is the amount. A
/// release may leave all three out; commission and tax alone say nothing.
pub fn split_problem(v: &Map<String, Value>, amount: f64) -> Option<(&'static str, &'static str)> {
    let part = |key: &str| v.get(key).and_then(Value::as_f64);
    for key in ["gross", "commission", "tax"] {
        if part(key).is_some_and(|n| !n.is_finite() || n < 0.0) {
            return Some((key, "Enter 0 or more."));
        }
    }
    let kept = part("commission").unwrap_or(0.0) + part("tax").unwrap_or(0.0);
    match part("gross") {
        None if kept > 0.0 => Some(("gross", "Enter what was earned before commission and tax.")),
        Some(g) if ((g - kept) * 100.0).round() != (amount * 100.0).round() => Some((
            "gross",
            "What was earned, less commission and tax, is not the amount.",
        )),
        _ => None,
    }
}

/// The day an approved payee is paid: partners and suppliers follow their payout cycle (at once, on a day of the
/// week, or at the end of the month); everyone else is paid at once.
pub fn payout_day(settings: &Map<String, Value>, payee_type: &str, today: &str) -> String {
    let mode = match payee_type {
        "partner" => text(settings, "partnerPayoutMode"),
        "supplier" => text(settings, "supplierPayoutMode"),
        _ => None,
    };
    let day = text(settings, "payoutDay").unwrap_or_else(|| "mon".into());
    cycle_day(mode.as_deref().unwrap_or_default(), &day, today)
}

/// The next day of a payout cycle: `day` of the week for "weekly", the last of the month for "month-end", today for
/// any other.
pub fn cycle_day(cycle: &str, day: &str, today: &str) -> String {
    match cycle {
        "weekly" => {
            let wanted = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
                .iter()
                .position(|d| *d == day);
            (0..7)
                .map(|n| add_days(today, n))
                .find(|d| weekday(d).map(|w| w as usize) == wanted)
                .unwrap_or_else(|| today.to_owned())
        }
        "month-end" => last_day_of(today.get(..7).unwrap_or_default()),
        _ => today.to_owned(),
    }
}

/// The shape every option key is stored in: FOOD_AND_BEVERAGE.
pub fn option_key(raw: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() {
            if gap && !out.is_empty() {
                out.push('_');
            }
            gap = false;
            out.push(c.to_ascii_uppercase());
        } else {
            gap = true;
        }
    }
    out.chars().take(60).collect()
}

// ---- Withdrawals ----

#[derive(Debug, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WithdrawalDecision {
    pub decision: String,
    pub approved_amount: String,
    pub reason: String,
    pub acknowledge_unverified_account: bool,
}

pub const MAX_REASON: usize = 500;

/// Reason for a rejection or partial approval (3 to 500 characters), an amount below the request for a partial one,
/// and an acknowledgement before money goes to an unverified account. Answers the values to save.
pub fn check_withdrawal(
    d: &WithdrawalDecision,
    requested: f64,
    verified: bool,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let reason = d.reason.trim();
    if !matches!(d.decision.as_str(), "approve" | "partial" | "reject") {
        e.insert(
            "decision".into(),
            "Choose approve, partial or reject.".into(),
        );
    }
    if chars(reason) > MAX_REASON {
        e.insert("reason".into(), too_long(MAX_REASON));
    } else if d.decision != "approve" && chars(reason) < 3 {
        e.insert("reason".into(), "Say why: the payee reads this.".into());
    }
    let mut approved = requested;
    if d.decision == "partial" {
        match amount_of(&d.approved_amount) {
            Some(a) if a >= 1.0 && !has_paise_only(&d.approved_amount) => {
                e.insert(
                    "approvedAmount".into(),
                    "Use at most two decimal places.".into(),
                );
                approved = a;
            }
            Some(a) if a >= 1.0 && a >= requested => {
                e.insert(
                    "approvedAmount".into(),
                    "A partial approval is less than what was asked for.".into(),
                );
            }
            Some(a) if a >= 1.0 => approved = a,
            _ => {
                e.insert(
                    "approvedAmount".into(),
                    "Enter the amount to approve (at least 1).".into(),
                );
            }
        }
    }
    if d.decision != "reject" && !verified && !d.acknowledge_unverified_account {
        e.insert(
            "acknowledgeUnverifiedAccount".into(),
            "Confirm you checked this account: it is not verified.".into(),
        );
    }
    if !e.is_empty() {
        return Err(e);
    }
    let (status, amount) = match d.decision.as_str() {
        "approve" => ("approved", json!(round2(requested))),
        "partial" => ("partially-approved", json!(round2(approved))),
        _ => ("rejected", Value::Null),
    };
    let mut out = Map::new();
    out.insert("status".into(), json!(status));
    out.insert("approvedAmount".into(), amount);
    out.insert(
        "decisionReason".into(),
        if reason.is_empty() || d.decision == "approve" {
            Value::Null
        } else {
            json!(reason)
        },
    );
    out.insert(
        "acknowledgedUnverified".into(),
        json!(d.decision != "reject" && d.acknowledge_unverified_account),
    );
    Ok(out)
}

// ---- Payment releases ----

#[derive(Debug, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ReleaseReview {
    pub status: String,
    pub approval_type: String,
    pub approved_amount: Option<f64>,
    pub approval_reason: String,
    pub funding_note: String,
}

pub const FUNDING_NOTE_MIN: usize = 10;
pub const FUNDING_NOTE_MAX: usize = 2000;

/// Approve (in full or in part) or reject. A rejection or partial release needs a reason; approving a release that
/// pays more than was collected needs a note saying who funds the difference.
pub fn check_release(
    r: &ReleaseReview,
    requested: f64,
    shortfall: f64,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let approved = r.status == "approved";
    if !matches!(r.status.as_str(), "approved" | "rejected") {
        e.insert("status".into(), "Choose approve or reject.".into());
    }
    if approved && !matches!(r.approval_type.as_str(), "full" | "partial") {
        e.insert(
            "approvalType".into(),
            "Choose a full or partial release.".into(),
        );
    }
    let partial = approved && r.approval_type == "partial";
    let amount = if partial {
        r.approved_amount
    } else {
        Some(requested)
    };
    match amount {
        None => {
            e.insert(
                "approvedAmount".into(),
                "Approved amount is required.".into(),
            );
        }
        Some(a) if !(0.0..=requested).contains(&a) => {
            e.insert(
                "approvedAmount".into(),
                "Cannot exceed the requested amount.".into(),
            );
        }
        _ => {}
    }
    let reason = r.approval_reason.trim();
    if chars(reason) > 1000 {
        e.insert("approvalReason".into(), too_long(1000));
    } else if (!approved || partial) && reason.is_empty() {
        e.insert("approvalReason".into(), "A reason is required.".into());
    }
    let note = r.funding_note.trim();
    if chars(note) > FUNDING_NOTE_MAX {
        e.insert(
            "fundingNote".into(),
            format!("Keep the funding note under {FUNDING_NOTE_MAX} characters."),
        );
    } else if approved && shortfall > 0.0 && chars(note) < FUNDING_NOTE_MIN {
        e.insert(
            "fundingNote".into(),
            format!("Say who funds the shortfall (at least {FUNDING_NOTE_MIN} characters)."),
        );
    }
    if !e.is_empty() {
        return Err(e);
    }
    let mut out = Map::new();
    out.insert("status".into(), json!(r.status));
    out.insert(
        "approvalType".into(),
        if approved {
            json!(r.approval_type)
        } else {
            Value::Null
        },
    );
    out.insert(
        "approvedAmount".into(),
        if approved {
            json!(round2(amount.unwrap_or(requested)))
        } else {
            Value::Null
        },
    );
    out.insert(
        "approvalReason".into(),
        if reason.is_empty() {
            Value::Null
        } else {
            json!(reason)
        },
    );
    out.insert(
        "fundingNote".into(),
        if approved && !note.is_empty() {
            json!(note)
        } else {
            Value::Null
        },
    );
    Ok(out)
}

// ---- Send money ----

pub const TRANSFER_CATEGORIES: [&str; 5] =
    ["salary", "refund", "reimbursement", "adjustment", "other"];

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct TransferInput {
    pub request_id: String,
    pub recipient: String,
    pub recipient_email: String,
    /// A withdrawal record whose account is verified, or empty for an account typed in here.
    pub account_id: String,
    pub method: String,
    pub account_holder: String,
    pub account_number: String,
    pub account_number_confirm: String,
    pub ifsc: String,
    pub upi_id: String,
    pub acknowledge_custom: bool,
    pub amount: String,
    pub category: String,
    pub reason: String,
    pub notes: String,
    pub supporting_reference: String,
    pub supporting_url: String,
}

/// The Send Money form. The destination is a verified account, or one typed in here (twice for the number) that
/// Finance confirms they checked. Answers the transfer's values.
pub fn check_transfer(
    t: &TransferInput,
    verified: Option<&Account>,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let recipient = t.recipient.trim();
    if recipient.is_empty() {
        e.insert("recipient".into(), "Choose who receives the money.".into());
    } else if chars(recipient) > 120 {
        e.insert("recipient".into(), too_long(120));
    }
    let email = t.recipient_email.trim();
    if !email.is_empty() && !(email.contains('@') && email.contains('.')) {
        e.insert("recipientEmail".into(), "Enter a valid email.".into());
    }
    match amount_of(&t.amount) {
        Some(a) if a >= 1.0 && has_paise_only(t.amount.trim()) => {}
        Some(a) if a >= 1.0 => {
            e.insert("amount".into(), "Use at most two decimal places.".into());
        }
        _ => {
            e.insert("amount".into(), "Enter an amount of at least 1.".into());
        }
    }
    if !TRANSFER_CATEGORIES.contains(&t.category.as_str()) {
        e.insert("category".into(), "Choose a category.".into());
    }
    let reason = t.reason.trim();
    if chars(reason) < 3 {
        e.insert("reason".into(), "Say why this money is sent.".into());
    } else if chars(reason) > 300 {
        e.insert("reason".into(), too_long(300));
    }
    if chars(t.notes.trim()) > 1000 {
        e.insert("notes".into(), too_long(1000));
    }
    if chars(t.supporting_reference.trim()) > 120 {
        e.insert("supportingReference".into(), too_long(120));
    }
    let url = t.supporting_url.trim();
    if !url.is_empty() && !(url.starts_with("https://") || url.starts_with("http://")) {
        e.insert(
            "supportingUrl".into(),
            "Enter a link starting with https://".into(),
        );
    }
    let request_id = t.request_id.trim();
    if request_id.is_empty() || chars(request_id) > 80 {
        e.insert("requestId".into(), "Reload the form and try again.".into());
    }
    let account = match verified {
        Some(a) => a.clone(),
        None => {
            if !t.account_id.trim().is_empty() {
                e.insert(
                    "accountId".into(),
                    "That account is not a verified one any more.".into(),
                );
            }
            custom_account(t, &mut e)
        }
    };
    if !e.is_empty() {
        return Err(e);
    }
    let mut v = Map::new();
    v.insert("recipient".into(), json!(recipient));
    v.insert(
        "recipientEmail".into(),
        if email.is_empty() {
            Value::Null
        } else {
            json!(email)
        },
    );
    v.insert("category".into(), json!(t.category));
    v.insert(
        "amount".into(),
        json!(round2(amount_of(&t.amount).unwrap_or(0.0))),
    );
    v.insert("method".into(), json!(account.method));
    let opt = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
    v.insert("accountHolder".into(), opt(&account.holder));
    v.insert("accountNumber".into(), opt(&account.number));
    v.insert("ifsc".into(), opt(&account.ifsc));
    v.insert("upiId".into(), opt(&account.upi));
    v.insert("customAccount".into(), json!(verified.is_none()));
    v.insert("reason".into(), json!(reason));
    v.insert("notes".into(), opt(t.notes.trim()));
    v.insert(
        "supportingReference".into(),
        opt(t.supporting_reference.trim()),
    );
    v.insert("supportingUrl".into(), opt(url));
    v.insert("requestId".into(), json!(request_id));
    v.insert("status".into(), json!("queued"));
    Ok(v)
}

fn custom_account(t: &TransferInput, e: &mut FieldErrors) -> Account {
    if !t.acknowledge_custom {
        e.insert(
            "acknowledgeCustom".into(),
            "Confirm you checked this account with the recipient.".into(),
        );
    }
    let account = accounts::tidy(&Account {
        method: t.method.clone(),
        holder: t.account_holder.clone(),
        number: t.account_number.clone(),
        ifsc: t.ifsc.clone(),
        upi: t.upi_id.clone(),
    });
    let wrong = accounts::problems(&account);
    if account.method != "upi"
        && !wrong.contains_key("accountNumber")
        && account.number != accounts::plain(&t.account_number_confirm)
    {
        e.insert(
            "accountNumberConfirm".into(),
            "The two account numbers do not match.".into(),
        );
    }
    e.extend(wrong);
    account
}

// ---- Payroll ----

pub const RELEASE_AHEAD_DAYS: i64 = 60;
pub const PAYROLL_NOTE_MAX: usize = 500;

/// A pay date from today up to 60 days ahead, and an optional note.
pub fn check_payroll_release(pay_on: &str, note: &str, today: &str) -> FieldErrors {
    let mut e = FieldErrors::new();
    match (day_number(pay_on), day_number(today)) {
        (None, _) | (_, None) => {
            e.insert("payOn".into(), "Pick a pay date.".into());
        }
        (Some(d), Some(t)) if d < t => {
            e.insert("payOn".into(), "The pay date cannot be in the past.".into());
        }
        (Some(d), Some(t)) if d - t > RELEASE_AHEAD_DAYS => {
            e.insert(
                "payOn".into(),
                format!("Pick a date within {RELEASE_AHEAD_DAYS} days."),
            );
        }
        _ => {}
    }
    if chars(note.trim()) > PAYROLL_NOTE_MAX {
        e.insert("note".into(), too_long(PAYROLL_NOTE_MAX));
    }
    e
}

/// A note that is required (sending a run back, rejecting a claim): present and not too long.
pub fn required_note(note: &str, max: usize, missing: &str) -> FieldErrors {
    let mut e = FieldErrors::new();
    let n = chars(note.trim());
    if n == 0 {
        e.insert("note".into(), missing.into());
    } else if n > max {
        e.insert("note".into(), too_long(max));
    }
    e
}

// ---- Failed payments and refunds ----

/// Approving only unlocks the refund, so its note is optional; a rejection, or closing a case with nothing to refund,
/// reaches the customer as the reason and needs one.
pub fn check_failed_review(decision: &str, note: &str, refundable: bool) -> FieldErrors {
    let mut e = FieldErrors::new();
    if !matches!(decision, "approved" | "rejected") {
        e.insert("decision".into(), "Choose approve or reject.".into());
    }
    let n = chars(note.trim());
    if n > 1000 {
        e.insert("note".into(), too_long(1000));
    } else if n == 0 && (!refundable || decision == "rejected") {
        e.insert("note".into(), "Add a note: the customer reads it.".into());
    }
    e
}

/// A refund moves money out, so it never goes without a reason (3 to 500 characters).
pub fn check_refund_note(note: &str) -> FieldErrors {
    let mut e = FieldErrors::new();
    let n = chars(note.trim());
    if n < 3 {
        e.insert("note".into(), "Say why this is refunded.".into());
    } else if n > 500 {
        e.insert("note".into(), too_long(500));
    }
    e
}

// ---- Ledger ----

#[derive(Debug, Deserialize, Default, Clone, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct LedgerInput {
    pub description: String,
    pub date: String,
    pub category: String,
    pub amount: f64,
    pub vendor: String,
    pub payment_method: String,
    pub reference: String,
    pub attachment: Value,
    pub related_type: String,
    pub related_to: String,
    /// The record of another portal it is linked to, as `ledger_records` names it (`deal:…`). Empty for a name only.
    pub related_record: String,
    pub paid_by: String,
    pub compensation_method: String,
    pub compensated_amount: f64,
    pub compensation_date: String,
    pub compensation_reference: String,
    pub compensation_rejected: bool,
    /// A cost centre key from Expense settings.
    pub cost_centre: String,
    /// Only for a supplier's bill: the day it is to be paid, `YYYY-MM-DD`.
    pub due_date: String,
}

/// One refund received against a ledger expense.
#[derive(Debug, Deserialize, serde::Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRefund {
    pub id: String,
    pub date: String,
    pub amount: f64,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub at: String,
}

pub fn refunds_of(values: &Map<String, Value>) -> Vec<LedgerRefund> {
    text(values, "refunds")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn refund_total(refunds: &[LedgerRefund]) -> f64 {
    round2(refunds.iter().map(|r| r.amount).sum())
}

/// A ledger expense to store: option keys normalized, the compensation status worked out from the money (only a
/// rejection is stated), and the net after refunds.
pub fn check_ledger(
    input: &LedgerInput,
    refunds: &[LedgerRefund],
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let amount = round2(input.amount);
    if amount.is_nan() || amount <= 0.0 {
        e.insert("amount".into(), "Enter an amount greater than 0.".into());
    }
    if !is_day(input.date.trim()) {
        e.insert("date".into(), "Pick a spend date.".into());
    }
    let description = input.description.trim();
    if description.is_empty() {
        e.insert("description".into(), "Say what it was for.".into());
    }
    for (key, value, max) in [
        ("description", description, 1000),
        ("vendor", input.vendor.trim(), 200),
        ("reference", input.reference.trim(), 200),
        ("relatedTo", input.related_to.trim(), 200),
        ("paidBy", input.paid_by.trim(), 200),
        (
            "compensationReference",
            input.compensation_reference.trim(),
            200,
        ),
    ] {
        if chars(value) > max {
            e.insert(key.into(), too_long(max));
        }
    }
    let category = option_key(&input.category);
    if category.is_empty() {
        e.insert("category".into(), "Pick a category.".into());
    }
    let method = option_key(&input.payment_method);
    if method.is_empty() {
        e.insert("paymentMethod".into(), "Pick a payment method.".into());
    }
    let related_type = option_key(&input.related_type);
    if !related_type.is_empty() && input.related_to.trim().is_empty() {
        e.insert("relatedTo".into(), "Say which one it was spent on.".into());
    }
    let compensated = round2(input.compensated_amount.max(0.0));
    if compensated > amount && amount > 0.0 {
        e.insert(
            "compensatedAmount".into(),
            "Cannot be more than the expense.".into(),
        );
    }
    let refunded = refund_total(refunds);
    if amount > 0.0 && amount < refunded {
        e.insert(
            "amount".into(),
            "Cannot be less than the refunds already recorded.".into(),
        );
    }
    let due = input.due_date.trim();
    if !due.is_empty() {
        if !is_day(due) || due < input.date.trim() {
            e.insert(
                "dueDate".into(),
                "Pick a day on or after the bill's own day.".into(),
            );
        }
        if input.vendor.trim().is_empty() {
            e.insert("vendor".into(), "Say who sent the bill.".into());
        }
    }
    let comp_date = input.compensation_date.trim();
    if !comp_date.is_empty() && !is_day(comp_date) {
        e.insert("compensationDate".into(), "Pick a valid date.".into());
    }
    if !e.is_empty() {
        return Err(e);
    }
    let opt = |s: &str| {
        if s.trim().is_empty() {
            Value::Null
        } else {
            json!(s.trim())
        }
    };
    let mut v = Map::new();
    v.insert("description".into(), json!(description));
    v.insert("date".into(), json!(input.date.trim()));
    v.insert("category".into(), json!(category));
    v.insert("amount".into(), json!(amount));
    v.insert("vendor".into(), opt(&input.vendor));
    v.insert("paymentMethod".into(), json!(method));
    v.insert("reference".into(), opt(&input.reference));
    v.insert("attachment".into(), input.attachment.clone());
    v.insert("relatedType".into(), opt(&related_type));
    v.insert(
        "relatedTo".into(),
        if related_type.is_empty() {
            Value::Null
        } else {
            opt(&input.related_to)
        },
    );
    v.insert("paidBy".into(), opt(&input.paid_by));
    v.extend(ledger_money(
        amount,
        compensated,
        input.compensation_rejected,
        refunds,
    ));
    v.insert(
        "compensationMethod".into(),
        opt(&option_key(&input.compensation_method)),
    );
    v.insert("compensationDate".into(), opt(comp_date));
    v.insert(
        "compensationReference".into(),
        opt(&input.compensation_reference),
    );
    v.insert("costCentre".into(), opt(&option_key(&input.cost_centre)));
    v.insert("dueDate".into(), opt(due));
    if due.is_empty() {
        v.insert("billStatus".into(), Value::Null);
        v.insert("billPaidOn".into(), Value::Null);
    } else {
        // Nobody paid a bill out of their own pocket, so there is nothing to give back.
        v.extend(ledger_money(amount, 0.0, true, refunds));
        v.insert("pendingCompensation".into(), json!(0.0));
    }
    Ok(v)
}

/// The figures a ledger expense derives from its amounts.
pub fn ledger_money(
    amount: f64,
    compensated: f64,
    rejected: bool,
    refunds: &[LedgerRefund],
) -> Map<String, Value> {
    let compensated = compensated.min(amount).max(0.0);
    let refunded = refund_total(refunds);
    let mut v = Map::new();
    v.insert(
        "compensationStatus".into(),
        json!(compensation_status(amount, compensated, rejected)),
    );
    v.insert("compensatedAmount".into(), json!(round2(compensated)));
    v.insert(
        "pendingCompensation".into(),
        json!(round2((amount - compensated).max(0.0))),
    );
    v.insert(
        "refunds".into(),
        if refunds.is_empty() {
            Value::Null
        } else {
            json!(serde_json::to_string(refunds).unwrap_or_default())
        },
    );
    v.insert("refundTotal".into(), json!(refunded));
    v.insert("netAmount".into(), json!(round2(amount - refunded)));
    v
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RefundInput {
    pub date: String,
    pub amount: f64,
    pub note: String,
}

/// A refund received: more than 0, no more than what is left of the expense, on a real date, a short note.
pub fn check_ledger_refund(r: &RefundInput, amount: f64, refunds: &[LedgerRefund]) -> FieldErrors {
    let mut e = FieldErrors::new();
    let value = round2(r.amount);
    if value.is_nan() || value <= 0.0 {
        e.insert(
            "amount".into(),
            "Refund amount must be greater than 0.".into(),
        );
    } else if value > round2(amount - refund_total(refunds)) {
        e.insert(
            "amount".into(),
            "Refund cannot exceed the remaining expense amount.".into(),
        );
    }
    if !is_day(r.date.trim()) {
        e.insert("date".into(), "Enter a valid refund date.".into());
    }
    if chars(r.note.trim()) > 300 {
        e.insert("note".into(), too_long(300));
    }
    e
}

// ---- Settings ----

fn pct_in(v: &Map<String, Value>, key: &str, max: f64, e: &mut FieldErrors) {
    if let Some(raw) = v.get(key) {
        match raw.as_f64() {
            Some(n) if (0.0..=max).contains(&n) => {}
            _ => {
                e.insert(key.into(), format!("Enter a percentage from 0 to {max}."));
            }
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn whole_in(v: &Map<String, Value>, key: &str, min: i64, max: i64, e: &mut FieldErrors) {
    if let Some(raw) = v.get(key) {
        let ok = raw
            .as_f64()
            .is_some_and(|n| n.fract() == 0.0 && n >= min as f64 && n <= max as f64);
        if !ok {
            e.insert(
                key.into(),
                format!("Enter a whole number from {min} to {max}."),
            );
        }
    }
}

/// What a price holds already; the rest goes on top of it.
pub const PRICE_INCLUDES: [&str; 4] = ["both", "tax", "commission", "none"];
pub const MAX_MIN_WITHDRAWAL: i64 = 1_000_000;

/// The keys each settings page may save, and their bounds. Unknown keys are refused.
pub fn check_settings(v: &Map<String, Value>) -> FieldErrors {
    const ALLOWED: [&str; 31] = [
        "taxKind",
        "priceIncludes",
        "taxName",
        "gstRegistered",
        "gstin",
        "gstPct",
        "platformFeePct",
        "partnerCommissionPct",
        "supplierCommissionPct",
        "productCommissionPct",
        "channelCutPct",
        "cancellationDeductionPct",
        "minWithdrawalPartner",
        "minWithdrawalSupplier",
        "minWithdrawalAffiliate",
        "minWithdrawalContractor",
        "partnerPayoutMode",
        "supplierPayoutMode",
        "payoutDay",
        "payoutTime",
        "payoutsTo",
        "rentalsEnabled",
        "rentalCommissionPct",
        "rentalCutoffHours",
        "rentalAutoReleaseDays",
        "rentRefundableOnCancel",
        "depositRefundable",
        "rentalTerms",
        "cashInBank",
        "fixedExpensesMonthly",
        "adSpend",
    ];
    let mut e = FieldErrors::new();
    for key in v.keys() {
        if !ALLOWED.contains(&key.as_str()) {
            e.insert(key.clone(), "Not a setting.".into());
        }
    }
    pct_in(v, "gstPct", 50.0, &mut e);
    pct_in(v, "platformFeePct", 30.0, &mut e);
    for key in [
        "partnerCommissionPct",
        "supplierCommissionPct",
        "cancellationDeductionPct",
        "rentalCommissionPct",
    ] {
        pct_in(v, key, 100.0, &mut e);
    }
    pct_in(v, "productCommissionPct", 50.0, &mut e);
    pct_in(v, "channelCutPct", 10.0, &mut e);
    for key in [
        "minWithdrawalPartner",
        "minWithdrawalSupplier",
        "minWithdrawalAffiliate",
        "minWithdrawalContractor",
    ] {
        whole_in(v, key, 0, MAX_MIN_WITHDRAWAL, &mut e);
    }
    whole_in(v, "rentalCutoffHours", 0, 168, &mut e);
    whole_in(v, "rentalAutoReleaseDays", 1, 60, &mut e);
    for key in ["cashInBank", "fixedExpensesMonthly", "adSpend"] {
        if v.get(key)
            .is_some_and(|n| !n.as_f64().is_some_and(|n| n >= 0.0))
        {
            e.insert(key.into(), "Enter an amount of 0 or more.".into());
        }
    }
    for key in ["partnerPayoutMode", "supplierPayoutMode"] {
        if v.get(key)
            .is_some_and(|m| !matches!(m.as_str(), Some("immediate" | "weekly" | "month-end")))
        {
            e.insert(key.into(), "Choose when payouts go out.".into());
        }
    }
    if v.get("priceIncludes")
        .is_some_and(|p| !p.as_str().is_some_and(|p| PRICE_INCLUDES.contains(&p)))
    {
        e.insert(
            "priceIncludes".into(),
            "Choose what a price includes.".into(),
        );
    }
    if v.get("payoutDay").is_some_and(|d| {
        !matches!(
            d.as_str(),
            Some("mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun")
        )
    }) {
        e.insert("payoutDay".into(), "Choose a day of the week.".into());
    }
    if v.get("payoutsTo")
        .is_some_and(|t| !matches!(t.as_str(), Some("bank" | "wallet")))
    {
        e.insert(
            "payoutsTo".into(),
            "Choose where approved money goes.".into(),
        );
    }
    if v.get("payoutTime")
        .is_some_and(|t| !t.as_str().is_some_and(|t| TIME.is_match(t)))
    {
        e.insert(
            "payoutTime".into(),
            "Use a 24-hour time, like 18:00.".into(),
        );
    }
    if v.get("rentalTerms")
        .and_then(Value::as_str)
        .is_some_and(|t| chars(t) > 50_000)
    {
        e.insert("rentalTerms".into(), "The terms are too long.".into());
    }
    e
}

/// What a finance setting is until someone saves it.
pub fn setting_defaults() -> Map<String, Value> {
    let v = json!({
        "name": "Finance settings",
        "taxKind": null, "priceIncludes": "both", "gstRegistered": false, "gstin": null, "gstPct": 18, "platformFeePct": 5, "partnerCommissionPct": 10,
        "supplierCommissionPct": 10, "productCommissionPct": 5, "channelCutPct": 3, "cancellationDeductionPct": 0,
        "minWithdrawalPartner": 1000, "minWithdrawalSupplier": 1000, "minWithdrawalAffiliate": 1000, "minWithdrawalContractor": 1000,
        "partnerPayoutMode": "immediate", "supplierPayoutMode": "immediate", "payoutDay": "mon", "payoutTime": "18:00", "payoutsTo": "bank",
        "rentalsEnabled": true, "rentalCommissionPct": 10, "rentalCutoffHours": 2, "rentalAutoReleaseDays": 3,
        "rentRefundableOnCancel": true, "depositRefundable": true, "rentalTerms": null,
        "cashInBank": 0, "fixedExpensesMonthly": 0, "adSpend": 0
    });
    v.as_object().cloned().unwrap_or_default()
}

/// Saved settings over the defaults (a value never saved, or saved empty, reads as its default).
pub fn effective_settings(saved: Option<&Map<String, Value>>) -> Map<String, Value> {
    let mut out = setting_defaults();
    if let Some(s) = saved {
        for (k, v) in s {
            if !v.is_null() {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    out
}

/// The minimum withdrawal for a payee type, from the settings.
pub fn minimum_for(settings: &Map<String, Value>, payee_type: &str) -> f64 {
    let key = match payee_type {
        "supplier" => "minWithdrawalSupplier",
        "affiliate" => "minWithdrawalAffiliate",
        "contractor" => "minWithdrawalContractor",
        _ => "minWithdrawalPartner",
    };
    number(settings, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(d: &str, amount: &str, reason: &str, ack: bool) -> WithdrawalDecision {
        WithdrawalDecision {
            decision: d.into(),
            approved_amount: amount.into(),
            reason: reason.into(),
            acknowledge_unverified_account: ack,
        }
    }

    #[test]
    fn a_status_keeps_its_time_until_it_changes() {
        let v = |s: Value| s.as_object().unwrap().clone();
        let old = v(json!({ "status": "queued", "statusAt": "2026-01-01T00:00:00Z" }));
        let same = stamped("transfers", v(json!({ "status": "queued" })), Some(&old));
        assert_eq!(same["statusAt"], "2026-01-01T00:00:00Z");
        let moved = stamped("transfers", v(json!({ "status": "paid" })), Some(&old));
        assert_ne!(moved["statusAt"], "2026-01-01T00:00:00Z");
        assert!(moved.get("paidAt").is_none());
        let paid = stamped("payments", v(json!({ "status": "success" })), None);
        assert!(paid["paidAt"].is_string());
        let other = stamped("ledger", v(json!({ "status": "paid" })), None);
        assert!(other.get("statusAt").is_none());
    }

    #[test]
    fn payouts_follow_the_payee_cycle() {
        let s = json!({ "partnerPayoutMode": "weekly", "supplierPayoutMode": "month-end", "payoutDay": "fri" });
        let s = s.as_object().unwrap();
        // 2026-12-19 is a Saturday.
        assert_eq!(payout_day(s, "partner", "2026-12-19"), "2026-12-25");
        assert_eq!(payout_day(s, "partner", "2026-12-25"), "2026-12-25");
        assert_eq!(payout_day(s, "supplier", "2026-12-19"), "2026-12-31");
        assert_eq!(payout_day(s, "contractor", "2026-12-19"), "2026-12-19");
        let odd = json!({ "partnerPayoutMode": "weekly", "payoutDay": "someday" });
        assert_eq!(
            payout_day(odd.as_object().unwrap(), "partner", "2026-12-19"),
            "2026-12-19"
        );
    }

    #[test]
    fn a_withdrawal_approval_pays_what_was_asked() {
        let v = check_withdrawal(&decision("approve", "", "", false), 2500.0, true).unwrap();
        assert_eq!(v["status"], "approved");
        assert_eq!(v["approvedAmount"], 2500.0);
        assert_eq!(v["decisionReason"], Value::Null);
    }

    #[test]
    fn a_rejection_or_partial_needs_a_reason_and_a_smaller_amount() {
        let e = check_withdrawal(&decision("reject", "", "no", false), 2500.0, true).unwrap_err();
        assert_eq!(e["reason"], "Say why: the payee reads this.");
        let e = check_withdrawal(
            &decision("partial", "2500", "Half now", true),
            2500.0,
            false,
        )
        .unwrap_err();
        assert_eq!(
            e["approvedAmount"],
            "A partial approval is less than what was asked for."
        );
        let e = check_withdrawal(
            &decision("partial", "100.555", "Half now", true),
            2500.0,
            true,
        )
        .unwrap_err();
        assert_eq!(e["approvedAmount"], "Use at most two decimal places.");
        let e = check_withdrawal(&decision("partial", "0", "Half now", true), 2500.0, true)
            .unwrap_err();
        assert!(e.contains_key("approvedAmount"));
        let v = check_withdrawal(
            &decision("partial", "1200.50", "Half now", true),
            2500.0,
            true,
        )
        .unwrap();
        assert_eq!(v["status"], "partially-approved");
        assert_eq!(v["approvedAmount"], 1200.5);
        assert!(
            check_withdrawal(&decision("reject", "", &"x".repeat(501), false), 1.0, true)
                .unwrap_err()
                .contains_key("reason")
        );
    }

    #[test]
    fn an_unverified_account_needs_an_acknowledgement_unless_rejected() {
        let e = check_withdrawal(&decision("approve", "", "", false), 100.0, false).unwrap_err();
        assert!(e.contains_key("acknowledgeUnverifiedAccount"));
        assert!(check_withdrawal(&decision("approve", "", "", true), 100.0, false).is_ok());
        assert!(
            check_withdrawal(&decision("reject", "", "Wrong bank", false), 100.0, false).is_ok()
        );
    }

    fn review(
        status: &str,
        kind: &str,
        amount: Option<f64>,
        reason: &str,
        note: &str,
    ) -> ReleaseReview {
        ReleaseReview {
            status: status.into(),
            approval_type: kind.into(),
            approved_amount: amount,
            approval_reason: reason.into(),
            funding_note: note.into(),
        }
    }

    #[test]
    fn a_release_review_follows_the_rules() {
        let full = check_release(&review("approved", "full", None, "", ""), 5000.0, 0.0).unwrap();
        assert_eq!(full["approvedAmount"], 5000.0);
        let e = check_release(
            &review("approved", "partial", Some(6000.0), "Some", ""),
            5000.0,
            0.0,
        )
        .unwrap_err();
        assert_eq!(e["approvedAmount"], "Cannot exceed the requested amount.");
        let e = check_release(
            &review("approved", "partial", Some(3000.0), "", ""),
            5000.0,
            0.0,
        )
        .unwrap_err();
        assert_eq!(e["approvalReason"], "A reason is required.");
        let e = check_release(&review("rejected", "full", None, "", ""), 5000.0, 0.0).unwrap_err();
        assert!(e.contains_key("approvalReason"));
        let rejected = check_release(
            &review("rejected", "full", None, "Bill missing", ""),
            5000.0,
            0.0,
        )
        .unwrap();
        assert_eq!(rejected["approvedAmount"], Value::Null);
    }

    #[test]
    fn approving_a_shortfall_needs_a_funding_note() {
        let e = check_release(
            &review("approved", "full", None, "", "short"),
            5000.0,
            800.0,
        )
        .unwrap_err();
        assert_eq!(
            e["fundingNote"],
            "Say who funds the shortfall (at least 10 characters)."
        );
        let ok = check_release(
            &review("approved", "full", None, "", "Marketing budget covers it"),
            5000.0,
            800.0,
        )
        .unwrap();
        assert_eq!(ok["fundingNote"], "Marketing budget covers it");
        assert!(
            check_release(
                &review("rejected", "full", None, "Too much", ""),
                5000.0,
                800.0
            )
            .is_ok()
        );
    }

    fn transfer() -> TransferInput {
        TransferInput {
            request_id: "req-1".into(),
            recipient: "Ravi Kumar".into(),
            method: "imps".into(),
            account_holder: "Ravi Kumar".into(),
            account_number: "123456789012".into(),
            account_number_confirm: "123456789012".into(),
            ifsc: "hdfc0001234".into(),
            acknowledge_custom: true,
            amount: "1500".into(),
            category: "reimbursement".into(),
            reason: "Conference travel".into(),
            ..TransferInput::default()
        }
    }

    #[test]
    fn a_typed_account_is_checked_twice_and_acknowledged() {
        let v = check_transfer(&transfer(), None).unwrap();
        assert_eq!(v["ifsc"], "HDFC0001234");
        assert_eq!(v["customAccount"], true);
        assert_eq!(v["status"], "queued");
        let e = check_transfer(
            &TransferInput {
                account_number_confirm: "123456789013".into(),
                acknowledge_custom: false,
                ..transfer()
            },
            None,
        )
        .unwrap_err();
        assert_eq!(
            e["accountNumberConfirm"],
            "The two account numbers do not match."
        );
        assert!(e.contains_key("acknowledgeCustom"));
        let e = check_transfer(
            &TransferInput {
                method: "upi".into(),
                upi_id: "nope".into(),
                ..transfer()
            },
            None,
        )
        .unwrap_err();
        assert!(e.contains_key("upiId"));
        let upi = check_transfer(
            &TransferInput {
                method: "upi".into(),
                upi_id: "ravi@okbank".into(),
                ..transfer()
            },
            None,
        )
        .unwrap();
        assert_eq!(upi["accountNumber"], Value::Null);
    }

    #[test]
    fn a_transfer_needs_an_amount_a_reason_and_a_category() {
        let e = check_transfer(
            &TransferInput {
                amount: "0.5".into(),
                reason: "x".into(),
                category: "gift".into(),
                supporting_url: "ftp://x".into(),
                ..transfer()
            },
            None,
        )
        .unwrap_err();
        assert!(
            e.contains_key("amount")
                && e.contains_key("reason")
                && e.contains_key("category")
                && e.contains_key("supportingUrl")
        );
        let e = check_transfer(
            &TransferInput {
                amount: "10.123".into(),
                ..transfer()
            },
            None,
        )
        .unwrap_err();
        assert_eq!(e["amount"], "Use at most two decimal places.");
        let verified = Account {
            method: "neft".into(),
            holder: "Ravi".into(),
            number: "99999999".into(),
            ifsc: "SBIN0000001".into(),
            upi: String::new(),
        };
        let v = check_transfer(
            &TransferInput {
                acknowledge_custom: false,
                account_number: String::new(),
                ..transfer()
            },
            Some(&verified),
        )
        .unwrap();
        assert_eq!(v["customAccount"], false);
        assert_eq!(v["accountNumber"], "99999999");
    }

    #[test]
    fn payroll_pays_from_today_up_to_sixty_days_ahead() {
        assert!(check_payroll_release("2026-12-12", "", "2026-12-12").is_empty());
        assert!(check_payroll_release("2027-02-10", "", "2026-12-12").is_empty());
        assert_eq!(
            check_payroll_release("2026-12-11", "", "2026-12-12")["payOn"],
            "The pay date cannot be in the past."
        );
        assert!(check_payroll_release("2027-02-11", "", "2026-12-12").contains_key("payOn"));
        assert!(check_payroll_release("soon", "", "2026-12-12").contains_key("payOn"));
        assert!(
            check_payroll_release("2026-12-12", &"x".repeat(501), "2026-12-12")
                .contains_key("note")
        );
        assert!(required_note("  ", 500, "Say why").contains_key("note"));
        assert!(required_note("Fix the held salaries", 500, "Say why").is_empty());
    }

    #[test]
    fn a_viewer_date_is_trusted_only_near_the_server_date() {
        assert!(within_a_day("2026-12-11", "2026-12-12"));
        assert!(within_a_day("2026-12-13", "2026-12-12"));
        assert!(!within_a_day("2026-12-10", "2026-12-12"));
        assert!(!within_a_day("soon", "2026-12-12"));
    }

    #[test]
    fn failed_payment_notes() {
        assert!(check_failed_review("approved", "", true).is_empty());
        assert!(check_failed_review("rejected", "", true).contains_key("note"));
        assert!(check_failed_review("approved", "", false).contains_key("note"));
        assert!(check_failed_review("maybe", "x", true).contains_key("decision"));
        assert!(check_refund_note("ok").contains_key("note"));
        assert!(check_refund_note("Duplicate charge").is_empty());
    }

    fn ledger() -> LedgerInput {
        LedgerInput {
            description: "Team offsite lunch".into(),
            date: "2026-12-01".into(),
            category: "Food & Beverage".into(),
            amount: 1000.0,
            payment_method: "bank transfer".into(),
            ..LedgerInput::default()
        }
    }

    #[test]
    fn a_ledger_expense_derives_its_status() {
        let v = check_ledger(&ledger(), &[]).unwrap();
        assert_eq!(v["category"], "FOOD_BEVERAGE");
        assert_eq!(v["paymentMethod"], "BANK_TRANSFER");
        assert_eq!(v["compensationStatus"], "pending");
        assert_eq!(v["netAmount"], 1000.0);
        let part = check_ledger(
            &LedgerInput {
                compensated_amount: 400.0,
                ..ledger()
            },
            &[],
        )
        .unwrap();
        assert_eq!(part["compensationStatus"], "partial");
        assert_eq!(part["pendingCompensation"], 600.0);
        let rejected = check_ledger(
            &LedgerInput {
                compensation_rejected: true,
                ..ledger()
            },
            &[],
        )
        .unwrap();
        assert_eq!(rejected["compensationStatus"], "rejected");
    }

    #[test]
    fn a_ledger_expense_is_checked() {
        let e = check_ledger(
            &LedgerInput {
                amount: 0.0,
                date: "x".into(),
                category: " ".into(),
                ..ledger()
            },
            &[],
        )
        .unwrap_err();
        assert!(e.contains_key("amount") && e.contains_key("date") && e.contains_key("category"));
        let e = check_ledger(
            &LedgerInput {
                compensated_amount: 1200.0,
                ..ledger()
            },
            &[],
        )
        .unwrap_err();
        assert_eq!(e["compensatedAmount"], "Cannot be more than the expense.");
        let e = check_ledger(
            &LedgerInput {
                related_type: "client".into(),
                ..ledger()
            },
            &[],
        )
        .unwrap_err();
        assert!(e.contains_key("relatedTo"));
        let refunds = vec![LedgerRefund {
            id: "r".into(),
            date: "2026-12-02".into(),
            amount: 700.0,
            note: String::new(),
            at: String::new(),
        }];
        let e = check_ledger(
            &LedgerInput {
                amount: 500.0,
                ..ledger()
            },
            &refunds,
        )
        .unwrap_err();
        assert_eq!(
            e["amount"],
            "Cannot be less than the refunds already recorded."
        );
        let v = check_ledger(&ledger(), &refunds).unwrap();
        assert_eq!(v["refundTotal"], 700.0);
        assert_eq!(v["netAmount"], 300.0);
    }

    #[test]
    fn refunds_never_exceed_what_is_left() {
        let one = vec![LedgerRefund {
            id: "r".into(),
            date: "2026-12-02".into(),
            amount: 700.0,
            note: String::new(),
            at: String::new(),
        }];
        let r = |amount: f64| RefundInput {
            date: "2026-12-03".into(),
            amount,
            note: String::new(),
        };
        assert!(check_ledger_refund(&r(300.0), 1000.0, &one).is_empty());
        assert_eq!(
            check_ledger_refund(&r(300.01), 1000.0, &one)["amount"],
            "Refund cannot exceed the remaining expense amount."
        );
        assert!(check_ledger_refund(&r(0.0), 1000.0, &one).contains_key("amount"));
        assert!(
            check_ledger_refund(
                &RefundInput {
                    date: "never".into(),
                    ..r(1.0)
                },
                1000.0,
                &one
            )
            .contains_key("date")
        );
    }

    #[test]
    fn option_keys_are_upper_snake() {
        assert_eq!(option_key("Food & Beverage"), "FOOD_BEVERAGE");
        assert_eq!(option_key("  bank transfer "), "BANK_TRANSFER");
        assert_eq!(option_key("UPI"), "UPI");
        assert_eq!(option_key("--"), "");
    }

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn settings_have_bounds() {
        assert!(
            check_settings(&map(
                json!({ "gstPct": 18, "platformFeePct": 5, "channelCutPct": 3 })
            ))
            .is_empty()
        );
        let e = check_settings(&map(
            json!({ "gstPct": 51, "platformFeePct": 31, "channelCutPct": 11, "bogus": 1 }),
        ));
        assert!(
            e.contains_key("gstPct")
                && e.contains_key("platformFeePct")
                && e.contains_key("channelCutPct")
                && e.contains_key("bogus")
        );
        let e = check_settings(&map(
            json!({ "minWithdrawalPartner": 10.5, "rentalCutoffHours": 169, "rentalAutoReleaseDays": 0, "payoutTime": "25:00", "payoutDay": "funday" }),
        ));
        assert_eq!(e.len(), 5);
        assert!(
            check_settings(&map(json!({ "minWithdrawalPartner": 1_000_001 })))
                .contains_key("minWithdrawalPartner")
        );
    }

    #[test]
    fn defaults_fill_what_was_never_saved() {
        let saved = map(json!({ "gstPct": 12, "platformFeePct": null }));
        let s = effective_settings(Some(&saved));
        assert_eq!(s["gstPct"], 12);
        assert_eq!(s["platformFeePct"], 5);
        assert!((minimum_for(&s, "supplier") - 1000.0).abs() < f64::EPSILON);
    }
}
