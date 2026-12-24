//! The expense dashboard over the ledger: totals by compensation status, what is still owed to the people who paid,
//! this month against last month, and where the money went. Also the option lists the ledger form picks from.

use crate::money::round2;
use crate::rules::{number, text};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// One ledger expense as the dashboard reads it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    pub date: String,
    pub amount: f64,
    pub refunded: f64,
    pub compensated: f64,
    pub status: String,
    pub category: String,
    pub related_type: String,
    pub related_to: String,
    pub paid_by: String,
    pub method: String,
}

impl Entry {
    pub fn from_values(v: &Map<String, Value>) -> Self {
        Self {
            date: text(v, "date").unwrap_or_default(),
            amount: number(v, "amount"),
            refunded: number(v, "refundTotal"),
            compensated: number(v, "compensatedAmount"),
            status: text(v, "compensationStatus").unwrap_or_else(|| "pending".into()),
            category: text(v, "category").unwrap_or_default(),
            related_type: text(v, "relatedType").unwrap_or_default(),
            related_to: text(v, "relatedTo").unwrap_or_default(),
            paid_by: text(v, "paidBy").unwrap_or_default(),
            method: text(v, "compensationMethod").unwrap_or_default(),
        }
    }

    fn net(&self) -> f64 {
        self.amount - self.refunded
    }
}

fn within(day: &str, from: Option<&str>, to: Option<&str>) -> bool {
    from.is_none_or(|f| day >= f) && to.is_none_or(|t| day <= t)
}

fn breakdown(entries: &[&Entry], key: impl Fn(&Entry) -> String) -> Vec<Value> {
    let mut by: BTreeMap<String, (f64, u32)> = BTreeMap::new();
    for e in entries {
        let k = key(e);
        let slot = by
            .entry(if k.is_empty() {
                "UNSPECIFIED".into()
            } else {
                k
            })
            .or_default();
        slot.0 += e.amount;
        slot.1 += 1;
    }
    let mut rows: Vec<Value> = by
        .into_iter()
        .map(|(key, (total, count))| json!({ "key": key, "total": round2(total), "count": count }))
        .collect();
    rows.sort_by(|a, b| {
        b["total"]
            .as_f64()
            .partial_cmp(&a["total"].as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows
}

/// The ten largest of a breakdown by a name people typed; expenses without one are left out.
fn named(entries: &[&Entry], key: impl Fn(&Entry) -> String) -> Vec<Value> {
    let some: Vec<&Entry> = entries
        .iter()
        .copied()
        .filter(|e| !key(e).is_empty())
        .collect();
    let mut rows = breakdown(&some, key);
    rows.truncate(10);
    rows
}

/// Gross, refunded and net spend in the range, with the net by category.
pub fn summary(entries: &[Entry], from: Option<&str>, to: Option<&str>) -> Value {
    let picked: Vec<&Entry> = entries
        .iter()
        .filter(|e| within(&e.date, from, to))
        .collect();
    let gross: f64 = picked.iter().map(|e| e.amount).sum();
    let refunds: f64 = picked.iter().map(|e| e.refunded).sum();
    let mut by: BTreeMap<String, f64> = BTreeMap::new();
    for e in &picked {
        *by.entry(e.category.clone()).or_default() += e.net();
    }
    json!({
        "count": picked.len(),
        "gross": round2(gross),
        "refunds": round2(refunds),
        "net": round2(gross - refunds),
        "byCategory": by.into_iter().map(|(k, v)| json!({ "key": k, "total": round2(v) })).collect::<Vec<_>>(),
    })
}

/// The dashboard: counts and totals by compensation status, compensation paid and still owed, this month against
/// last (whatever the range), and breakdowns by category, related type and compensation method.
pub fn dashboard(entries: &[Entry], from: Option<&str>, to: Option<&str>, today: &str) -> Value {
    let picked: Vec<&Entry> = entries
        .iter()
        .filter(|e| within(&e.date, from, to))
        .collect();
    let mut by_status: BTreeMap<&str, (u32, f64, f64)> = ["pending", "partial", "full", "rejected"]
        .into_iter()
        .map(|s| (s, (0, 0.0, 0.0)))
        .collect();
    for e in &picked {
        if let Some(slot) = by_status.get_mut(e.status.as_str()) {
            slot.0 += 1;
            slot.1 += e.amount;
            slot.2 += e.compensated;
        }
    }
    let owed_total = by_status["pending"].1 + by_status["partial"].1;
    let owed_paid = by_status["pending"].2 + by_status["partial"].2;
    let compensation: f64 = picked.iter().map(|e| e.compensated).sum();
    let this_month = today.get(..7).unwrap_or_default();
    let last_month = if this_month.len() == 7 {
        portal_engine::calendar::shift_month(this_month, -1)
    } else {
        String::new()
    };
    let month_total = |m: &str| {
        round2(
            entries
                .iter()
                .filter(|e| e.date.starts_with(m))
                .map(|e| e.amount)
                .sum(),
        )
    };
    json!({
        "count": picked.len(),
        "total": round2(picked.iter().map(|e| e.amount).sum()),
        "byStatus": by_status.iter().map(|(k, (count, total, _))| (k.to_string(), json!({ "count": count, "total": round2(*total) }))).collect::<Map<String, Value>>(),
        "totalCompensation": round2(compensation),
        "pendingCompensation": round2((owed_total - owed_paid).max(0.0)),
        "currentMonth": month_total(this_month),
        "previousMonth": month_total(&last_month),
        "byCategory": breakdown(&picked, |e| e.category.clone()),
        "byRelatedType": breakdown(&picked, |e| e.related_type.clone()),
        "byRelatedTo": named(&picked, |e| e.related_to.clone()),
        "byPerson": named(&picked, |e| e.paid_by.clone()),
        "byCompensationMethod": breakdown(&picked, |e| e.method.clone()),
    })
}

/// The ledger's option lists before anyone edits them: (kind, key, label, active).
pub const DEFAULT_OPTIONS: [(&str, &str, &str, bool); 37] = [
    ("category", "FOOD_AND_BEVERAGE", "Food & beverage", true),
    ("category", "TRANSPORT", "Transport", true),
    ("category", "MARKETING", "Marketing", true),
    ("category", "EVENT_MATERIAL", "Event material", true),
    ("category", "EQUIPMENT", "Equipment", true),
    ("category", "STAFF", "Staff", true),
    ("category", "MISCELLANEOUS", "Miscellaneous", true),
    ("category", "RENT", "Rent", false),
    ("category", "SALARY", "Salary", false),
    ("category", "UTILITIES", "Utilities", false),
    ("category", "SOFTWARE", "Software", false),
    ("category", "TRAVEL", "Travel", false),
    ("category", "LOGISTICS", "Logistics", false),
    ("category", "OFFICE", "Office", false),
    ("category", "PROFESSIONAL_FEES", "Professional fees", false),
    ("category", "OTHER", "Other", false),
    ("payment-method", "UPI", "UPI", true),
    ("payment-method", "BANK_TRANSFER", "Bank transfer", true),
    ("payment-method", "CASH", "Cash", true),
    ("payment-method", "CARD", "Card", true),
    ("payment-method", "CHEQUE", "Cheque", true),
    ("payment-method", "OTHER", "Other", true),
    ("compensation-method", "CASH", "Cash", true),
    (
        "compensation-method",
        "BANK_TRANSFER",
        "Bank transfer",
        true,
    ),
    ("compensation-method", "UPI", "UPI", true),
    ("compensation-method", "COUPON", "Coupon", true),
    ("compensation-method", "VOUCHER", "Voucher", true),
    (
        "compensation-method",
        "WALLET_CREDIT",
        "Wallet credit",
        true,
    ),
    ("compensation-method", "REFUND", "Refund", true),
    ("compensation-method", "ADJUSTMENT", "Adjustment", true),
    (
        "compensation-method",
        "NOT_COMPENSATED",
        "Not compensated",
        true,
    ),
    ("related-type", "PROJECT", "Project", true),
    ("related-type", "CLIENT", "Client", true),
    ("related-type", "DEAL", "Deal", true),
    ("related-type", "EVENT", "Event", true),
    ("related-type", "TEAM", "Team", true),
    ("related-type", "OTHER", "Other", true),
];

/// The built-in options with the organization's saved ones over them (same kind and key), grouped by kind.
/// Each option says whether it was saved (`id`) so the settings page can edit it.
pub fn merged_options(saved: &[(String, Map<String, Value>)]) -> Value {
    let mut out: BTreeMap<(String, String), Value> = BTreeMap::new();
    for (i, (kind, key, label, active)) in DEFAULT_OPTIONS.iter().enumerate() {
        out.insert(
            ((*kind).into(), (*key).into()),
            json!({ "kind": kind, "key": key, "label": label, "active": active, "sortOrder": i, "id": null, "builtIn": true }),
        );
    }
    for (id, v) in saved {
        let (Some(kind), Some(key)) = (text(v, "kind"), text(v, "key")) else {
            continue;
        };
        let built_in = out.contains_key(&(kind.clone(), key.clone()));
        out.insert(
            (kind.clone(), key.clone()),
            json!({
                "kind": kind, "key": key,
                "label": text(v, "label").unwrap_or_else(|| key.clone()),
                "active": v.get("active").and_then(Value::as_bool).unwrap_or(true),
                "sortOrder": v.get("sortOrder").and_then(Value::as_f64).unwrap_or(100.0),
                "id": id, "builtIn": built_in,
            }),
        );
    }
    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for ((kind, _), v) in out {
        grouped.entry(kind).or_default().push(v);
    }
    for list in grouped.values_mut() {
        list.sort_by(|a, b| {
            a["sortOrder"]
                .as_f64()
                .partial_cmp(&b["sortOrder"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    json!(grouped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(date: &str, amount: f64, compensated: f64, status: &str, category: &str) -> Entry {
        Entry {
            date: date.into(),
            amount,
            compensated,
            status: status.into(),
            category: category.into(),
            ..Entry::default()
        }
    }

    fn sample() -> Vec<Entry> {
        vec![
            e("2026-12-02", 1000.0, 0.0, "pending", "TRANSPORT"),
            e("2026-12-05", 500.0, 200.0, "partial", "MARKETING"),
            e("2026-12-07", 300.0, 300.0, "full", "TRANSPORT"),
            e("2026-11-20", 800.0, 0.0, "rejected", "STAFF"),
            Entry {
                refunded: 100.0,
                ..e("2026-11-25", 400.0, 0.0, "pending", "TRANSPORT")
            },
        ]
    }

    #[test]
    fn the_summary_nets_refunds() {
        let s = summary(&sample(), Some("2026-11-01"), Some("2026-11-30"));
        assert_eq!(s["gross"], 1200.0);
        assert_eq!(s["refunds"], 100.0);
        assert_eq!(s["net"], 1100.0);
        assert_eq!(s["count"], 2);
    }

    #[test]
    fn the_dashboard_counts_what_is_still_owed() {
        let d = dashboard(&sample(), None, None, "2026-12-12");
        assert_eq!(d["byStatus"]["pending"]["count"], 2);
        assert_eq!(d["byStatus"]["pending"]["total"], 1400.0);
        assert_eq!(d["totalCompensation"], 500.0);
        // pending 1400 + partial 500 − 200 already paid back
        assert_eq!(d["pendingCompensation"], 1700.0);
        assert_eq!(d["currentMonth"], 1800.0);
        assert_eq!(d["previousMonth"], 1200.0);
        assert_eq!(d["byCategory"][0]["key"], "TRANSPORT");
        assert_eq!(d["byCategory"][0]["total"], 1700.0);
        assert_eq!(d["byRelatedType"][0]["key"], "UNSPECIFIED");
    }

    #[test]
    fn months_ignore_the_range_filter() {
        let d = dashboard(&sample(), Some("2026-12-06"), None, "2026-12-12");
        assert_eq!(d["count"], 1);
        assert_eq!(d["currentMonth"], 1800.0);
    }

    #[test]
    fn saved_options_override_the_defaults() {
        let saved = json!({ "kind": "category", "key": "RENT", "label": "Office rent", "active": true, "sortOrder": 1 });
        let extra = json!({ "kind": "category", "key": "CLOUD", "label": "Cloud", "active": true });
        let o = merged_options(&[
            ("a".into(), saved.as_object().unwrap().clone()),
            ("b".into(), extra.as_object().unwrap().clone()),
        ]);
        let cats = o["category"].as_array().unwrap();
        let rent = cats.iter().find(|c| c["key"] == "RENT").unwrap();
        assert_eq!(rent["label"], "Office rent");
        assert_eq!(rent["active"], true);
        assert_eq!(rent["builtIn"], true);
        assert!(
            cats.iter()
                .any(|c| c["key"] == "CLOUD" && c["builtIn"] == false)
        );
        assert_eq!(o["payment-method"].as_array().unwrap().len(), 6);
        assert!(
            o["compensation-method"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["key"] != "COINS")
        );
    }
}
