//! The startup dashboard's numbers, worked out from the organization's own payments and ledger: revenue, profit,
//! burn, runway, customers and payment health, each with its change on the previous period of the same length and,
//! for money, a month-by-month series. Metrics no record can give are entered by hand (`metrics.rs`).

use crate::money::round2;
use portal_engine::calendar::{add_days, day_number, month_key, parse_month};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// A successful payment, or any other, as the dashboard reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Pay {
    /// The day it was taken (`paidAt`, else when it was recorded).
    pub day: String,
    pub status: String,
    pub total: f64,
    pub fee: f64,
    pub customer: Option<String>,
}

/// One ledger expense: its spend date and amount.
#[derive(Debug, Clone, PartialEq)]
pub struct Spend {
    pub day: String,
    pub amount: f64,
}

/// The numbers the founder enters (`cashInBank`, `fixedExpensesMonthly`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Constants {
    pub cash_in_bank: f64,
    pub fixed_monthly: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub label: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metric {
    pub value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_pct: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<Point>,
}

fn metric(value: f64) -> Metric {
    Metric {
        value: round2(value),
        delta_pct: None,
        series: Vec::new(),
    }
}

fn with_delta(value: f64, prev: f64) -> Metric {
    Metric {
        delta_pct: Some(round2(pct(value, prev))),
        ..metric(value)
    }
}

/// Change from `prev` to `curr` in percent: 100 when there was nothing before and something now.
pub fn pct(curr: f64, prev: f64) -> f64 {
    if prev > 0.0 {
        (curr - prev) / prev * 100.0
    } else if curr > 0.0 {
        100.0
    } else {
        0.0
    }
}

/// Is a payment one that brought money in?
fn taken(status: &str) -> bool {
    matches!(status, "success" | "partially-refunded")
}

fn within(day: &str, from: &str, to: &str) -> bool {
    day >= from && day <= to
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The calendar months from `from` to `to`, at most 60: `(YYYY-MM, "Dec 26")`.
pub fn months(from: &str, to: &str) -> Vec<(String, String)> {
    let (Some((mut y, mut m)), Some(end)) = (
        parse_month(from.get(..7).unwrap_or("")),
        parse_month(to.get(..7).unwrap_or("")),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    while (y, m) <= end && out.len() < 60 {
        let label = format!("{} {:02}", MONTHS[(m - 1) as usize], y.rem_euclid(100));
        out.push((month_key(y, m), label));
        if m == 12 {
            y += 1;
            m = 1;
        } else {
            m += 1;
        }
    }
    out
}

/// The period of the same length just before `[from, to]`.
pub fn previous(from: &str, to: &str) -> (String, String) {
    let len = match (day_number(from), day_number(to)) {
        (Some(a), Some(b)) if b >= a => b - a + 1,
        _ => 1,
    };
    (add_days(from, -len), add_days(from, -1))
}

/// Every computed metric for `[from, to]` (day keys), `today` being the viewer's date.
#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
pub fn compute(
    pays: &[Pay],
    spends: &[Spend],
    from: &str,
    to: &str,
    today: &str,
    k: Constants,
) -> BTreeMap<&'static str, Metric> {
    let (pfrom, pto) = previous(from, to);
    let sum_pay = |a: &str, b: &str| -> (f64, f64, usize) {
        pays.iter()
            .filter(|p| taken(&p.status) && within(&p.day, a, b))
            .fold((0.0, 0.0, 0), |(t, f, n), p| {
                (t + p.total, f + p.fee, n + 1)
            })
    };
    let sum_spend = |a: &str, b: &str| -> f64 {
        spends
            .iter()
            .filter(|s| within(&s.day, a, b))
            .map(|s| s.amount)
            .sum()
    };

    let (revenue, fee, count) = sum_pay(from, to);
    let (prev_revenue, prev_fee, _) = sum_pay(&pfrom, &pto);
    let month_start = format!("{}-01", today.get(..7).unwrap_or(today));
    let (mrr, _, _) = sum_pay(&month_start, today);
    let (today_revenue, _, _) = sum_pay(today, today);
    let expenses = sum_spend(from, to);
    let prev_expenses = sum_spend(&pfrom, &pto);

    let buckets = months(from, to);
    let n_months = buckets.len().max(1) as f64;
    let series = |f: &dyn Fn(&str, &str) -> f64| -> Vec<Point> {
        buckets
            .iter()
            .map(|(key, label)| Point {
                label: label.clone(),
                value: round2(f(&format!("{key}-01"), &format!("{key}-31"))),
            })
            .collect()
    };
    let rev_series = series(&|a, b| sum_pay(a, b).0);
    let exp_series = series(&|a, b| sum_spend(a, b));
    let cash_series: Vec<Point> = rev_series
        .iter()
        .zip(&exp_series)
        .map(|(r, e)| Point {
            label: r.label.clone(),
            value: round2(r.value - e.value),
        })
        .collect();

    let gross = fee;
    let net = gross - expenses;
    let burn = expenses / n_months;

    // Customers by email (lower case): first successful payment ever, and how many in the period.
    let mut first: HashMap<String, String> = HashMap::new();
    let mut in_range: HashMap<String, usize> = HashMap::new();
    for p in pays.iter().filter(|p| taken(&p.status)) {
        let Some(c) = p.customer.as_deref().map(str::to_lowercase) else {
            continue;
        };
        let e = first.entry(c.clone()).or_insert_with(|| p.day.clone());
        if p.day < *e {
            e.clone_from(&p.day);
        }
        if within(&p.day, from, to) {
            *in_range.entry(c).or_default() += 1;
        }
    }
    let new_customers = first.values().filter(|d| within(d, from, to)).count();
    let prev_new = first.values().filter(|d| within(d, &pfrom, &pto)).count();
    let returning = in_range.values().filter(|n| **n >= 2).count();
    let status_count = |s: &str| {
        pays.iter()
            .filter(|p| p.status == s && within(&p.day, from, to))
            .count() as f64
    };

    let mut m = BTreeMap::new();
    m.insert(
        "total_revenue",
        Metric {
            series: rev_series.clone(),
            ..with_delta(revenue, prev_revenue)
        },
    );
    m.insert("mrr", metric(mrr));
    m.insert("arr", metric(mrr * 12.0));
    m.insert("todays_revenue", metric(today_revenue));
    m.insert("revenue_growth_pct", metric(pct(revenue, prev_revenue)));
    m.insert(
        "aov",
        metric(if count > 0 {
            revenue / count as f64
        } else {
            0.0
        }),
    );
    m.insert(
        "gross_profit",
        Metric {
            series: rev_series,
            ..with_delta(gross, prev_fee)
        },
    );
    m.insert(
        "net_profit",
        Metric {
            series: cash_series.clone(),
            ..with_delta(net, prev_fee - prev_expenses)
        },
    );
    m.insert(
        "profit_margin_pct",
        metric(if revenue > 0.0 {
            net / revenue * 100.0
        } else {
            0.0
        }),
    );
    m.insert("ebitda", metric(net));
    m.insert(
        "break_even_status",
        metric(if net >= 0.0 { 1.0 } else { 0.0 }),
    );
    m.insert(
        "total_expenses",
        Metric {
            series: exp_series,
            ..with_delta(expenses, prev_expenses)
        },
    );
    m.insert(
        "variable_expenses",
        metric((expenses - k.fixed_monthly).max(0.0)),
    );
    m.insert("burn_rate", metric(burn));
    m.insert(
        "cash_flow",
        Metric {
            series: cash_series,
            ..metric(revenue - expenses)
        },
    );
    m.insert(
        "runway_months",
        metric(if burn > 0.0 {
            k.cash_in_bank / burn
        } else {
            0.0
        }),
    );
    m.insert("total_customers", metric(first.len() as f64));
    m.insert(
        "new_customers",
        with_delta(new_customers as f64, prev_new as f64),
    );
    m.insert("returning_customers", metric(returning as f64));
    m.insert(
        "successful_payments",
        metric(status_count("success") + status_count("partially-refunded")),
    );
    m.insert("failed_payments", metric(status_count("failed")));
    m.insert("pending_payments", metric(status_count("pending")));
    m.insert("refunds", metric(status_count("refunded")));
    m.insert("growth_rate", metric(pct(revenue, prev_revenue)));
    m.insert(
        "arpu",
        metric(if first.is_empty() {
            0.0
        } else {
            revenue / first.len() as f64
        }),
    );
    m
}

/// The dashboard's answer.
pub fn answer(
    from: &str,
    to: &str,
    metrics: &BTreeMap<&'static str, Metric>,
    k: Constants,
    ad_spend: f64,
    own: &[Value],
    told: &[Value],
) -> Value {
    json!({
        "from": from,
        "to": to,
        "metrics": metrics,
        "settings": { "cashInBank": k.cash_in_bank, "fixedExpensesMonthly": k.fixed_monthly, "adSpend": ad_spend },
        "own": own,
        "told": told,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pay(day: &str, status: &str, total: f64, fee: f64, who: &str) -> Pay {
        Pay {
            day: day.into(),
            status: status.into(),
            total,
            fee,
            customer: Some(who.into()),
        }
    }

    #[test]
    fn growth_is_relative_to_the_previous_period() {
        assert!((pct(150.0, 100.0) - 50.0).abs() < f64::EPSILON);
        assert!((pct(10.0, 0.0) - 100.0).abs() < f64::EPSILON);
        assert!(pct(0.0, 0.0).abs() < f64::EPSILON);
        assert_eq!(
            previous("2026-12-01", "2026-12-31"),
            ("2026-10-31".into(), "2026-11-30".into())
        );
    }

    #[test]
    fn months_cover_the_range() {
        let m = months("2026-11-15", "2027-01-02");
        assert_eq!(
            m.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(),
            vec!["Nov 26", "Dec 26", "Jan 27"]
        );
        assert!(months("nope", "2026-01-01").is_empty());
    }

    #[test]
    fn revenue_profit_burn_and_runway() {
        let pays = vec![
            pay("2026-11-05", "success", 1000.0, 50.0, "a@x.com"),
            pay("2026-12-03", "success", 2000.0, 100.0, "a@x.com"),
            pay("2026-12-12", "success", 500.0, 25.0, "B@x.com"),
            pay("2026-12-12", "failed", 900.0, 0.0, "c@x.com"),
            pay("2026-10-20", "success", 1500.0, 75.0, "d@x.com"),
        ];
        let spends = vec![
            Spend {
                day: "2026-11-10".into(),
                amount: 300.0,
            },
            Spend {
                day: "2026-12-01".into(),
                amount: 600.0,
            },
        ];
        let k = Constants {
            cash_in_bank: 9000.0,
            fixed_monthly: 200.0,
        };
        let m = compute(&pays, &spends, "2026-11-01", "2026-12-31", "2026-12-12", k);
        assert!((m["total_revenue"].value - 3500.0).abs() < f64::EPSILON);
        // The previous 61 days hold the October payment.
        assert_eq!(m["total_revenue"].delta_pct, Some(133.33));
        assert!((m["mrr"].value - 2500.0).abs() < f64::EPSILON);
        assert!((m["arr"].value - 30000.0).abs() < f64::EPSILON);
        assert!((m["todays_revenue"].value - 500.0).abs() < f64::EPSILON);
        assert!((m["aov"].value - 1166.67).abs() < f64::EPSILON);
        assert!((m["gross_profit"].value - 175.0).abs() < f64::EPSILON);
        assert!((m["net_profit"].value + 725.0).abs() < f64::EPSILON);
        assert!(m["break_even_status"].value.abs() < f64::EPSILON);
        assert!((m["total_expenses"].value - 900.0).abs() < f64::EPSILON);
        assert!((m["variable_expenses"].value - 700.0).abs() < f64::EPSILON);
        assert!((m["burn_rate"].value - 450.0).abs() < f64::EPSILON);
        assert!((m["runway_months"].value - 20.0).abs() < f64::EPSILON);
        assert!((m["cash_flow"].value - 2600.0).abs() < f64::EPSILON);
        assert_eq!(m["total_revenue"].series.len(), 2);
        assert!((m["cash_flow"].series[1].value - 1900.0).abs() < f64::EPSILON);
        assert!((m["total_customers"].value - 3.0).abs() < f64::EPSILON);
        assert!((m["new_customers"].value - 2.0).abs() < f64::EPSILON);
        assert!((m["returning_customers"].value - 1.0).abs() < f64::EPSILON);
        assert!((m["failed_payments"].value - 1.0).abs() < f64::EPSILON);
        assert!((m["successful_payments"].value - 3.0).abs() < f64::EPSILON);
    }

    #[test]
    fn no_spend_means_no_runway_figure() {
        let m = compute(
            &[],
            &[],
            "2026-12-01",
            "2026-12-31",
            "2026-12-12",
            Constants {
                cash_in_bank: 100.0,
                fixed_monthly: 0.0,
            },
        );
        assert!(m["runway_months"].value.abs() < f64::EPSILON);
        assert!(m["profit_margin_pct"].value.abs() < f64::EPSILON);
        assert!((m["break_even_status"].value - 1.0).abs() < f64::EPSILON);
    }
}
