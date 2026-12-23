//! Material at each site. Items are written one per line: `cement | 500 | bag | 380 | 28` (material, quantity,
//! measure, rate, GST percent). Stock is what was received, less what was issued to the work and returned.

use crate::kit::{Cx, Read, paise_of, share};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub material: String,
    pub quantity: f64,
    pub measure: String,
    pub rate: f64,
    pub gst: f64,
}

fn num(s: &str) -> Option<f64> {
    s.trim()
        .trim_end_matches('%')
        .trim()
        .replace(',', "")
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

fn short(n: f64) -> String {
    let s = format!("{n:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The items of `text`; `priced` asks for a rate on every line.
pub fn parse(text: &str, priced: bool) -> Result<Vec<Item>, String> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let at = format!("Line {}", i + 1);
        let p: Vec<&str> = line.split('|').map(str::trim).collect();
        if p.len() < 3 || p.len() > 5 {
            return Err(format!(
                "{at}: write material | quantity | measure | rate | GST %."
            ));
        }
        let material = p[0].to_lowercase();
        if material.is_empty() || material.chars().count() > 80 {
            return Err(format!("{at}: name the material in at most 80 characters."));
        }
        let quantity = num(p[1])
            .filter(|q| *q > 0.0)
            .ok_or_else(|| format!("{at}: the quantity is a number above 0."))?;
        if p[2].is_empty() {
            return Err(format!(
                "{at}: say what it is measured in, such as bag or kg."
            ));
        }
        let rate = match p.get(3) {
            Some(r) if !r.is_empty() => {
                num(r).ok_or_else(|| format!("{at}: the rate is a number from 0."))?
            }
            _ if priced => return Err(format!("{at}: give the rate.")),
            _ => 0.0,
        };
        let gst = match p.get(4) {
            Some(g) if !g.is_empty() => num(g)
                .filter(|g| *g <= 28.0)
                .ok_or_else(|| format!("{at}: GST is a percent from 0 to 28."))?,
            _ => 18.0,
        };
        out.push(Item {
            material,
            quantity,
            measure: p[2].to_lowercase(),
            rate,
            gst,
        });
    }
    match out.len() {
        0 => Err("Write at least one item.".into()),
        n if n > 200 => Err("Use at most 200 items.".into()),
        _ => Ok(out),
    }
}

pub fn tidy(items: &[Item]) -> String {
    let line = |i: &Item| {
        format!(
            "{} | {} | {} | {} | {}",
            i.material,
            short(i.quantity),
            i.measure,
            short(i.rate),
            short(i.gst)
        )
    };
    items.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Amount and GST in paise.
pub fn sums(items: &[Item]) -> (i64, i64) {
    items.iter().fold((0, 0), |(a, g), i| {
        let amount = paise_of(i.quantity * i.rate);
        (a + amount, g + share(amount, i.gst))
    })
}

/// Per material at a site: (ordered, received, issued, returned, measure).
type Totals = BTreeMap<String, (f64, f64, f64, f64, String)>;

async fn totals(cx: &Cx<'_>, project: &str) -> ApiResult<Totals> {
    let docs = cx
        .find(
            "purchases",
            doc! { "values.project": project, "values.status": { "$ne": "cancelled" } },
            doc! {},
        )
        .await?;
    let mut t = Totals::new();
    for d in docs {
        let v = &d.values;
        if v.s("kind") == "order" && matches!(v.s("status"), "draft" | "approval") {
            continue;
        }
        for i in parse(v.s("items"), false).unwrap_or_default() {
            let e = t
                .entry(i.material)
                .or_insert((0.0, 0.0, 0.0, 0.0, i.measure.clone()));
            match v.s("kind") {
                "order" => e.0 += i.quantity,
                "receipt" => e.1 += i.quantity,
                "issue" => e.2 += i.quantity,
                _ => e.3 += i.quantity,
            }
        }
    }
    Ok(t)
}

/// What each material has at a site now.
pub async fn on_hand(cx: &Cx<'_>, project: &str) -> ApiResult<BTreeMap<String, f64>> {
    let t = totals(cx, project).await?;
    Ok(t.into_iter()
        .map(|(m, (_, r, i, back, _))| (m, r - i - back))
        .collect())
}

/// The stock page of a site.
pub async fn page(cx: &Cx<'_>, project: &str) -> ApiResult<Value> {
    let p = cx.get("projects", project).await?;
    let rows: Vec<Value> = totals(cx, project)
        .await?
        .into_iter()
        .map(|(m, (ordered, received, issued, back, measure))| {
            json!({ "material": m, "measure": measure, "ordered": ordered, "received": received, "issued": issued, "returned": back,
                "inStock": received - issued - back, "waiting": (ordered - received + back).max(0.0) })
        })
        .collect();
    Ok(json!({ "project": { "id": p.id, "name": p.values.s("name") }, "rows": rows }))
}

/// Marks purchase orders partly or fully received from the goods received against them.
pub async fn settle_orders(cx: &Cx<'_>) -> ApiResult<usize> {
    let open = cx
        .find("purchases", doc! { "values.kind": "order", "values.status": { "$in": ["approved", "part-received"] } }, doc! {})
        .await?;
    let mut changed = 0;
    for order in open {
        let receipts = cx
            .find("purchases", doc! { "values.order": &order.id, "values.kind": { "$in": ["receipt", "return"] }, "values.status": "done" }, doc! {})
            .await?;
        let mut got: BTreeMap<String, f64> = BTreeMap::new();
        for r in &receipts {
            let sign = if r.values.s("kind") == "return" {
                -1.0
            } else {
                1.0
            };
            for i in parse(r.values.s("items"), false).unwrap_or_default() {
                *got.entry(i.material).or_default() += sign * i.quantity;
            }
        }
        let wanted = parse(order.values.s("items"), false).unwrap_or_default();
        let all = wanted
            .iter()
            .all(|i| got.get(&i.material).copied().unwrap_or(0.0) + 1e-9 >= i.quantity);
        let some = got.values().any(|q| *q > 0.0);
        let status = if all {
            "received"
        } else if some {
            "part-received"
        } else {
            "approved"
        };
        if status != order.values.s("status") {
            cx.save(
                "purchases",
                &order,
                crate::kit::values(json!({ "status": status })),
            )
            .await?;
            changed += 1;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_items_and_adds_them_up() {
        let items = parse("Cement | 500 | Bag | 380 | 28\nsteel|2,000|kg|62\n\n", true).unwrap();
        assert_eq!(items[0].material, "cement");
        assert_eq!(items[1].quantity, 2000.0);
        assert_eq!(items[1].gst, 18.0);
        assert_eq!(
            sums(&items),
            (190_000_00 + 124_000_00, 53_200_00 + 22_320_00)
        );
        assert_eq!(
            tidy(&items).lines().next(),
            Some("cement | 500 | bag | 380 | 28")
        );
        assert_eq!(parse(&tidy(&items), true).unwrap(), items);
        assert_eq!(parse("sand | 3 | cum", false).unwrap()[0].rate, 0.0);
    }

    #[test]
    fn says_what_is_wrong() {
        for (text, priced, says) in [
            ("", true, "at least one"),
            ("a | 1", true, "write material"),
            (" | 1 | kg | 1", true, "name the material"),
            ("a | 0 | kg | 1", true, "quantity"),
            ("a | 1 |  | 1", true, "measured"),
            ("a | 1 | kg", true, "give the rate"),
            ("a | 1 | kg | x", true, "rate is"),
            ("a | 1 | kg | 1 | 40", true, "GST"),
        ] {
            let e = parse(text, priced).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        }
        let many = (0..201)
            .map(|_| "a | 1 | kg | 1")
            .collect::<Vec<_>>()
            .join("\n");
        assert!(parse(&many, true).unwrap_err().contains("200"));
    }
}
