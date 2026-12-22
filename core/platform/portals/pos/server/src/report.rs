//! The sales and visitors report: takings by day, hour, cashier, item and payment type, and how many people came. Built
//! from the bills of a date range (voided bills are counted apart); the same numbers make the CSV.

use crate::desk::{Desk, bad, major, minor, num, text};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Sum {
    name: String,
    count: i64,
    qty: f64,
    total: i64,
}

type Groups = BTreeMap<String, Sum>;

fn add(groups: &mut Groups, key: &str, name: &str, qty: f64, total: i64) {
    let g = groups.entry(key.to_owned()).or_default();
    if g.name.is_empty() {
        name.clone_into(&mut g.name);
    }
    g.count += 1;
    g.qty += qty;
    g.total += total;
}

fn rows(groups: &Groups) -> Vec<Value> {
    groups
        .iter()
        .map(|(key, g)| json!({ "key": key, "name": if g.name.is_empty() { key } else { &g.name }, "bills": g.count, "qty": g.qty, "total": major(g.total) }))
        .collect()
}

fn day(s: &str, what: &str) -> ApiResult<String> {
    let ok = s.len() == 10
        && s.char_indices().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    if ok {
        Ok(s.to_owned())
    } else {
        Err(bad(what, "Use a date like 2026-12-31."))
    }
}

/// The report for the days `from` to `to` (both included), of one outlet or all.
pub async fn build(d: &Desk<'_>, from: &str, to: &str, outlet: &str) -> ApiResult<Value> {
    let (from, to) = (day(from, "from")?, day(to, "to")?);
    if from > to {
        return Err(bad("to", "The last day must not be before the first."));
    }
    let mut filter = doc! { "orgId": d.org, "deletedAt": mongodb::bson::Bson::Null, "values.soldAt": { "$gte": &from, "$lt": format!("{to}~") } };
    if !outlet.is_empty() {
        filter.insert("values.outlet", outlet);
    }
    let mut cursor =
        d.r.coll("sales")
            .find(filter)
            .sort(doc! { "values.soldAt": 1 })
            .limit(20_000)
            .await?;
    let names: BTreeMap<String, String> = d
        .find("staff", doc! {})
        .await?
        .into_iter()
        .map(|s| (s.id.clone(), text(&s.values, "name").to_owned()))
        .collect();
    let (mut by_day, mut by_hour, mut by_staff, mut by_item, mut by_pay) = (
        Groups::new(),
        Groups::new(),
        Groups::new(),
        Groups::new(),
        Groups::new(),
    );
    let (mut bills, mut takings, mut discounts, mut tax, mut refunded, mut voided) =
        (0_i64, 0_i64, 0_i64, 0_i64, 0_i64, 0_i64);
    let mut known = BTreeSet::new();
    let mut walk_ins = 0_i64;
    while cursor.advance().await? {
        let raw: Document = cursor.deserialize_current()?;
        let rec = RecordView::from_doc(&raw);
        let v = &rec.values;
        if text(v, "status") == "voided" {
            voided += 1;
            continue;
        }
        let net = minor(num(v, "total")) - minor(num(v, "refunded"));
        let when = text(v, "soldAt");
        bills += 1;
        takings += net;
        discounts += minor(num(v, "discount"));
        tax += minor(num(v, "tax"));
        refunded += minor(num(v, "refunded"));
        add(
            &mut by_day,
            when.get(..10).unwrap_or_default(),
            "",
            0.0,
            net,
        );
        add(
            &mut by_hour,
            when.get(11..13).unwrap_or_default(),
            "",
            0.0,
            net,
        );
        let cashier = text(v, "cashier");
        add(
            &mut by_staff,
            cashier,
            names.get(cashier).map_or("", String::as_str),
            0.0,
            net,
        );
        let who = [
            text(v, "customerPhone"),
            text(v, "customerEmail"),
            text(v, "customerName"),
        ]
        .into_iter()
        .find(|s| !s.is_empty());
        match who {
            Some(w) => {
                known.insert(w.to_lowercase());
            }
            None => walk_ins += 1,
        }
        let detail = raw.get_document("detail").ok();
        for line in detail
            .and_then(|x| x.get_array("lines").ok())
            .into_iter()
            .flatten()
            .filter_map(|b| b.as_document())
        {
            let key = line
                .get_str("item")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| line.get_str("name").unwrap_or_default());
            let qty = line
                .get_f64("qty")
                .or_else(|_| line.get_i32("qty").map(f64::from))
                .unwrap_or(0.0);
            let total = line
                .get_i64("total")
                .or_else(|_| line.get_i32("total").map(i64::from))
                .unwrap_or(0);
            add(
                &mut by_item,
                key,
                line.get_str("name").unwrap_or_default(),
                qty,
                total,
            );
        }
        for p in detail
            .and_then(|x| x.get_array("payments").ok())
            .into_iter()
            .flatten()
            .filter_map(|b| b.as_document())
        {
            let amount = p.get_f64("amount").unwrap_or(0.0);
            add(
                &mut by_pay,
                p.get_str("type").unwrap_or_default(),
                "",
                0.0,
                minor(amount),
            );
        }
    }
    let average = if bills > 0 { takings / bills } else { 0 };
    Ok(json!({
        "from": from, "to": to, "outlet": outlet, "currency": d.currency(),
        "bills": bills, "takings": major(takings), "discounts": major(discounts), "tax": major(tax), "refunded": major(refunded),
        "voided": voided, "average": major(average),
        "visitors": { "bills": bills, "customers": known.len(), "walkIns": walk_ins },
        "byDay": rows(&by_day), "byHour": rows(&by_hour), "byStaff": rows(&by_staff), "byItem": rows(&by_item), "byPayment": rows(&by_pay),
    }))
}

fn cell(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if safe.contains([',', '"', '\n']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

/// One of the report's tables (`day`, `hour`, `staff`, `item` or `payment`) as CSV.
pub fn csv(report: &Value, by: &str) -> ApiResult<String> {
    let key = match by {
        "day" => "byDay",
        "hour" => "byHour",
        "staff" => "byStaff",
        "item" => "byItem",
        "payment" => "byPayment",
        _ => return Err(bad("by", "Use day, hour, staff, item or payment.")),
    };
    let mut out = String::from("Key,Name,Bills,Quantity,Total\r\n");
    for r in report[key].as_array().into_iter().flatten() {
        let name = r["name"].as_str().unwrap_or_default();
        out.push_str(&format!(
            "{},{},{},{},{:.2}\r\n",
            cell(r["key"].as_str().unwrap_or_default()),
            cell(name),
            r["bills"],
            r["qty"],
            r["total"].as_f64().unwrap_or(0.0)
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_safe_in_a_spreadsheet() {
        assert_eq!(cell("Tea, large"), "\"Tea, large\"");
        assert_eq!(cell("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(cell("plain"), "plain");
    }

    #[test]
    fn dates_and_tables_are_checked() {
        assert!(day("2026-12-31", "from").is_ok());
        assert!(day("31-12-2026", "from").is_err());
        let r = json!({ "byDay": [{ "key": "2026-12-01", "name": "2026-12-01", "bills": 2, "qty": 0.0, "total": 12.5 }] });
        assert_eq!(
            csv(&r, "day").unwrap(),
            "Key,Name,Bills,Quantity,Total\r\n2026-12-01,2026-12-01,2,0.0,12.50\r\n"
        );
        assert!(csv(&r, "month").is_err());
    }
}
