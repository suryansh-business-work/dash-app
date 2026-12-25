//! Payment releases asked for together: one request with a title, the agreed terms and one row per payee. Each row is
//! a release of its own (`payouts`), so it is reviewed, paid and alerted like any other; the request only holds them
//! together, and approving all of it approves each row by the same rules.

use crate::billing::{major, minor};
use crate::locks::hold;
use crate::routes::{
    check, do_release_review, jsons, log_line, obj, one, opt_text, refuse, save, status_of, view,
};
use crate::rules::{self, ReleaseReview, number, text};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The most payees of one request.
const ROWS: usize = 100;
const PARTS: usize = 20;

/// One part of what a payee is paid.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    /// What it is for.
    pub label: String,
    /// Below 0 for a deduction.
    pub amount: f64,
}

/// What one payee is asked to be paid.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseRow {
    pub payee: String,
    pub payee_email: String,
    /// partner (the default), supplier, affiliate, contractor or other.
    pub kind: String,
    pub description: String,
    /// What the work this pays for brought in, when it is known.
    pub collected: Option<f64>,
    pub amount: f64,
    /// What was earned before anything was kept back, when it is known. Less `commission` and `tax` it is the amount.
    pub gross: Option<f64>,
    /// What the organization keeps of it.
    pub commission: Option<f64>,
    /// The tax kept back.
    pub tax: Option<f64>,
    /// How the amount is made up; the parts add up to it. May be empty.
    pub breakdown: Vec<Part>,
}

/// A request to pay several payees.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NewRelease {
    /// The same id again saves nothing new: give each request its own.
    pub request_id: String,
    pub title: String,
    /// What was agreed with the payees.
    pub terms: String,
    /// `YYYY-MM-DD`; empty when there is no period.
    pub period_start: String,
    pub period_end: String,
    pub rows: Vec<ReleaseRow>,
}

fn row_problem(r: &ReleaseRow) -> Option<(&'static str, &'static str)> {
    if r.payee.trim().is_empty() {
        return Some(("payee", "Name the payee."));
    }
    if r.amount.is_nan() || r.amount <= 0.0 {
        return Some(("amount", "Enter an amount greater than 0."));
    }
    if r.breakdown.len() > PARTS || r.breakdown.iter().any(|p| p.label.trim().is_empty()) {
        return Some(("breakdown", "Name each part, 20 at most."));
    }
    let split = obj(json!({ "gross": r.gross, "commission": r.commission, "tax": r.tax }));
    if let Some(problem) = rules::split_problem(&split, r.amount) {
        return Some(problem);
    }
    let parts: i64 = r.breakdown.iter().map(|p| minor(p.amount)).sum();
    (!r.breakdown.is_empty() && parts != minor(r.amount))
        .then_some(("breakdown", "The parts do not add up to the amount."))
}

fn problems(n: &NewRelease) -> FieldErrors {
    let mut e = FieldErrors::new();
    let id = n.request_id.trim();
    if id.is_empty() || id.len() > 64 {
        e.insert("requestId".into(), "Reload the page and try again.".into());
    }
    if n.title.trim().is_empty() || n.title.chars().count() > 120 {
        e.insert(
            "title".into(),
            "Name the request (up to 120 characters).".into(),
        );
    }
    if n.terms.chars().count() > 5000 {
        e.insert("terms".into(), "At most 5000 characters.".into());
    }
    for (key, day) in [
        ("periodStart", &n.period_start),
        ("periodEnd", &n.period_end),
    ] {
        if !day.is_empty() && !rules::is_day(day) {
            e.insert(key.into(), "Pick a day.".into());
        }
    }
    if !n.period_start.is_empty() && !n.period_end.is_empty() && n.period_start > n.period_end {
        e.insert("periodEnd".into(), "The end is before the start.".into());
    }
    if n.rows.is_empty() || n.rows.len() > ROWS {
        e.insert("rows".into(), format!("Add between 1 and {ROWS} payees."));
    }
    for (i, r) in n.rows.iter().enumerate() {
        if let Some((field, why)) = row_problem(r) {
            e.insert(format!("rows.{i}.{field}"), why.into());
        }
    }
    e
}

/// Organizations whose partners without a commission of their own get the one of Default deductions. The settings record
/// has as many fields as a record may have, so this switch is kept beside it.
const DEFAULTS: &str = "_default_commission";

pub async fn default_commission(records: &Records, org: &str) -> ApiResult<bool> {
    let found = records
        .db
        .collection::<Document>(DEFAULTS)
        .find_one(doc! { "_id": org, "orgId": org })
        .await?;
    Ok(found.is_some_and(|d| d.get_bool("on") == Ok(true)))
}

/// Turns the default commission on or off, and writes a change into the history.
pub async fn set_default_commission(
    records: &Records,
    org: &str,
    by: &str,
    on: bool,
) -> ApiResult<()> {
    let before = records
        .db
        .collection::<Document>(DEFAULTS)
        .find_one_and_update(
            doc! { "_id": org, "orgId": org },
            doc! { "$set": { "on": on } },
        )
        .upsert(true)
        .await?;
    if before.is_some_and(|d| d.get_bool("on") == Ok(true)) == on {
        return Ok(());
    }
    let word = |on: bool| if on { "Yes" } else { "No" };
    let change = json!({ "label": "Default commission for partners without their own", "from": word(!on), "to": word(on) });
    crate::history::note_as(records, org, by, "Finance settings", vec![change]).await
}

/// A partner's own commission (`partner-rates`, copied from the partner's record) in the rows that say what was earned
/// and not what is kept: the commission is that share of it, and the amount what is left after it and the tax. A partner
/// with none of its own gets the one of Default deductions when the settings say so. A row that names its own commission, also 0, is left as asked.
async fn with_rates(records: &Records, org: &str, n: &NewRelease) -> ApiResult<NewRelease> {
    let mut n = n.clone();
    if !n
        .rows
        .iter()
        .any(|r| r.gross.is_some() && r.commission.is_none())
    {
        return Ok(n);
    }
    let rates = records.all(org, "partner-rates", &obj(json!({}))).await?;
    let settings = crate::routes::settings_of(records, org).await?;
    let default = default_commission(records, org)
        .await?
        .then(|| number(&settings, "partnerCommissionPct"));
    for r in &mut n.rows {
        let partner = r.kind.is_empty() || r.kind == "partner";
        let own = rates.iter().find(|p| {
            text(&p.values, "email").is_some_and(|e| e.eq_ignore_ascii_case(r.payee_email.trim()))
                && p.values
                    .get("commissionPercent")
                    .is_some_and(Value::is_number)
        });
        let rate = own.map_or(default, |p| Some(number(&p.values, "commissionPercent")));
        let (Some(gross), None, true, Some(rate)) = (r.gross, r.commission, partner, rate) else {
            continue;
        };
        let percent = rate.clamp(0.0, 100.0);
        let kept = major(minor(gross * percent / 100.0));
        r.commission = Some(kept);
        r.amount = major(minor(gross) - minor(kept) - minor(r.tax.unwrap_or(0.0)));
    }
    Ok(n)
}

/// Asks for a request's releases. Sent again with the same id it saves only what is missing.
pub async fn create(records: &Records, org: &str, by: &str, n: &NewRelease) -> ApiResult<Value> {
    let n = &with_rates(records, org, n).await?;
    check(problems(n))?;
    let request = n.request_id.trim();
    hold(records, org, &format!("release:{request}"), async {
        for (i, r) in n.rows.iter().enumerate() {
            let source = format!("finance.release:{request}:{i}");
            if records.find_by_source(org, "payouts", &source).await?.is_some() {
                continue;
            }
            let kind = if r.kind.is_empty() { "partner" } else { &r.kind };
            let values = obj(json!({
                "payee": r.payee.trim(), "payeeEmail": opt_text(&r.payee_email), "kind": kind,
                "description": opt_text(&r.description), "collected": r.collected, "amountRequested": r.amount,
                "gross": r.gross, "commission": r.commission, "tax": r.tax,
                "periodStart": opt_text(&n.period_start), "periodEnd": opt_text(&n.period_end), "status": "pending",
                "request": request, "requestTitle": n.title.trim(), "terms": opt_text(&n.terms),
                "breakdown": (!r.breakdown.is_empty()).then(|| json!(r.breakdown).to_string()),
            }));
            let values = rules::stamped("payouts", values, None);
            records
                .create(org, "payouts", &values, Some(source), &Actor::person(by))
                .await
                .map_err(|e| in_row(e, i))?;
        }
        page(records, org, request).await
    })
    .await
}

/// A value the definition refuses, said at the row it stands in.
fn in_row(mut e: ApiError, i: usize) -> ApiError {
    if let Some(("fields", Value::Object(fields))) = &mut e.extra {
        let moved = std::mem::take(fields)
            .into_iter()
            .map(|(k, v)| {
                let k = if k == "amountRequested" {
                    "amount".to_owned()
                } else {
                    k
                };
                (format!("rows.{i}.{k}"), v)
            })
            .collect();
        *fields = moved;
    }
    e
}

/// The releases of a request; a release asked for alone is a request of one. `id` is the request's or a release's.
async fn rows_of(records: &Records, org: &str, id: &str) -> ApiResult<Vec<RecordView>> {
    let of = |request: String| async move {
        let mine = obj(json!({ "request": request }));
        records.all(org, "payouts", &mine).await
    };
    let rows = of(id.to_owned()).await?;
    if !rows.is_empty() {
        return Ok(rows);
    }
    let single = one(records, org, "payouts", id).await?;
    match text(&single.values, "request") {
        Some(request) => of(request).await,
        None => Ok(vec![single]),
    }
}

fn approved(r: &RecordView) -> i64 {
    minor(number(&r.values, "approvedAmount"))
}

/// `GET …/releases/{id}`: what is asked, approved and paid, the agreed terms, and each payee with the parts.
pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let mut rows = rows_of(records, org, id).await?;
    rows.sort_by_key(|r| (r.source.clone(), r.created_at.clone()));
    let total = |pick: &dyn Fn(&RecordView) -> i64| major(rows.iter().map(pick).sum());
    let is = |r: &RecordView, s: &str| status_of(r) == s;
    let first = &rows[0];
    let word = |k: &str| text(&first.values, k);
    let asked = total(&|r| minor(number(&r.values, "amountRequested")));
    let waiting = rows.iter().filter(|r| is(r, "pending")).count();
    Ok(json!({
        "request": word("request").unwrap_or_else(|| first.id.clone()),
        "title": word("requestTitle").or_else(|| word("description")).or_else(|| word("payee")),
        "terms": word("terms"), "periodStart": word("periodStart"), "periodEnd": word("periodEnd"),
        "createdAt": first.created_at, "createdBy": first.created_by, "waiting": waiting,
        "totals": {
            "asked": asked, "approved": total(&approved),
            "paid": total(&|r| if is(r, "paid") { approved(r) } else { 0 }),
            "inWallet": total(&|r| if is(r, crate::wallets::IN_WALLET) { approved(r) } else { 0 }),
            "toPay": total(&|r| if ["approved", "processing", "failed"].iter().any(|s| is(r, s)) { approved(r) } else { 0 }),
        },
        "rows": rows.iter().map(|r| json!({
            "record": view(r),
            "breakdown": jsons::<Part>(r, "breakdown"),
        })).collect::<Vec<_>>(),
    }))
}

/// A yes to every release of a request that waits.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveAll {
    /// Why it is right; kept on each release.
    pub note: String,
    /// Who pays what a release costs beyond what was collected; needed when one does.
    pub funding_note: String,
}

/// What a refusal says in one sentence: its first field's problem, else the message.
fn reason_of(e: &ApiError) -> String {
    let field = e.extra.as_ref().and_then(|(key, v)| {
        let first = v.as_object()?.values().next()?.as_str()?;
        (*key == "fields").then(|| first.to_owned())
    });
    field.unwrap_or_else(|| e.message.clone())
}

/// Approves in full every release of a request that waits. One that may not be approved (your own, or one nobody
/// funds) stays as it is and is named with the reason.
pub async fn approve_all(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    a: &ApproveAll,
) -> ApiResult<Value> {
    check(rules::required_note(
        &a.note,
        1000,
        "Say why these are right.",
    ))?;
    let rows = rows_of(records, org, id).await?;
    let review = ReleaseReview {
        status: "approved".into(),
        approval_type: "full".into(),
        approval_reason: a.note.trim().into(),
        funding_note: a.funding_note.trim().into(),
        ..ReleaseReview::default()
    };
    let (mut done, mut left) = (0, Vec::new());
    for r in rows.iter().filter(|r| status_of(r) == "pending") {
        match do_release_review(records, org, by, &r.id, &review).await {
            Ok(_) => done += 1,
            Err(e) => {
                let why = reason_of(&e);
                left.push(json!({ "id": r.id, "payee": r.values["payee"], "why": why }));
            }
        }
    }
    if done == 0 && left.is_empty() {
        return Err(refuse("No release of this request waits for a review."));
    }
    let now = page(records, org, id).await?;
    Ok(json!({ "approved": done, "left": left, "request": now }))
}

/// Files that prove a release: bills, photos, contracts.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Proof {
    pub version: i64,
    pub evidence: Value,
}

/// Puts files on a release nobody paid yet.
pub async fn prove(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    p: &Proof,
) -> ApiResult<Value> {
    let current = one(records, org, "payouts", id).await?;
    if current.version != p.version {
        return Err(ApiError::conflict(view(&current)));
    }
    if matches!(status_of(&current).as_str(), "paid" | "rejected") {
        return Err(refuse(
            "This release is closed. Its files stay as they are.",
        ));
    }
    let set =
        obj(json!({ "evidence": p.evidence, "log": log_line(&current, by, "files changed", "") }));
    let saved = save(records, org, "payouts", &current, set, by).await?;
    Ok(json!({ "record": view(&saved) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(amount: f64, parts: &[(&str, f64)]) -> ReleaseRow {
        ReleaseRow {
            payee: "Asha".into(),
            amount,
            breakdown: parts
                .iter()
                .map(|(l, a)| Part {
                    label: (*l).into(),
                    amount: *a,
                })
                .collect(),
            ..ReleaseRow::default()
        }
    }

    #[test]
    fn a_request_needs_a_name_payees_and_parts_that_add_up() {
        let good = NewRelease {
            request_id: "r1".into(),
            title: "December".into(),
            rows: vec![
                row(100.1, &[("Work", 120.1), ("Advance", -20.0)]),
                row(5.0, &[]),
            ],
            ..NewRelease::default()
        };
        assert!(problems(&good).is_empty());
        let bad = NewRelease {
            period_start: "2026-12-10".into(),
            period_end: "2026-12-01".into(),
            terms: "x".repeat(5001),
            rows: vec![
                row(100.0, &[("Work", 90.0)]),
                row(0.0, &[]),
                row(1.0, &[("", 1.0)]),
                ReleaseRow::default(),
            ],
            ..NewRelease::default()
        };
        let e = problems(&bad);
        for key in [
            "requestId",
            "title",
            "terms",
            "periodEnd",
            "rows.0.breakdown",
            "rows.1.amount",
            "rows.2.breakdown",
            "rows.3.payee",
        ] {
            assert!(e.contains_key(key), "{key}");
        }
        let none = NewRelease {
            period_start: "soon".into(),
            ..NewRelease::default()
        };
        assert!(
            problems(&none).contains_key("rows") && problems(&none).contains_key("periodStart")
        );
    }
}
