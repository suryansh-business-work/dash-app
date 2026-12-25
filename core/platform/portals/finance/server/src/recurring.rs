//! Invoices that come again: every week, month, quarter or year. On its day a plan makes one draft, never two, also
//! when the draft was deleted since. A draft has no number and goes to nobody: people check it, issue it and send it.
//! Days are always counted from the first one, so a plan of the 31st comes on the last day of a short month and on the
//! 31st again after it.

use crate::intake::BY;
use crate::invoices::{self, InvoiceInput};
use crate::locks::hold;
use crate::routes::{one_error, refuse};
use crate::rules::{is_day, now_rfc3339, today};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::calendar::{
    add_days, day_name, days_in_month, month_name, parse_month, shift_month,
};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::seal::token;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const PLANS: &str = "_recurring_invoices";
/// How many missed runs of one plan a round makes up for.
const CATCH_UP: usize = 12;
const MAX_PLANS: u64 = 1000;

/// An invoice to make again and again.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    /// weekly, monthly, quarterly or yearly.
    pub every: String,
    /// The day of the first invoice, `YYYY-MM-DD`; the others follow from it.
    pub start_date: String,
    /// No invoice after this day; empty for no end.
    pub end_date: String,
    /// What to bill. {month} and {date} in a line stand for the month and the day of the invoice.
    pub invoice: InvoiceInput,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct State {
    /// active, paused or ended.
    pub status: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RunNow {
    /// The day of the run to make now, as the plan names it (`next`), so pressing twice makes one draft.
    pub next: String,
}

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(PLANS)
}

fn s(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

/// The day of run `n` (from 0) of a plan.
fn run_day(start: &str, every: &str, n: i64) -> String {
    let months = match every {
        "weekly" => return add_days(start, 7 * n),
        "quarterly" => 3,
        "yearly" => 12,
        _ => 1,
    };
    let month = shift_month(&start[..7], months * n);
    let last = parse_month(&month).map_or(28, |(y, m)| days_in_month(y, m));
    let day: u32 = start[8..].parse().unwrap_or(1);
    format!("{month}-{:02}", day.min(last))
}

fn shown(d: &Document) -> Value {
    let invoice: Value = serde_json::from_str(&s(d, "invoice")).unwrap_or_default();
    let mut v =
        json!({ "id": s(d, "_id"), "made": d.get_i64("made").unwrap_or(0), "invoice": invoice });
    for key in [
        "every",
        "startDate",
        "endDate",
        "status",
        "next",
        "customer",
        "error",
        "lastDraft",
        "lastDay",
        "by",
    ] {
        v[key] = json!(s(d, key));
    }
    v["amount"] = json!(d.get_f64("amount").unwrap_or(0.0));
    v
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = coll(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "status": 1, "next": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(json!({ "plans": rows.iter().map(shown).collect::<Vec<_>>() }))
}

async fn find(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    coll(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("That recurring invoice no longer exists."))
}

/// What is stored of a plan; every problem of the plan and its invoice at once.
async fn checked(records: &Records, org: &str, p: &Plan) -> ApiResult<Document> {
    let desk = invoices::desk(records, org).await?;
    let drafted = invoices::draft_values(&p.invoice, &desk, &[]);
    let mut e = drafted.as_ref().err().cloned().unwrap_or_default();
    if !["weekly", "monthly", "quarterly", "yearly"].contains(&p.every.as_str()) {
        e.insert("every".into(), "Choose how often it comes.".into());
    }
    let (start, end) = (p.start_date.trim(), p.end_date.trim());
    if !is_day(start) {
        e.insert("startDate".into(), "Pick the first day.".into());
    }
    if !end.is_empty() && (!is_day(end) || end < start) {
        e.insert(
            "endDate".into(),
            "The last day is before the first one.".into(),
        );
    }
    let values = match drafted {
        Ok(v) if e.is_empty() => v,
        _ => return Err(ApiError::invalid(e)),
    };
    // The days are the plan's: each draft is dated when it is issued.
    let invoice = InvoiceInput {
        issue_date: String::new(),
        due_date: String::new(),
        ..p.invoice.clone()
    };
    Ok(doc! {
        "every": &p.every, "startDate": start, "endDate": end, "customer": p.invoice.customer.trim(),
        "invoice": serde_json::to_string(&invoice).unwrap_or_default(),
        "amount": crate::rules::number(&values, "amount"), "error": Bson::Null,
    })
}

/// A first day in the past would bill for what is long over.
fn not_past(day: &str) -> ApiResult<()> {
    if day < add_days(&today(), -1).as_str() {
        return Err(one_error("startDate", "Pick today or a later day."));
    }
    Ok(())
}

pub async fn create(records: &Records, org: &str, by: &str, p: &Plan) -> ApiResult<Value> {
    let mut d = checked(records, org, p).await?;
    not_past(&s(&d, "startDate"))?;
    if coll(records).count_documents(doc! { "orgId": org }).await? >= MAX_PLANS {
        return Err(refuse(
            "There are too many recurring invoices. End some first.",
        ));
    }
    let first = s(&d, "startDate");
    d.extend(doc! {
        "_id": token(16), "orgId": org, "by": by, "status": "active", "n": 0_i64, "next": first, "made": 0_i64,
        "createdAt": now_rfc3339(),
    });
    coll(records).insert_one(&d).await?;
    Ok(json!({ "plan": shown(&d) }))
}

async fn put(records: &Records, org: &str, id: &str, set: Document) -> ApiResult<Value> {
    coll(records)
        .update_one(doc! { "_id": id, "orgId": org }, doc! { "$set": set })
        .await?;
    Ok(json!({ "plan": shown(&find(records, org, id).await?) }))
}

/// Changes a plan. The drafts it made stay as they are.
pub async fn edit(records: &Records, org: &str, _by: &str, id: &str, p: &Plan) -> ApiResult<Value> {
    let mut set = checked(records, org, p).await?;
    hold(records, org, &lock(id), async {
        let was = find(records, org, id).await?;
        if s(&was, "every") != s(&set, "every") || s(&was, "startDate") != s(&set, "startDate") {
            // Other days: the plan starts anew. A day that was billed is not billed again (see `make`).
            let first = s(&set, "startDate");
            not_past(&first)?;
            set.extend(doc! { "n": 0_i64, "next": first });
        }
        if s(&was, "status") == "ended" {
            return Err(refuse("This recurring invoice has ended. Make a new one."));
        }
        put(records, org, id, set).await
    })
    .await
}

fn lock(id: &str) -> String {
    format!("recurring:{id}")
}

/// Pauses, starts again or ends a plan. What came due while it was paused is skipped, not billed late.
pub async fn set_state(
    records: &Records,
    org: &str,
    _by: &str,
    id: &str,
    to: &State,
) -> ApiResult<Value> {
    hold(records, org, &lock(id), async {
        let was = find(records, org, id).await?;
        let mut set = doc! { "status": &to.status };
        match (s(&was, "status").as_str(), to.status.as_str()) {
            ("ended", _) => return Err(refuse("This recurring invoice has ended.")),
            (_, "paused" | "ended" | "active") => {}
            _ => return Err(one_error("status", "Choose active, paused or ended.")),
        }
        if s(&was, "status") == "paused" && to.status == "active" {
            let now = today();
            let (start, every) = (s(&was, "startDate"), s(&was, "every"));
            let mut n = was.get_i64("n").unwrap_or(0);
            while run_day(&start, &every, n) < now {
                n += 1;
            }
            set.extend(doc! { "n": n, "next": run_day(&start, &every, n) });
        }
        put(records, org, id, set).await
    })
    .await
}

/// The words of a line for one run.
fn dated(words: &str, day: &str) -> String {
    words
        .replace("{month}", &month_name(&day[..7]))
        .replace("{date}", &day_name(day))
}

/// Makes the draft of the plan's next run and moves the plan on. Under the plan's lock. A run whose draft was made
/// before (the server stopped between the two steps) only moves on.
async fn make(records: &Records, org: &str, plan: &Document) -> ApiResult<Document> {
    let (id, day) = (s(plan, "_id"), s(plan, "next"));
    let source = format!("finance.recurring:{id}:{day}");
    let made = doc! { "orgId": org, "source": &source };
    let draft = match records.coll("invoices").find_one(made).await? {
        Some(d) => s(&d, "_id"),
        None => {
            let mut input: InvoiceInput = serde_json::from_str(&s(plan, "invoice"))
                .map_err(|_| refuse("The invoice of this plan cannot be read."))?;
            for l in &mut input.lines {
                l.description = dated(&l.description, &day);
            }
            input.notes = dated(&input.notes, &day);
            let desk = invoices::desk(records, org).await?;
            let values = invoices::draft_values(&input, &desk, &[]).map_err(ApiError::invalid)?;
            let by = Actor::person(BY);
            records
                .create(org, "invoices", &values, Some(source), &by)
                .await?
                .id
        }
    };
    let n = plan.get_i64("n").unwrap_or(0) + 1;
    let next = run_day(&s(plan, "startDate"), &s(plan, "every"), n);
    let end = s(plan, "endDate");
    let mut set = doc! {
        "n": n, "next": &next, "lastDraft": draft, "lastDay": &day, "error": Bson::Null,
        "made": plan.get_i64("made").unwrap_or(0) + 1,
    };
    if !end.is_empty() && next > end {
        set.insert("status", "ended");
    }
    coll(records)
        .update_one(doc! { "_id": &id, "orgId": org }, doc! { "$set": set })
        .await?;
    find(records, org, &id).await
}

/// Makes the next draft before its day.
pub async fn run_now(
    records: &Records,
    org: &str,
    _by: &str,
    id: &str,
    r: &RunNow,
) -> ApiResult<Value> {
    hold(records, org, &lock(id), async {
        let plan = find(records, org, id).await?;
        if s(&plan, "status") != "active" {
            return Err(refuse("Only an active recurring invoice makes drafts."));
        }
        if s(&plan, "next") != r.next {
            return Err(refuse("This draft is made already. Reload the page."));
        }
        Ok(json!({ "plan": shown(&make(records, org, &plan).await?) }))
    })
    .await
}

/// One round: the drafts whose day has come. A plan that cannot make its draft says why and waits.
pub async fn sweep(records: &Records, org: &str, today: &str) -> ApiResult<usize> {
    let due = doc! { "orgId": org, "status": "active", "next": { "$lte": today } };
    let plans: Vec<Document> = coll(records).find(due).await?.try_collect().await?;
    let mut made = 0;
    for p in plans {
        let id = s(&p, "_id");
        let run = hold(records, org, &lock(&id), async {
            let mut plan = find(records, org, &id).await?;
            let mut n = 0;
            while n < CATCH_UP
                && s(&plan, "status") == "active"
                && s(&plan, "next").as_str() <= today
            {
                plan = make(records, org, &plan).await?;
                n += 1;
            }
            Ok(n)
        })
        .await;
        match run {
            Ok(n) => made += n,
            Err(e) => {
                tracing::warn!(org, plan = %id, error = %e.message, "recurring invoice not made");
                put(records, org, &id, doc! { "error": e.message }).await?;
            }
        }
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_from_the_first() {
        let days = |every: &str| -> Vec<String> {
            (0..4).map(|n| run_day("2027-01-31", every, n)).collect()
        };
        assert_eq!(
            days("monthly"),
            ["2027-01-31", "2027-02-28", "2027-03-31", "2027-04-30"]
        );
        assert_eq!(days("weekly")[1], "2027-02-07");
        assert_eq!(days("quarterly")[1..3], ["2027-04-30", "2027-07-31"]);
        assert_eq!(days("yearly")[1], "2028-01-31");
        assert_eq!(
            dated("Support {month}, from {date}", "2027-02-28"),
            "Support February 2027, from 28 February 2027"
        );
    }
}
