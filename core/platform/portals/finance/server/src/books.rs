//! The whole company's money from its own books: what customers still owe and for how long, what came in and went out
//! by month, and each cost centre's budget next to what was really spent there. Everything adds up in whole minor units.

use crate::billing::{major, minor};
use crate::bills;
use crate::dashboard::merged_options;
use crate::money::round2;
use crate::orders::Days;
use crate::routes::{claim_cost, day_of, every, one_error, status_of};
use crate::rules::{self, number, option_key, text};
use crate::startup;
use portal_engine::calendar::{calendar_days, parse_month};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What expense claims and released payroll are called next to the ledger's categories.
const CLAIMS: &str = "#claims";
const PAYROLL: &str = "#payroll";

/// One cost of the business, in minor units.
#[derive(Debug, Clone, PartialEq)]
pub struct Cost {
    pub day: String,
    pub amount: i64,
    pub category: String,
    /// The cost centre's key; empty for none.
    pub centre: String,
}

/// Everything the business spent: ledger expenses less refunds, approved claims and released payroll.
pub async fn costs(records: &Records, org: &str) -> ApiResult<Vec<Cost>> {
    let mut all = Vec::new();
    for r in every(records, org, "ledger").await? {
        let v = &r.values;
        if let Some(day) = day_of(v, "date") {
            all.push(Cost {
                day,
                amount: minor(number(v, "amount")) - minor(number(v, "refundTotal")),
                category: text(v, "category").unwrap_or_default(),
                centre: text(v, "costCentre").unwrap_or_default(),
            });
        }
    }
    let plain = |day: String, amount: i64, category: &str| Cost {
        day,
        amount,
        category: category.into(),
        centre: String::new(),
    };
    for r in every(records, org, "expenses").await? {
        let counts = matches!(status_of(&r).as_str(), "approved" | "paid");
        if let Some(day) = day_of(&r.values, "date").filter(|_| counts) {
            all.push(plain(day, minor(claim_cost(&r.values)), CLAIMS));
        }
    }
    for r in every(records, org, "payroll").await? {
        let counts = matches!(status_of(&r).as_str(), "released" | "completed");
        if let Some(day) = day_of(&r.values, "payOn").filter(|_| counts) {
            let amount = minor(number(&r.values, "gross")) + minor(number(&r.values, "employer"));
            all.push(plain(day, amount, PAYROLL));
        }
    }
    Ok(all)
}

/// The labels of an option list, by key.
async fn labels(records: &Records, org: &str, kind: &str) -> ApiResult<BTreeMap<String, String>> {
    let saved: Vec<_> = every(records, org, "expense-options")
        .await?
        .into_iter()
        .map(|r| (r.id, r.values))
        .collect();
    let s = |o: &Value, k: &str| o[k].as_str().unwrap_or_default().to_owned();
    let all = merged_options(&saved);
    Ok(all[kind]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| (s(o, "key"), s(o, "label")))
        .collect())
}

/// `part` of `whole` in percent, with two decimals; nothing of nothing.
fn share(part: i64, whole: i64) -> f64 {
    if whole <= 0 {
        0.0
    } else {
        round2(major(part) / major(whole) * 100.0)
    }
}

// ---- Money customers owe ----

/// The invoices that wait for money.
async fn open_invoices(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = every(records, org, "invoices").await?;
    all.retain(|r| matches!(status_of(r).as_str(), "sent" | "partially-paid" | "overdue"));
    Ok(all)
}

/// The keys of the age groups, and up to how many days late each goes.
const AGES: [(&str, i64); 4] = [
    ("not-due", 0),
    ("to-30", 30),
    ("to-60", 60),
    ("over-60", i64::MAX),
];

fn age_of(late: i64) -> usize {
    AGES.iter().position(|(_, most)| late <= *most).unwrap_or(0)
}

/// What customers owe on issued invoices by how late it is, in all and for each customer, the most owed first.
pub async fn receivables(records: &Records, org: &str, today: &str) -> ApiResult<Value> {
    let mut ages = [(0_i64, 0_i64); 4];
    let mut customers: BTreeMap<String, (String, [i64; 4], i64)> = BTreeMap::new();
    let mut rows = Vec::new();
    for r in open_invoices(records, org).await? {
        let v = &r.values;
        let owed = minor(number(v, "balanceDue"));
        let due = text(v, "dueDate").unwrap_or_default();
        let late = if rules::is_day(&due) && due.as_str() < today {
            calendar_days(&due, today) - 1
        } else {
            0
        };
        let i = age_of(late);
        ages[i].0 += 1;
        ages[i].1 += owed;
        let name = text(v, "customer").unwrap_or_default();
        let who = customers
            .entry(name.trim().to_lowercase())
            .or_insert_with(|| (name.clone(), [0; 4], 0));
        who.1[i] += owed;
        who.2 = who.2.max(late);
        rows.push((late, owed, json!({
            "id": r.id, "number": v.get("number"), "customer": name, "dueDate": due, "daysLate": late,
            "age": AGES[i].0, "owed": major(owed), "amount": v.get("amount"),
        })));
    }
    let total: i64 = ages.iter().map(|a| a.1).sum();
    rows.sort_by_key(|(late, owed, _)| std::cmp::Reverse((*late, *owed)));
    let mut people: Vec<_> = customers.into_values().collect();
    people.sort_by_key(|(_, by, _)| std::cmp::Reverse(by.iter().sum::<i64>()));
    let buckets: Vec<Value> = AGES
        .iter()
        .zip(ages)
        .map(|((key, _), (count, amount))| {
            json!({ "key": key, "count": count, "amount": major(amount), "sharePct": share(amount, total) })
        })
        .collect();
    let people: Vec<Value> = people
        .into_iter()
        .map(|(name, by, late)| {
            json!({
                "customer": name, "owed": major(by.iter().sum()), "byAge": by.map(major), "daysLate": late,
            })
        })
        .collect();
    let late: i64 = ages[1..].iter().map(|a| a.1).sum();
    Ok(json!({
        "today": today, "total": major(total), "late": major(late), "count": rows.len(), "buckets": buckets,
        "customers": people, "invoices": rows.into_iter().map(|r| r.2).collect::<Vec<_>>(),
    }))
}

// ---- The company on one page ----

#[derive(Default, Clone, Copy)]
struct MonthSum {
    billed: i64,
    came: i64,
    spent: i64,
}

/// What was billed, came in, was spent and is left between two days, by month and by kind of cost, with what is owed
/// both ways today. Money that came in is less what went back to customers.
pub async fn company(records: &Records, org: &str, q: &Days) -> ApiResult<Value> {
    let to = if rules::is_day(&q.to) {
        q.to.clone()
    } else {
        rules::today()
    };
    let from = q.first();
    if from > to {
        return Err(one_error("from", "The start is after the end."));
    }
    let hold = |d: &str| d >= from.as_str() && d <= to.as_str();
    let months = startup::months(&from, &to);
    let mut by_month: BTreeMap<String, MonthSum> = months
        .iter()
        .map(|(key, _)| (key.clone(), MonthSum::default()))
        .collect();
    let mut all = MonthSum::default();
    let mut add = |day: Option<String>, put: &dyn Fn(&mut MonthSum)| {
        if let Some(day) = day.filter(|d| hold(d)) {
            put(&mut all);
            put(by_month.entry(day[..7].to_owned()).or_default());
        }
    };
    let made = |r: &RecordView, key: &str| {
        day_of(&r.values, key).or_else(|| r.created_at.get(..10).map(str::to_owned))
    };
    let mut owed = 0;
    for r in every(records, org, "invoices").await? {
        let status = status_of(&r);
        if matches!(status.as_str(), "draft" | "cancelled") {
            continue;
        }
        let amount = minor(number(&r.values, "amount"));
        add(day_of(&r.values, "issueDate"), &|m| m.billed += amount);
        if status != "paid" {
            owed += minor(number(&r.values, "balanceDue"));
        }
    }
    for r in every(records, org, "payments").await? {
        if matches!(
            status_of(&r).as_str(),
            "success" | "partially-refunded" | "refunded"
        ) {
            let amount = minor(number(&r.values, "total"));
            add(made(&r, "paidAt"), &|m| m.came += amount);
        }
    }
    for r in every(records, org, "refunds").await? {
        if status_of(&r) == "refunded" {
            let amount = minor(number(&r.values, "amount"));
            add(made(&r, "refundedAt"), &|m| m.came -= amount);
        }
    }
    let mut kinds: BTreeMap<String, i64> = BTreeMap::new();
    for c in costs(records, org).await? {
        if hold(&c.day) {
            *kinds.entry(c.category).or_default() += c.amount;
        }
        add(Some(c.day), &|m| m.spent += c.amount);
    }
    let bills: i64 = every(records, org, "ledger")
        .await?
        .iter()
        .map(bills::owed)
        .sum();
    let names = labels(records, org, "category").await?;
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let by_kind: Vec<Value> = kinds
        .into_iter()
        .map(|(key, n)| {
            let label = names.get(&key).unwrap_or(&key);
            json!({ "key": key, "label": label, "amount": major(n), "sharePct": share(n, all.spent) })
        })
        .collect();
    let by_month: Vec<Value> = months
        .iter()
        .map(|(key, label)| {
            let m = by_month.get(key).copied().unwrap_or_default();
            json!({
                "month": key, "label": label, "billed": major(m.billed), "received": major(m.came),
                "spent": major(m.spent), "profit": major(m.came - m.spent),
            })
        })
        .collect();
    Ok(json!({
        "from": from, "to": to, "billed": major(all.billed), "received": major(all.came), "spent": major(all.spent),
        "profit": major(all.came - all.spent), "marginPct": share(all.came - all.spent, all.came),
        "owedToUs": major(owed), "billsToPay": major(bills), "months": by_month, "costs": by_kind,
    }))
}

// ---- Budgets ----

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Month {
    /// `YYYY-MM`; empty for this month.
    pub month: String,
}

/// The part of `amount` that belongs to the month `at` (from 0) of a period of `of` months. The parts of a whole
/// period always add up to it.
fn part(amount: i64, of: i64, at: i64) -> i64 {
    let at = at.rem_euclid(of);
    amount * (at + 1) / of - amount * at / of
}

/// Months since year 0, to count from one to another.
fn ordinal(month: &str) -> Option<i64> {
    parse_month(month).map(|(y, m)| y * 12 + i64::from(m) - 1)
}

/// What a running budget allows in a month, in minor units; none when it does not run then.
fn allowed(b: &RecordView, month: &str) -> Option<i64> {
    let v = &b.values;
    let day = |k: &str| day_of(v, k).map(|d| d[..7].to_owned());
    let (start, end) = (day("startDate"), day("endDate"));
    let runs = status_of(b) == "active"
        && start.as_deref().is_none_or(|s| s <= month)
        && end.as_deref().is_none_or(|e| month <= e);
    let now = ordinal(month).filter(|_| runs)?;
    // Without a first day a quarter or a year starts with the calendar's.
    let at = now - start.as_deref().and_then(ordinal).unwrap_or(0);
    let amount = minor(number(v, "amount"));
    Some(match text(v, "period").as_deref() {
        Some("monthly") => amount,
        Some("yearly") => part(amount, 12, at),
        _ => part(amount, 3, at),
    })
}

/// Each cost centre's budget for a month next to what the books say was spent there. What has no cost centre is one
/// row of its own.
pub async fn budget_report(records: &Records, org: &str, q: &Month) -> ApiResult<Value> {
    let month = match q.month.trim() {
        "" => rules::today()[..7].to_owned(),
        m if parse_month(m).is_some() => m.to_owned(),
        _ => return Err(one_error("month", "Pick a month.")),
    };
    let names = labels(records, org, "cost-centre").await?;
    let mut rows: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for b in every(records, org, "budgets").await? {
        if let Some(n) = allowed(&b, &month) {
            let centre = option_key(&text(&b.values, "costCentre").unwrap_or_default());
            rows.entry(centre).or_default().0 += n;
        }
    }
    for c in costs(records, org).await? {
        if c.day.starts_with(&month) {
            rows.entry(c.centre).or_default().1 += c.amount;
        }
    }
    let row = |budget: i64, actual: i64| {
        json!({
            "budget": major(budget), "actual": major(actual), "left": major(budget - actual),
            "usedPct": (budget > 0).then(|| share(actual, budget)),
        })
    };
    let (budget, actual) = rows.values().fold((0, 0), |(b, a), (x, y)| (b + x, a + y));
    let list: Vec<Value> = rows
        .into_iter()
        // The row without a cost centre comes last.
        .map(|(key, sums)| (key.is_empty(), key, sums))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|(_, key, (b, a))| {
            let mut v = row(b, a);
            v["label"] = json!(names.get(&key).unwrap_or(&key));
            v["key"] = json!(key);
            v
        })
        .collect();
    Ok(json!({ "month": month, "rows": list, "total": row(budget, actual) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_is_split_so_its_months_add_up() {
        for (amount, of) in [(100_000, 3), (100_001, 12), (7, 12)] {
            let parts: Vec<i64> = (0..of).map(|i| part(amount, of, i)).collect();
            assert_eq!(parts.iter().sum::<i64>(), amount);
            assert!(parts.iter().max().unwrap() - parts.iter().min().unwrap() <= 1);
        }
        assert_eq!(part(100, 3, -1), part(100, 3, 2));
    }

    #[test]
    fn invoices_age_by_the_days_they_are_late() {
        for (late, at) in [(0, 0), (1, 1), (30, 1), (31, 2), (60, 2), (61, 3)] {
            assert_eq!(age_of(late), at, "{late}");
        }
        assert_eq!((share(1, 0), share(1, 3)), (0.0, 33.33));
    }
}
