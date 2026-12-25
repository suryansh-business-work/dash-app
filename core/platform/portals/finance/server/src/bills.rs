//! Bills of suppliers. A bill is an expense of the ledger with a day it is to be paid, so its cost is booked once: on
//! the bill's own day, not again when it is paid. Marking it paid only writes down that somebody paid it; no money
//! leaves from here.

use crate::billing::{major, minor};
use crate::routes::{every, obj, one, one_error, refuse, save, view};
use crate::rules::{is_day, number, text};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// A bill counts as due soon this many days ahead.
const SOON_DAYS: i64 = 7;
/// How many paid bills the page still shows.
const PAID_SHOWN: usize = 100;

fn is_bill(r: &RecordView) -> bool {
    text(&r.values, "dueDate").is_some()
}

fn same(a: Option<String>, b: Option<String>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.trim().eq_ignore_ascii_case(b.trim()))
}

/// Before a ledger expense is stored: a new bill waits to be paid, a changed one stays as it was, and the same bill of
/// a supplier is not booked twice.
pub async fn ready(
    records: &Records,
    org: &str,
    values: &mut Map<String, Value>,
    current: Option<&RecordView>,
) -> ApiResult<()> {
    if text(values, "dueDate").is_none() {
        return Ok(());
    }
    let was = |k: &str| {
        current
            .and_then(|c| c.values.get(k))
            .filter(|v| !v.is_null())
            .cloned()
    };
    if let Some(twin) = every(records, org, "ledger").await?.iter().find(|r| {
        current.is_none_or(|c| c.id != r.id)
            && is_bill(r)
            && same(text(&r.values, "vendor"), text(values, "vendor"))
            && same(text(&r.values, "reference"), text(values, "reference"))
    }) {
        let day = text(&twin.values, "date").unwrap_or_default();
        return Err(one_error(
            "reference",
            &format!("This supplier's bill with this number is here already, from {day}."),
        ));
    }
    values.insert(
        "billStatus".into(),
        was("billStatus").unwrap_or_else(|| json!("unpaid")),
    );
    values.insert(
        "billPaidOn".into(),
        was("billPaidOn").unwrap_or(Value::Null),
    );
    Ok(())
}

/// What is owed on a bill, in minor units: nothing once it is paid, and less what the supplier gave back.
pub fn owed(r: &RecordView) -> i64 {
    if text(&r.values, "billStatus").as_deref() == Some("unpaid") {
        minor(number(&r.values, "netAmount"))
    } else {
        0
    }
}

/// The bills to pay, the earliest due first, then those paid lately; with what is owed, late and due soon.
pub async fn list(records: &Records, org: &str, today: &str) -> ApiResult<Value> {
    let soon = add_days(today, SOON_DAYS);
    let due = |r: &RecordView| text(&r.values, "dueDate").unwrap_or_default();
    let mut all = every(records, org, "ledger").await?;
    all.retain(is_bill);
    let (mut open, mut paid): (Vec<_>, Vec<_>) = all.into_iter().partition(|r| owed(r) > 0);
    open.sort_by_key(due);
    paid.sort_by_key(|r| std::cmp::Reverse(text(&r.values, "billPaidOn")));
    paid.truncate(PAID_SHOWN);
    let sum = |keep: &dyn Fn(&str) -> bool| {
        let (n, total) = open
            .iter()
            .filter(|r| keep(&due(r)))
            .fold((0, 0), |(n, t), r| (n + 1, t + owed(r)));
        json!({ "count": n, "amount": major(total) })
    };
    Ok(json!({
        "today": today, "owed": sum(&|_| true), "late": sum(&|d| d < today),
        "soon": sum(&|d| d >= today && d <= soon.as_str()), "open": open, "paid": paid,
    }))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BillPaid {
    /// The day it was paid, `YYYY-MM-DD`.
    pub paid_on: String,
    /// Takes a payment written down by mistake back.
    pub undo: bool,
}

/// Writes down that a bill was paid (or was not after all). Pays nothing itself.
pub async fn paid(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    b: &BillPaid,
) -> ApiResult<Value> {
    let r = one(records, org, "ledger", id).await?;
    let status = text(&r.values, "billStatus").unwrap_or_default();
    let set = match (status.as_str(), b.undo) {
        ("unpaid", false) => {
            let day = b.paid_on.trim();
            if !is_day(day) {
                return Err(one_error("paidOn", "Pick the day it was paid."));
            }
            json!({ "billStatus": "paid", "billPaidOn": day })
        }
        ("paid", true) => json!({ "billStatus": "unpaid", "billPaidOn": null }),
        ("paid", false) => return Err(refuse("This bill is marked paid already.")),
        ("unpaid", true) => return Err(refuse("This bill is not marked paid.")),
        _ => return Err(refuse("This expense is not a bill.")),
    };
    let saved = save(records, org, "ledger", &r, obj(set), by).await?;
    Ok(json!({ "record": view(&saved) }))
}
