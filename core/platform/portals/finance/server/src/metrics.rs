//! What each figure of the Startup dashboard means and how it is worked out, and the figures only a person can give
//! (a score from a survey, the size of the waiting list): each with its name, unit, meaning and one value a month.

use crate::history;
use crate::money::round2;
use crate::orders::word;
use crate::routes::{obj, one_error};
use crate::rules;
use crate::startup::{Metric, Point, months, pct};
use crate::told;
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::calendar::parse_month;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const OWN: &str = "_finance_metrics";
/// The most figures of its own an organization keeps.
const MAX: u64 = 50;

/// The computed figures: key, what it tells, how it is worked out, and the setting it uses ("" for none).
const MEANINGS: &[(&str, &str, &str, &str)] = &[
    (
        "total_revenue",
        "Money customers paid in the period.",
        "Successful payments less what was refunded of them",
        "",
    ),
    (
        "mrr",
        "What came in this month so far.",
        "Revenue from the 1st of this month to today",
        "",
    ),
    ("arr", "A year at this month's pace.", "MRR x 12", ""),
    (
        "todays_revenue",
        "What came in today.",
        "Revenue of today",
        "",
    ),
    (
        "aov",
        "What one payment brings.",
        "Revenue / successful payments",
        "",
    ),
    (
        "arpu",
        "What one customer brings.",
        "Revenue / all customers so far",
        "",
    ),
    (
        "gross_profit",
        "The part of the sales that is yours.",
        "Fees of the successful payments",
        "",
    ),
    (
        "net_profit",
        "What is left after all costs.",
        "Gross profit - spend",
        "",
    ),
    (
        "profit_margin_pct",
        "How much of each sale is left.",
        "Net profit / revenue x 100",
        "",
    ),
    (
        "break_even_status",
        "Whether the period paid for itself.",
        "Above when net profit is 0 or more",
        "",
    ),
    (
        "total_expenses",
        "Everything the business spent.",
        "Ledger expenses less refunds + approved claims + released payroll",
        "",
    ),
    (
        "variable_expenses",
        "Costs that move with the business.",
        "Spend - fixed costs a month",
        "fixedExpensesMonthly",
    ),
    (
        "burn_rate",
        "What a month costs.",
        "Spend / months in the period",
        "",
    ),
    (
        "runway_months",
        "How long the cash lasts at this pace.",
        "Cash in the bank / burn a month",
        "cashInBank",
    ),
    (
        "cash_flow",
        "What came in less what went out.",
        "Revenue - spend",
        "",
    ),
    (
        "total_customers",
        "Everyone who ever paid.",
        "Different email addresses (or names) on successful payments",
        "",
    ),
    (
        "new_customers",
        "Who paid for the first time in the period.",
        "Customers whose first payment is in the period",
        "",
    ),
    (
        "returning_customers",
        "Who came back in the period.",
        "Customers with 2 or more payments in the period",
        "",
    ),
    (
        "successful_payments",
        "Payments that came in.",
        "Payments with the status success or partly refunded",
        "",
    ),
    (
        "failed_payments",
        "Payments that did not come in.",
        "Payments with the status failed",
        "",
    ),
    (
        "refunds",
        "Payments given back in full.",
        "Payments with the status refunded",
        "",
    ),
];

/// A figure a person gives, and its value for one month.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OwnMetric {
    /// The figure's key to change it; empty for a new one.
    pub key: String,
    pub label: String,
    /// number (the default), money or pct.
    pub unit: String,
    /// Where it stands on the dashboard, like Sales, Marketing or Product.
    pub group: String,
    /// What it tells.
    pub meaning: String,
    /// How it is worked out.
    pub formula: String,
    /// The month the value is for, `YYYY-MM`.
    pub month: String,
    /// Empty takes the month's value away.
    pub value: Option<f64>,
}

/// "Net promoter score" as a key: `net_promoter_score`.
fn key_for(label: &str) -> String {
    rules::option_key(label).to_lowercase()
}

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(OWN)
}

async fn all(records: &Records, org: &str) -> ApiResult<Vec<Document>> {
    Ok(coll(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "group": 1, "label": 1 })
        .await?
        .try_collect()
        .await?)
}

/// The months with a value, the earliest first.
fn values_of(d: &Document) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = d
        .get_document("values")
        .into_iter()
        .flatten()
        .filter_map(|(m, v)| Some((m.clone(), v.as_f64()?)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn shown(d: &Document) -> Value {
    let values: Vec<Value> = values_of(d)
        .into_iter()
        .map(|(month, value)| json!({ "month": month, "value": value }))
        .collect();
    json!({
        "key": word(d, "key"), "label": word(d, "label"), "unit": word(d, "unit"), "group": word(d, "group"),
        "meaning": word(d, "meaning"), "formula": word(d, "formula"), "values": values,
    })
}

/// `GET …/metrics`: what the computed figures mean, and the organization's own figures with their months.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let computed: Vec<Value> = MEANINGS
        .iter()
        .map(|(key, meaning, formula, setting)| {
            json!({
                "key": key, "meaning": meaning, "formula": formula,
                "setting": Some(setting).filter(|s| !s.is_empty()),
            })
        })
        .chain(told::COUNTED.iter().map(|(key, label, _, _, meaning, formula)| {
            json!({
                "key": key, "label": label, "meaning": meaning, "setting": null,
                "formula": format!("{formula}. Add a figure of your own with this name to enter it by hand instead."),
            })
        }))
        .collect();
    let own: Vec<Value> = all(records, org).await?.iter().map(shown).collect();
    Ok(json!({ "computed": computed, "own": own }))
}

/// One figure as the dashboard shows it: the last value up to the period's end, its change on the value before, and
/// the months of the period that have one.
fn metric_of(d: &Document, last: &str, span: &[(String, String)]) -> Option<Metric> {
    let mut known = values_of(d);
    known.retain(|(m, _)| m.as_str() <= last);
    let (_, value) = known.last()?;
    let before = known.len().checked_sub(2).map(|i| known[i].1);
    let series = span
        .iter()
        .filter_map(|(month, label)| {
            let (_, value) = known.iter().find(|(m, _)| m == month)?;
            Some(Point {
                label: label.clone(),
                value: *value,
            })
        })
        .collect();
    Some(Metric {
        value: *value,
        delta_pct: before.map(|b| round2(pct(*value, b))),
        series,
    })
}

/// The organization's own figures for a period, and those counted from other portals. A figure entered by hand under
/// the name of a counted one stands in its place for every period it has a value in.
pub async fn in_period(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
) -> ApiResult<(Vec<Value>, Vec<Value>)> {
    let last = to.get(..7).unwrap_or_default();
    let span = months(from, to);
    let figures = all(records, org).await?;
    let by_hand: Vec<String> = figures
        .iter()
        .filter(|d| {
            let known = values_of(d);
            known.iter().any(|(m, _)| span.iter().any(|(s, _)| s == m))
        })
        .map(|d| word(d, "key").to_owned())
        .collect();
    let told = told::figures(records, org, from, to, &by_hand).await?;
    let counted = |d: &Document| told.iter().any(|t| t["key"] == word(d, "key"));
    let own = figures
        .iter()
        .filter(|d| !counted(d))
        .map(|d| {
            let mut row = shown(d);
            row["metric"] = json!(metric_of(d, last, &span));
            row
        })
        .collect();
    Ok((own, told))
}

fn problem(m: &OwnMetric) -> Option<(&'static str, &'static str)> {
    let long = |s: &str, max: usize| s.chars().count() > max;
    let checks = [
        (
            long(&m.label, 80) || key_for(&m.label).is_empty(),
            "label",
            "Name the figure (up to 80 letters and digits).",
        ),
        (
            !matches!(m.unit.as_str(), "" | "number" | "money" | "pct"),
            "unit",
            "Choose a number, money or percent.",
        ),
        (long(&m.group, 40), "group", "At most 40 characters."),
        (long(&m.meaning, 500), "meaning", "At most 500 characters."),
        (long(&m.formula, 500), "formula", "At most 500 characters."),
        (parse_month(&m.month).is_none(), "month", "Pick a month."),
        (
            m.value.is_some_and(|v| !v.is_finite()),
            "value",
            "Enter a number.",
        ),
    ];
    let (_, field, why) = checks.into_iter().find(|(bad, _, _)| *bad)?;
    Some((field, why))
}

/// Adds a figure, or changes one and its value for a month.
pub async fn save(records: &Records, org: &str, by: &str, m: &OwnMetric) -> ApiResult<Value> {
    if let Some((field, why)) = problem(m) {
        return Err(one_error(field, why));
    }
    let new = m.key.is_empty();
    let key = if new {
        key_for(&m.label)
    } else {
        m.key.clone()
    };
    let id = format!("{org}|{key}");
    let mine = doc! { "orgId": org };
    let before = coll(records)
        .find_one(doc! { "_id": &id, "orgId": org })
        .await?;
    if new && before.is_some() {
        return Err(one_error(
            "label",
            "There is a figure with this name already.",
        ));
    }
    if !new && before.is_none() {
        return Err(ApiError::not_found("This figure no longer exists."));
    }
    if new && coll(records).count_documents(mine).await? >= MAX {
        let why = format!("At most {MAX} figures. Delete one first.");
        return Err(one_error("label", &why));
    }
    let given = |s: &str, first: &str| {
        let s = s.trim();
        if s.is_empty() { first } else { s }.to_owned()
    };
    let mut set = doc! {
        "orgId": org, "key": &key, "label": m.label.trim(), "unit": given(&m.unit, "number"),
        "group": given(&m.group, "Other"), "meaning": m.meaning.trim(), "formula": m.formula.trim(),
        "by": by, "at": rules::now_rfc3339(),
    };
    let field = format!("values.{}", m.month);
    let change = if let Some(v) = m.value {
        set.insert(field, round2(v));
        doc! { "$set": set }
    } else {
        doc! { "$set": set, "$unset": { field: "" } }
    };
    coll(records)
        .update_one(doc! { "_id": &id }, change)
        .upsert(true)
        .await?;
    let was = before
        .as_ref()
        .and_then(|d| {
            values_of(d)
                .into_iter()
                .find(|(month, _)| *month == m.month)
        })
        .map(|(_, v)| v);
    let label = format!("{} ({})", m.label.trim(), m.month);
    let change = json!({ "label": label, "from": was, "to": m.value });
    history::note_as(records, org, by, "Own figures", vec![change]).await?;
    list(records, org).await
}

pub async fn remove(records: &Records, org: &str, by: &str, key: &str) -> ApiResult<Value> {
    let mine = doc! { "_id": format!("{org}|{key}"), "orgId": org };
    let Some(gone) = coll(records).find_one_and_delete(mine).await? else {
        return Err(ApiError::not_found("This figure no longer exists."));
    };
    let change = json!({ "label": "Deleted", "from": word(&gone, "label"), "to": null });
    history::note_as(records, org, by, "Own figures", vec![change]).await?;
    list(records, org).await
}

/// The numbers of the JSON text older settings kept.
fn numbers_in(raw: &str) -> Vec<(String, f64)> {
    serde_json::from_str::<Value>(raw)
        .map(obj)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(name, v)| Some((name, v.as_f64()?)))
        .filter(|(name, _)| !key_for(name).is_empty())
        .collect()
}

/// Figures older settings kept as JSON move to this list, as this month's values. Runs once per settings record.
pub async fn migrate(records: &Records) -> ApiResult<usize> {
    let old: Vec<Document> = records
        .coll("settings")
        .find(doc! { "values.manualMetrics": { "$type": "string" } })
        .await?
        .try_collect()
        .await?;
    let month = rules::today()[..7].to_owned();
    for d in &old {
        let org = word(d, "orgId");
        let raw = d
            .get_document("values")
            .map_or("", |v| word(v, "manualMetrics"));
        for (name, value) in numbers_in(raw) {
            let key = key_for(&name);
            let first = doc! {
                "orgId": org, "key": &key, "label": name, "unit": "number", "group": "Other", "meaning": "",
                "formula": "", "by": "", "at": rules::now_rfc3339(), "values": { &month: value },
            };
            coll(records)
                .update_one(
                    doc! { "_id": format!("{org}|{key}") },
                    doc! { "$setOnInsert": first },
                )
                .upsert(true)
                .await?;
        }
        records
            .coll("settings")
            .update_one(
                doc! { "_id": d.get("_id") },
                doc! { "$set": { "values.manualMetrics": Bson::Null } },
            )
            .await?;
    }
    Ok(old.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_needs_a_name_a_unit_and_a_month() {
        let good = OwnMetric {
            label: "Net promoter score".into(),
            month: "2026-12".into(),
            value: Some(42.0),
            ..OwnMetric::default()
        };
        assert!(problem(&good).is_none());
        assert_eq!(key_for(&good.label), "net_promoter_score");
        let long = "x".repeat(600);
        let wrong = |change: &dyn Fn(&mut OwnMetric)| {
            let mut m = good.clone();
            change(&mut m);
            problem(&m).map(|(field, _)| field)
        };
        assert_eq!(wrong(&|m| m.label = "—".into()), Some("label"));
        assert_eq!(wrong(&|m| m.unit = "miles".into()), Some("unit"));
        assert_eq!(wrong(&|m| m.group.clone_from(&long)), Some("group"));
        assert_eq!(wrong(&|m| m.meaning.clone_from(&long)), Some("meaning"));
        assert_eq!(wrong(&|m| m.formula.clone_from(&long)), Some("formula"));
        assert_eq!(wrong(&|m| m.month = "soon".into()), Some("month"));
        assert_eq!(wrong(&|m| m.value = Some(f64::INFINITY)), Some("value"));
    }

    #[test]
    fn older_settings_held_numbers_as_text() {
        let all = numbers_in("{\"nps\": 42, \"bad\": \"x\", \"—\": 1}");
        assert_eq!(all, vec![("nps".to_owned(), 42.0)]);
        assert!(numbers_in("not json").is_empty());
    }
}
