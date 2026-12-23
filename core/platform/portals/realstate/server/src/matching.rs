//! Which units suit a buyer and which buyers suit a unit: budget, configuration, kind, place, area and facing, scored
//! out of 100 with the reasons people read.

use crate::kit::{Cx, Read, Values};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::{Value, json};
use std::collections::HashMap;

/// A score out of 100 and why, or `None` when the unit is no use to the buyer at all.
pub fn score(buyer: &Values, unit: &Values, project: &Values) -> Option<(i64, Vec<String>)> {
    let mut s = 0;
    let mut why = Vec::new();
    let price = unit.paise("price");
    let (min, max) = (buyer.paise("budgetMin"), buyer.paise("budgetMax"));
    if max > 0 {
        if price <= max {
            s += 40;
            why.push("Within budget".to_owned());
        } else if price * 100 <= max * 110 {
            s += 20;
            why.push("Up to 10% over budget".to_owned());
        } else if price * 100 > max * 125 {
            return None;
        } else {
            why.push("Over budget".to_owned());
        }
        if min > 0 && price * 100 < min * 80 {
            s -= 10;
        }
    } else {
        s += 20;
    }
    let kinds = buyer.list("kinds");
    if kinds.is_empty() {
        s += 5;
    } else if kinds.iter().any(|k| k == unit.s("kind")) {
        s += 10;
    } else {
        return None;
    }
    let configs = buyer.list("configurations");
    if configs.is_empty() {
        s += 12;
    } else if configs.iter().any(|c| c == unit.s("configuration")) {
        s += 25;
        why.push("Configuration wanted".to_owned());
    }
    let places = buyer.list("locations");
    let here = format!("{} {}", project.s("city"), project.s("locality")).to_lowercase();
    if places.is_empty() {
        s += 7;
    } else if places
        .iter()
        .any(|p| !p.trim().is_empty() && here.contains(&p.trim().to_lowercase()))
    {
        s += 15;
        why.push("In a place wanted".to_owned());
    }
    let area = unit.f("carpetArea").max(unit.f("plotArea"));
    if buyer.f("minArea") <= 0.0 || area >= buyer.f("minArea") {
        s += 5;
    }
    let facings = buyer.list("facings");
    if facings.is_empty() {
        s += 3;
    } else if facings.iter().any(|f| f == unit.s("facing")) {
        s += 5;
        why.push("Facing wanted".to_owned());
    }
    Some((s.clamp(0, 100), why))
}

async fn projects(cx: &Cx<'_>) -> ApiResult<HashMap<String, RecordView>> {
    let all = cx.find("projects", doc! {}, doc! {}).await?;
    Ok(all.into_iter().map(|p| (p.id.clone(), p)).collect())
}

/// Units a buyer could buy now, best first.
pub async fn for_buyer(cx: &Cx<'_>, id: &str) -> ApiResult<Value> {
    let buyer = cx.get("buyers", id).await?;
    let ps = projects(cx).await?;
    let units = cx
        .find("units", doc! { "$or": [{ "values.status": "available" }, { "values.status": "held", "values.holdFor": id }] }, doc! {})
        .await?;
    let mut out: Vec<(i64, Value)> = units
        .iter()
        .filter_map(|u| {
            let p = ps.get(u.values.s("project"))?;
            let (s, why) = score(&buyer.values, &u.values, &p.values)?;
            let v = &u.values;
            Some((s, json!({
                "id": u.id, "score": s, "why": why, "number": v.s("number"), "project": p.values.s("name"), "projectId": p.id, "tower": v.s("tower"),
                "floor": v.int("floor"), "configuration": v.s("configuration"), "kind": v.s("kind"), "carpetArea": v.f("carpetArea"), "facing": v.s("facing"),
                "price": v.f("price"), "status": v.s("status"),
            })))
        })
        .collect();
    out.sort_by(|a, b| {
        b.0.cmp(&a.0).then_with(|| {
            a.1["price"]
                .as_f64()
                .partial_cmp(&b.1["price"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    Ok(
        json!({ "buyer": { "id": buyer.id, "name": buyer.values.s("name") }, "matches": out.into_iter().take(50).map(|m| m.1).collect::<Vec<_>>() }),
    )
}

/// Buyers still looking who would suit a unit, best first.
pub async fn for_unit(cx: &Cx<'_>, id: &str) -> ApiResult<Value> {
    let unit = cx.get("units", id).await?;
    let project = cx.get("projects", unit.values.s("project")).await?;
    let buyers = cx
        .find(
            "buyers",
            doc! { "values.stage": { "$nin": ["booked", "lost"] } },
            doc! {},
        )
        .await?;
    let mut out: Vec<(i64, Value)> = buyers
        .iter()
        .filter_map(|b| {
            let (s, why) = score(&b.values, &unit.values, &project.values)?;
            let v = &b.values;
            Some((s, json!({ "id": b.id, "score": s, "why": why, "name": v.s("name"), "phone": v.s("phone"), "email": v.s("email"), "stage": v.s("stage"), "budgetMax": v.f("budgetMax"), "assignedTo": v.s("assignedTo") })))
        })
        .collect();
    out.sort_by_key(|o| std::cmp::Reverse(o.0));
    Ok(
        json!({ "unit": { "id": unit.id, "number": unit.values.s("number"), "price": unit.values.f("price") }, "matches": out.into_iter().take(50).map(|m| m.1).collect::<Vec<_>>() }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::values;

    #[test]
    fn scores_what_a_buyer_wants() {
        let project = values(json!({ "city": "Pune", "locality": "Baner" }));
        let unit = values(
            json!({ "price": 9_000_000, "kind": "apartment", "configuration": "2bhk", "carpetArea": 900, "facing": "east" }),
        );
        let all = values(
            json!({ "budgetMax": 10_000_000, "kinds": ["apartment"], "configurations": ["2bhk"], "locations": ["baner"], "minArea": 800, "facings": ["east"] }),
        );
        assert_eq!(score(&all, &unit, &project).unwrap().0, 100);
        let nothing = values(json!({}));
        assert_eq!(score(&nothing, &unit, &project).unwrap().0, 52);
        let villa = values(json!({ "kinds": ["villa"] }));
        assert!(score(&villa, &unit, &project).is_none());
        let poor = values(json!({ "budgetMax": 7_000_000 }));
        assert!(score(&poor, &unit, &project).is_none());
        let close = values(json!({ "budgetMax": 8_500_000, "budgetMin": 8_000_000 }));
        let (s, why) = score(&close, &unit, &project).unwrap();
        assert_eq!((s, why[0].as_str()), (52, "Up to 10% over budget"));
        let over = values(json!({ "budgetMax": 7_500_000, "budgetMin": 20_000_000 }));
        let (s, why) = score(&over, &unit, &project).unwrap();
        assert_eq!((s, why[0].as_str()), (22, "Over budget"));
    }
}
