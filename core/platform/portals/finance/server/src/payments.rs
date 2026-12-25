//! Money in, read and given back: the totals and the PDF of the payment log, the page of one payment with its story,
//! receipts, the search that finds a payment by any of its references, and refunds from asked to done.

use crate::documents::{Desk, Paper, Party, Sum, sum_paper};
use crate::invoices::{self, MONEY_LOCK, desk, free_of, matches_of};
use crate::locks::hold;
use crate::money::round2;
use crate::notices::{self, Notice, letter};
use crate::pdf::{self, Align};
use crate::routes::{
    check, day_of, fresh_id, log_line, obj, one, one_error, opt_text, refuse, save, status_of,
};
use crate::rules::{self, number, text};
use futures::TryStreamExt;
use mongodb::bson::{Document, Regex, doc};
use portal_engine::error::ApiResult;
use portal_engine::links::NewLink;
use portal_engine::money::money;
use portal_engine::records::{Actor, ListQuery, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// What a refund of a failed-payment case is made from: `finance.failed-payments:<case id>`.
pub const CASE: &str = "finance.failed-payments:";
/// The public page of a payment's receipt.
pub const RECEIPT: &str = "receipt";
/// The most payments one PDF lists.
const PDF_ROWS: usize = 2000;
const SCAN: i64 = 50_000;

/// Which payments of the log: the same filters as the list on screen.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LogQuery {
    /// Words of the reference, customer, email or description.
    pub q: String,
    /// pending, success, failed, partially-refunded or refunded.
    pub status: String,
    pub method: String,
    /// First day, `YYYY-MM-DD`.
    pub from: String,
    /// Last day, `YYYY-MM-DD`.
    pub to: String,
}

/// The day a payment belongs to: when it was paid, or when it was saved.
fn paid_day(r: &RecordView) -> String {
    day_of(&r.values, "paidAt")
        .unwrap_or_else(|| r.created_at.get(..10).unwrap_or_default().to_owned())
}

async fn chosen(records: &Records, org: &str, q: &LogQuery) -> ApiResult<Vec<RecordView>> {
    let filters = [("status", &q.status), ("method", &q.method)]
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (k.to_owned(), v.clone()))
        .collect();
    let query = ListQuery {
        q: Some(q.q.clone()),
        filters,
        ..ListQuery::default()
    };
    let filter = Records::list_filter(records.module("payments")?, org, &query)?;
    let rows: Vec<Document> = records
        .coll("payments")
        .find(filter)
        .sort(doc! { "createdAt": -1, "_id": -1 })
        .limit(SCAN)
        .await?
        .try_collect()
        .await?;
    let mut out: Vec<RecordView> = rows
        .iter()
        .map(RecordView::from_doc)
        .filter(|r| {
            let day = paid_day(r);
            (!rules::is_day(&q.from) || day >= q.from) && (!rules::is_day(&q.to) || day <= q.to)
        })
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(paid_day(r)));
    Ok(out)
}

pub(crate) fn received(r: &RecordView) -> bool {
    matches!(
        status_of(r).as_str(),
        "success" | "partially-refunded" | "refunded"
    )
}

/// What the chosen payments add up to.
fn add_up(rows: &[RecordView]) -> Value {
    let sum = |pick: &dyn Fn(&RecordView) -> bool, key: &str| {
        let some: Vec<f64> = rows
            .iter()
            .filter(|r| pick(r))
            .map(|r| number(&r.values, key))
            .collect();
        (some.len(), round2(some.iter().sum()))
    };
    let (count, total) = sum(&received, "total");
    let (_, refunded) = sum(&received, "refundedAmount");
    let refunds = rows
        .iter()
        .filter(|r| number(&r.values, "refundedAmount") > 0.0)
        .count();
    let waiting = sum(&|r| status_of(r) == "pending", "total");
    let failed = sum(&|r| status_of(r) == "failed", "total");
    json!({
        "received": { "count": count, "total": total },
        "refunded": { "count": refunds, "total": refunded },
        "net": round2(total - refunded),
        "pending": { "count": waiting.0, "total": waiting.1 },
        "failed": { "count": failed.0, "total": failed.1 },
    })
}

pub async fn summary(records: &Records, org: &str, q: &LogQuery) -> ApiResult<Value> {
    Ok(add_up(&chosen(records, org, q).await?))
}

/// The label of an option of a payments field.
fn label(records: &Records, org: &str, field: &str, value: &str) -> String {
    let def = records.def_for(org);
    def.modules
        .iter()
        .find(|m| m.id == "payments")
        .and_then(|m| m.field(field))
        .and_then(|f| f.options.iter().find(|o| o.value == value))
        .map_or_else(|| value.to_owned(), |o| o.label.clone())
}

pub async fn log_pdf(records: &Records, org: &str, q: &LogQuery) -> ApiResult<Vec<u8>> {
    let rows = chosen(records, org, q).await?;
    let desk = desk(records, org).await?;
    let cash = |n: f64| money(n, &desk.currency);
    let sums = add_up(&rows);
    let total = |k: &str| cash(sums[k]["total"].as_f64().unwrap_or(0.0));
    let mut facts = vec![format!("{}: {} payments", desk.business(), rows.len())];
    if !q.from.is_empty() || !q.to.is_empty() {
        facts.push(format!("From {} to {}", q.from, q.to));
    }
    facts.push(format!(
        "Received {}, refunded {}, net {}",
        total("received"),
        total("refunded"),
        cash(sums["net"].as_f64().unwrap_or(0.0))
    ));
    if rows.len() > PDF_ROWS {
        facts.push(format!(
            "Only the first {PDF_ROWS} are listed. Choose fewer days for the rest."
        ));
    }
    let lines: Vec<Vec<String>> = rows
        .iter()
        .take(PDF_ROWS)
        .map(|r| {
            let t = |k: &str| text(&r.values, k).unwrap_or_default();
            vec![
                paid_day(r),
                t("reference"),
                t("customer"),
                label(records, org, "method", &t("method")),
                label(records, org, "status", &t("status")),
                cash(number(&r.values, "total")),
                cash(number(&r.values, "refundedAmount")),
            ]
        })
        .collect();
    let columns = [
        ("Date", 70.0, Align::Left),
        ("Payment", 150.0, Align::Left),
        ("Customer", 170.0, Align::Left),
        ("Method", 90.0, Align::Left),
        ("Status", 100.0, Align::Left),
        ("Total", 90.0, Align::Right),
        ("Refunded", 90.0, Align::Right),
    ];
    Ok(pdf::table("Payments", &facts, &columns, &lines))
}

// ---- Receipts ----

pub async fn receipt(records: &Records, org: &str, desk: &Desk, payment: &str) -> ApiResult<Paper> {
    let r = one(records, org, "payments", payment).await?;
    if !received(&r) {
        return Err(refuse("Only money that was received has a receipt."));
    }
    let v = &r.values;
    let t = |k: &str| text(v, k).unwrap_or_default();
    let what = text(v, "description").unwrap_or_else(|| "Payment received".into());
    let mut paper = sum_paper(
        desk,
        RECEIPT,
        Party {
            name: t("customer"),
            email: t("customerEmail"),
            ..Party::default()
        },
        &Sum {
            number: &t("reference"),
            day: &paid_day(&r),
            what: &what,
            amount: number(v, "total"),
        },
    );
    paper.reference = t("bankReference");
    let back = number(v, "refundedAmount");
    if back > 0.0 {
        paper.notes = format!("Of this, {} was refunded.", money(back, &desk.currency));
    }
    Ok(paper)
}

/// Emails the customer a receipt; false when there is no address or one went out a moment ago.
pub async fn send_receipt(
    records: &Records,
    org: &str,
    by: &str,
    r: &RecordView,
) -> ApiResult<bool> {
    let v = &r.values;
    let Some(to) = text(v, "customerEmail") else {
        return Ok(false);
    };
    let desk = desk(records, org).await?;
    let reference = text(v, "reference").unwrap_or_default();
    receipt(records, org, &desk, &r.id).await?;
    let link = records
        .links()
        .create(org, NewLink::new(RECEIPT, &r.id, by))
        .await?;
    let total = number(v, "total");
    let lines = [
        format!(
            "We received your payment of {}.",
            money(total, &desk.currency)
        ),
        format!("Payment: {reference}"),
        format!("Your receipt: {}", link.url.as_deref().unwrap_or_default()),
    ];
    let note = desk.docs.template(RECEIPT, &desk.tax).note;
    let name = text(v, "customer").unwrap_or_default();
    let n = Notice {
        event: "receipt",
        record: format!("payments:{}", r.id),
        to: &to,
        subject: format!("Receipt {reference} from {}", desk.business()),
        body: letter(&name, &note, &lines, &desk),
        amount: Some(total),
    };
    notices::queue(records, org, by, n, Some(60)).await
}

// ---- One payment and its story ----

pub(crate) fn step(at: &str, kind: &str, what: String, by: &str, amount: Option<f64>) -> Value {
    json!({ "at": at, "kind": kind, "what": what, "by": by, "amount": amount })
}

pub(crate) fn log_of(r: &RecordView) -> Vec<Value> {
    text(&r.values, "log")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// A payment with everything that happened to it: invoices it pays, refunds, failed-payment cases and emails, and
/// one time line of it all.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = one(records, org, "payments", id).await?;
    let v = &r.values;
    let paid_at = text(v, "paidAt").unwrap_or_else(|| r.created_at.clone());
    let mut story = Vec::new();
    match status_of(&r).as_str() {
        "failed" => {
            let tries = number(v, "attempts");
            let mut what = "The payment failed".to_owned();
            if let Some(why) = text(v, "error") {
                what = format!("{what}: {why}");
            }
            if tries > 1.0 {
                what = format!("{what} ({tries} tries)");
            }
            story.push(step(&paid_at, "failed", what, "", Some(number(v, "total"))));
        }
        "pending" => story.push(step(
            &r.created_at,
            "pending",
            "The payment started".into(),
            "",
            Some(number(v, "total")),
        )),
        _ => story.push(step(
            &paid_at,
            "paid",
            "Money received".into(),
            "",
            Some(number(v, "total")),
        )),
    }
    let matches = matches_of(records, org, "payment", id).await?;
    let mut on = Vec::new();
    for m in &matches {
        let Some(i) = records.get(org, "invoices", &m.invoice).await? else {
            continue;
        };
        let no = text(&i.values, "number").unwrap_or_default();
        let amount = crate::billing::major(m.amount);
        on.push(json!({ "id": i.id, "number": no, "amount": amount, "status": status_of(&i) }));
        let what = format!("Matched to invoice {no}");
        story.push(step(&m.at, "invoice", what, &m.by, Some(amount)));
    }
    let mine = obj(json!({ "payment": id }));
    let refunds = records.all(org, "refunds", &mine).await?;
    for f in &refunds {
        let no = text(&f.values, "reference").unwrap_or_default();
        let amount = Some(number(&f.values, "amount"));
        let by = text(&f.values, "initiatedBy").unwrap_or_default();
        let what = format!("Refund {no} asked");
        story.push(step(&f.created_at, "refund", what, &by, amount));
        for l in log_of(f).iter().skip(1) {
            let s = |k: &str| l[k].as_str().unwrap_or_default();
            let mut what = format!("Refund {no}: {}", s("action"));
            if !s("note").is_empty() {
                what = format!("{what} ({})", s("note"));
            }
            story.push(step(s("at"), "refund", what, s("by"), amount));
        }
    }
    let cases = records.all(org, "failed-payments", &mine).await?;
    for c in &cases {
        let amount = Some(number(&c.values, "amount"));
        let what = "The customer asked about a failed payment".to_owned();
        story.push(step(&c.created_at, "case", what, "", amount));
        if let Some(at) = text(&c.values, "decidedAt") {
            let by = text(&c.values, "decidedBy").unwrap_or_default();
            let what = format!("The case is {}", status_of(c));
            story.push(step(&at, "case", what, &by, None));
        }
    }
    let about = obj(json!({ "record": format!("payments:{id}") }));
    for m in records.all(org, "alert-messages", &about).await? {
        let t = |k: &str| text(&m.values, k).unwrap_or_default();
        let what = format!("Email to {}: {} ({})", t("to"), t("subject"), t("status"));
        story.push(step(&m.created_at, "email", what, &m.created_by, None));
    }
    story.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    let order = match text(v, "gatewayOrderId")
        .filter(|_| text(v, "gateway").as_deref() == Some(crate::intake::SHOP))
    {
        Some(n) => crate::orders::numbered(records, org, &n).await?,
        None => None,
    };
    Ok(json!({
        "order": order.as_ref().map(crate::orders::shown),
        "record": r, "free": crate::billing::major(free_of(&r, &matches)), "invoices": on, "refunds": refunds,
        "cases": cases, "story": story, "progress": crate::steps::of(records, org, &r).await?,
        "asked": crate::gateway::asked(records, org, id).await?,
    }))
}

/// Where a reference may be written, by module.
const REFERENCES: &[(&str, &[&str])] = &[
    (
        "payments",
        &[
            "reference",
            "gatewayOrderId",
            "gatewayPaymentId",
            "bankReference",
            "customerEmail",
        ],
    ),
    ("invoices", &["number", "reference", "customerEmail"]),
    (
        "refunds",
        &["reference", "gatewayRefundId", "customerEmail"],
    ),
    (
        "failed-payments",
        &["refundReference", "ticketNo", "customerEmail"],
    ),
    ("payouts", &["payoutReference", "payeeEmail"]),
    ("withdrawals", &["utr", "payeeEmail"]),
    (
        "transfers",
        &["utr", "supportingReference", "recipientEmail"],
    ),
    ("expenses", &["paymentReference"]),
    ("ledger", &["reference", "compensationReference"]),
];

/// Finds money by a payment id, order id, invoice number, bank reference or email address, exactly as written (big
/// or small letters): the story of up to ten payments, and every other record that carries it.
pub async fn trace(records: &Records, org: &str, q: &str) -> ApiResult<Value> {
    let q = q.trim();
    if !(3..=200).contains(&q.chars().count()) {
        return Err(one_error("q", "Enter at least 3 characters."));
    }
    let exact = Regex {
        pattern: format!("^{}$", regex::escape(q)),
        options: "i".into(),
    };
    let mut payments: Vec<String> = Vec::new();
    let mut others = Vec::new();
    for (module, keys) in REFERENCES {
        let ors: Vec<Document> = keys
            .iter()
            .map(|k| doc! { format!("values.{k}"): exact.clone() })
            .collect();
        let found: Vec<Document> = records
            .coll(module)
            .find(doc! { "orgId": org, "deletedAt": null, "$or": ors })
            .sort(doc! { "createdAt": -1 })
            .limit(50)
            .await?
            .try_collect()
            .await?;
        for r in found.iter().map(RecordView::from_doc) {
            match *module {
                "payments" => payments.push(r.id.clone()),
                "invoices" => payments.extend(
                    matches_of(records, org, "invoice", &r.id)
                        .await?
                        .into_iter()
                        .map(|m| m.payment),
                ),
                _ => payments.extend(text(&r.values, "payment")),
            }
            if *module != "payments" {
                others.push(row_of(records, module, &r));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    payments.retain(|p| seen.insert(p.clone()));
    let more = payments.len().saturating_sub(10);
    let mut stories = Vec::new();
    for p in payments.iter().take(10) {
        // A payment deleted since does not stop the search.
        if let Ok(d) = detail(records, org, p).await {
            stories.push(d);
        }
    }
    Ok(json!({ "payments": stories, "more": more, "others": others }))
}

fn row_of(records: &Records, module: &str, r: &RecordView) -> Value {
    let v = &r.values;
    let first = |keys: &[&str]| keys.iter().find_map(|k| text(v, k));
    let title = records
        .module(module)
        .ok()
        .and_then(|m| text(v, &m.title_field));
    json!({
        "module": module, "id": r.id, "title": title, "status": first(&["status", "compensationStatus"]),
        "amount": v.get("amount").or_else(|| v.get("approvedAmount").filter(|a| !a.is_null())).or_else(|| v.get("amountRequested")),
        "day": first(&["date", "issueDate"]).unwrap_or_else(|| r.created_at.get(..10).unwrap_or_default().to_owned()),
        "reference": first(&["number", "utr", "payoutReference", "paymentReference", "refundReference", "reference"]),
    })
}

// ---- Refunds ----

/// Money to give back on a payment.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RefundRequest {
    /// The same id again saves nothing new: give each refund its own.
    pub request_id: String,
    pub amount: f64,
    /// Why, 5 characters or more.
    pub note: String,
    /// to-source (the default), bank-transfer, upi, cash or manual.
    pub mode: String,
    /// order (the default), cancellation, goodwill or other.
    pub kind: String,
    /// For a cancellation: what of the payment is cancelled; 0 for all that is left. What is not given back of it is
    /// kept as the deduction.
    pub cancelled: f64,
}

/// How a refund was worked out, kept with it: what was cancelled, what the rule keeps, what was kept, and the refund's
/// share of the payment's price, fee and tax.
fn breakdown(payment: &RecordView, r: &RefundRequest, left: f64, rule: f64) -> Value {
    use crate::billing::{major, minor};
    let v = &payment.values;
    let amount = minor(r.amount);
    let cancelled = match (r.kind.as_str(), minor(r.cancelled)) {
        ("cancellation", 0) => minor(left),
        ("cancellation", some) => some,
        _ => amount,
    };
    let total = minor(number(v, "total")).max(1);
    let share = |key: &str| major(minor(number(v, key)) * amount / total);
    let parts = [share("subtotal"), share("fee"), share("tax")];
    let known = parts.iter().any(|p| *p > 0.0);
    json!({
        "paid": number(v, "total"), "before": number(v, "refundedAmount"), "cancelled": major(cancelled),
        "rulePct": if r.kind == "cancellation" { rule } else { 0.0 },
        "kept": major(cancelled - amount), "back": major(amount),
        "price": parts[0], "fee": parts[1], "tax": parts[2], "known": known,
    })
}

/// The breakdown kept with a refund; null for one made before it was kept.
pub fn breakdown_of(r: &RecordView) -> Value {
    text(&r.values, "breakdown")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PlanQuery {
    /// What of the payment is cancelled; 0 for all that is left.
    pub cancelled: f64,
}

/// What a cancellation of a payment (or of a part of it) gives back by the organization's rule.
pub async fn cancellation_plan(
    records: &Records,
    org: &str,
    id: &str,
    q: &PlanQuery,
) -> ApiResult<Value> {
    let p = one(records, org, "payments", id).await?;
    let left = free_to_refund(&p);
    let rule = rule_pct(records, org).await?;
    let cancelled = if q.cancelled > 0.0 {
        q.cancelled.min(left)
    } else {
        left
    };
    let kept = round2(cancelled * rule / 100.0);
    let r = RefundRequest {
        amount: round2(cancelled - kept),
        kind: "cancellation".into(),
        cancelled,
        ..RefundRequest::default()
    };
    Ok(json!({ "left": left, "breakdown": breakdown(&p, &r, left, rule) }))
}

async fn rule_pct(records: &Records, org: &str) -> ApiResult<f64> {
    let s = crate::routes::settings_of(records, org).await?;
    Ok(number(&s, "cancellationDeductionPct"))
}

pub(crate) fn free_to_refund(p: &RecordView) -> f64 {
    round2(number(&p.values, "total") - number(&p.values, "refundedAmount"))
}

/// One refund's page: how it was worked out, its payment, the other refunds of that payment, the shop order it is
/// for, and since when it waits.
pub async fn refund_detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = one(records, org, "refunds", id).await?;
    let payment = match text(&r.values, "payment") {
        Some(p) => records.get(org, "payments", &p).await?,
        None => None,
    };
    let mut others = Vec::new();
    let mut order = Value::Null;
    if let Some(p) = &payment {
        let mine = obj(json!({ "payment": p.id }));
        others = records.all(org, "refunds", &mine).await?;
        others.retain(|o| o.id != r.id);
        let number = text(&p.values, "gatewayOrderId").unwrap_or_default();
        if let Some(d) = crate::orders::numbered(records, org, &number).await? {
            order = crate::orders::facts(&d);
        }
    }
    let open = matches!(status_of(&r).as_str(), "requested" | "processing");
    let since = text(&r.values, "statusAt").unwrap_or_else(|| r.created_at.clone());
    let limit = portal_engine::calendar::add_days(&rules::today(), -crate::orders::STUCK_DAYS);
    let stuck = open && since.get(..10).unwrap_or_default() <= limit.as_str();
    Ok(json!({
        "breakdown": breakdown_of(&r), "payment": payment, "others": others, "order": order,
        "stuckSince": if stuck { json!(since) } else { Value::Null }, "record": r,
    }))
}

/// Asks for a refund on a payment: takes the amount off the payment at once, so it is never given back twice.
pub async fn refund(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    r: &RefundRequest,
) -> ApiResult<(RecordView, RecordView)> {
    let request = r.request_id.trim();
    let source = (!request.is_empty()).then(|| format!("finance.request:{request}"));
    refund_as(records, org, by, id, r, source, Map::new()).await
}

/// What a person may ask a refund for; the other kinds come with what they are about.
const KINDS: [&str; 4] = ["order", "cancellation", "goodwill", "other"];

/// The same with the source it is known by, so asking again answers the same refund, and `more` of its values.
pub async fn refund_as(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    r: &RefundRequest,
    source: Option<String>,
    more: Map<String, Value>,
) -> ApiResult<(RecordView, RecordView)> {
    hold(records, org, MONEY_LOCK, async {
        let payment = one(records, org, "payments", id).await?;
        if let Some(s) = &source
            && let Some(done) = records.find_by_source(org, "refunds", s).await?
        {
            return Ok((payment, done));
        }
        if !matches!(
            status_of(&payment).as_str(),
            "success" | "partially-refunded"
        ) {
            return Err(refuse("Only a successful payment can be refunded."));
        }
        let total = number(&payment.values, "total");
        let refunded = number(&payment.values, "refundedAmount");
        let left = free_to_refund(&payment);
        let amount = round2(r.amount);
        let rule = rule_pct(records, org).await?;
        let mut e = rules::check_refund_note(&r.note);
        if r.cancelled < 0.0 || (r.cancelled > 0.0 && (r.cancelled < amount || round2(r.cancelled) > left)) {
            e.insert(
                "cancelled".into(),
                format!("From what goes back up to the {left:.2} that is left."),
            );
        }
        if amount.is_nan() || amount <= 0.0 {
            e.insert("amount".into(), "Enter an amount greater than 0.".into());
        } else if amount > left {
            e.insert(
                "amount".into(),
                format!("At most {left:.2} is left to refund."),
            );
        }
        let mode = if r.mode.is_empty() { "to-source" } else { &r.mode };
        if !["to-source", "bank-transfer", "upi", "cash", "manual"].contains(&mode) {
            e.insert("mode".into(), "Choose how the money goes back.".into());
        }
        let kind = if r.kind.is_empty() { "order" } else { &r.kind };
        if more.is_empty() && !KINDS.contains(&kind) {
            e.insert("kind".into(), "Choose what the refund is for.".into());
        }
        check(e)?;
        let reference = text(&payment.values, "reference").unwrap_or_default();
        let mut values = obj(json!({
            "reference": format!("{reference}-R{}", fresh_id()),
            "payment": payment.id, "paymentReference": reference,
            "customer": payment.values.get("customer"),
            "customerEmail": payment.values.get("customerEmail"),
            "kind": kind, "orderTotal": total, "amount": amount, "mode": mode, "status": "requested", "attempts": 0,
            "reason": r.note.trim(), "initiatedBy": by, "breakdown": breakdown(&payment, r, left, rule).to_string(),
            "log": json!([{ "at": rules::now_rfc3339(), "by": by, "action": "asked", "note": r.note.trim() }]).to_string(),
        }));
        values.extend(more);
        let refund = records
            .create(
                org,
                "refunds",
                &rules::stamped("refunds", values, None),
                source.clone(),
                &Actor::person(by),
            )
            .await?;
        let saved = save(
            records,
            org,
            "payments",
            &payment,
            refunded_values(total, round2(refunded + amount)),
            by,
        )
        .await?;
        Ok((saved, refund))
    })
    .await
}

pub(crate) fn refunded_values(total: f64, refunded: f64) -> Map<String, Value> {
    let status = if refunded <= 0.0 {
        "success"
    } else if refunded >= total {
        "refunded"
    } else {
        "partially-refunded"
    };
    obj(json!({ "refundedAmount": refunded, "status": status }))
}

/// What happened to a refund.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RefundStep {
    /// processing (sent, or sent again after it failed), refunded, failed, or dropped (it will not be paid).
    pub outcome: String,
    /// The gateway's or bank's reference.
    pub reference: String,
    /// Why, for failed and dropped.
    pub note: String,
}

/// Moves a refund on. A dropped refund gives its amount back to the payment; a finished one tells the customer.
pub async fn refund_step(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    s: &RefundStep,
) -> ApiResult<RecordView> {
    let saved = hold(records, org, MONEY_LOCK, async {
        let current = one(records, org, "refunds", id).await?;
        crate::gateway::free(records, org, by, "refunds", id).await?;
        let status = status_of(&current);
        let attempts = number(&current.values, "attempts");
        let reference = s.reference.trim();
        let mut set = match (s.outcome.as_str(), status.as_str()) {
            ("processing", "requested" | "failed") => {
                obj(json!({ "status": "processing", "attempts": attempts + 1.0, "error": null }))
            }
            ("refunded", "requested" | "processing") => obj(json!({
                "status": "refunded", "attempts": attempts.max(1.0), "refundedAt": rules::now_rfc3339(), "error": null,
            })),
            ("failed", "requested" | "processing") | ("dropped", "requested" | "failed") => {
                check(rules::required_note(&s.note, 500, "Say what went wrong."))?;
                obj(json!({ "status": s.outcome, "error": s.note.trim() }))
            }
            _ => {
                return Err(refuse(format!(
                    "A refund that is {status} cannot be marked {}.",
                    s.outcome
                )));
            }
        };
        if !reference.is_empty() {
            set.insert("gatewayRefundId".into(), opt_text(reference));
        }
        let note = if s.note.trim().is_empty() {
            reference
        } else {
            s.note.trim()
        };
        set.insert("log".into(), log_line(&current, by, &s.outcome, note));
        let saved = save(records, org, "refunds", &current, set, by).await?;
        if let (Some(payment), "dropped") = (text(&saved.values, "payment"), s.outcome.as_str()) {
            let p = one(records, org, "payments", &payment).await?;
            let left = round2(number(&p.values, "refundedAmount") - number(&saved.values, "amount"));
            let set = refunded_values(number(&p.values, "total"), left.max(0.0));
            save(records, org, "payments", &p, set, by).await?;
        }
        Ok(saved)
    })
    .await?;
    if matches!(s.outcome.as_str(), "refunded" | "dropped")
        && let Some(case) = saved.source.as_deref().and_then(|s| s.strip_prefix(CASE))
    {
        let case = one(records, org, "failed-payments", case).await?;
        if status_of(&case) == "approved" {
            let to = if s.outcome == "refunded" {
                "refunded"
            } else {
                "closed"
            };
            let set = obj(json!({ "status": to }));
            save(records, org, "failed-payments", &case, set, by).await?;
        }
    }
    if s.outcome == "refunded" {
        tell_refunded(records, org, by, &saved).await;
    }
    Ok(saved)
}

/// Tells the customer what was decided about a failed payment they asked about. The decision is saved already, so a
/// notice that cannot be queued is logged, never an error.
pub async fn tell_decided(records: &Records, org: &str, by: &str, case: &RecordView) {
    let told = async {
        let Some(to) = text(&case.values, "customerEmail") else {
            return Ok(false);
        };
        let desk = invoices::desk(records, org).await?;
        let amount = number(&case.values, "amount");
        let cash = money(amount, &desk.currency);
        let (subject, what) = match status_of(case).as_str() {
            "approved" => (
                format!("We are refunding {cash}"),
                format!(
                    "We checked your payment of {cash}. The money is on its way back to you, and we will write again when it is sent."
                ),
            ),
            _ => (
                format!("About your payment of {cash}"),
                format!("We checked your payment of {cash}. There is nothing to refund."),
            ),
        };
        let mut lines = vec![what];
        lines.extend(text(&case.values, "decisionNote").map(|n| format!("Note: {n}")));
        let name = text(&case.values, "customer").unwrap_or_default();
        let n = Notice {
            event: "claim-decided",
            record: format!("failed-payments:{}", case.id),
            to: &to,
            subject,
            body: letter(&name, "", &lines, &desk),
            amount: Some(amount),
        };
        notices::queue(records, org, by, n, None).await
    };
    if let Err(e) = told.await {
        tracing::warn!(org, case = %case.id, error = %e.message, "customer not told");
    }
}

/// The refund is saved already, so a notice that cannot be queued is logged, never an error.
pub async fn tell_refunded(records: &Records, org: &str, by: &str, r: &RecordView) {
    let told = async {
        let Some(to) = text(&r.values, "customerEmail") else {
            return Ok(false);
        };
        let desk = invoices::desk(records, org).await?;
        let amount = number(&r.values, "amount");
        let cash = money(amount, &desk.currency);
        let reference = text(&r.values, "reference").unwrap_or_default();
        let mut lines = vec![
            format!("We refunded {cash} to you."),
            format!("Refund: {reference}"),
        ];
        if let Some(bank) = text(&r.values, "gatewayRefundId") {
            lines.push(format!("Bank reference: {bank}"));
        }
        let name = text(&r.values, "customer").unwrap_or_else(|| to.clone());
        let n = Notice {
            event: "refund-done",
            record: format!("refunds:{}", r.id),
            to: &to,
            subject: format!("We refunded {cash}"),
            body: letter(&name, "", &lines, &desk),
            amount: Some(amount),
        };
        notices::queue(records, org, by, n, None).await
    };
    if let Err(e) = told.await {
        tracing::warn!(org, refund = %r.id, error = %e.message, "customer not told");
    }
}

/// Keeps the generic module API off money that is spoken for: what was refunded or matched of a payment is changed
/// only by a refund or a match.
pub async fn before_write(
    records: &Records,
    d: &mut portal_engine::extension::Draft,
) -> ApiResult<()> {
    use portal_engine::extension::WriteKind;
    let Some(current) = &d.current else {
        return Ok(());
    };
    let used = number(&current.values, "refundedAmount") > 0.0
        || !matches_of(records, &d.org, "payment", &current.id)
            .await?
            .is_empty();
    if d.kind == WriteKind::Delete && used {
        return Err(refuse(
            "This payment pays an invoice or was refunded, so it cannot be deleted.",
        ));
    }
    if d.kind == WriteKind::Update {
        if number(&d.values, "refundedAmount") != number(&current.values, "refundedAmount") {
            return Err(refuse("Use Refund to give money back on a payment."));
        }
        let changed = |k: &str| d.values.get(k) != current.values.get(k);
        if used && (changed("total") || changed("status")) {
            return Err(refuse(
                "This payment pays an invoice or was refunded, so its total and status cannot change.",
            ));
        }
    }
    Ok(())
}
