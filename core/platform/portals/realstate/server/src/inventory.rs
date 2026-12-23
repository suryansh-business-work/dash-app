//! The inventory: units made a tower at a time, the stacking plan of a project, and the locks on a unit. A unit
//! changes hands only here, with the version it was read at, so two people never hold or book the same unit.

use crate::kit::{Cx, Letter, Read, Values, bad, iso, ms_of, now_ms, refuse, rupees, values};
use crate::pricing::Base;
use crate::settings::Settings;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub const MODULE: &str = "units";
const HOUR: i64 = 3_600_000;

/// One unit on every floor: what the units at that place on the floor are like.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Position {
    pub kind: String,
    pub configuration: String,
    pub carpet_area: f64,
    pub built_up_area: f64,
    pub super_area: f64,
    pub facing: String,
    pub corner: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Generate {
    pub project: String,
    pub tower: String,
    pub floor_from: i64,
    pub floor_to: i64,
    pub positions: Vec<Position>,
    /// Left empty: available. `blocked` makes them not for sale.
    pub status: String,
}

/// The number of the unit at `position` (from 1) on `floor`: A-1203, A-003, A-B1-02.
pub fn number(tower: &str, floor: i64, position: usize) -> String {
    let head = if tower.is_empty() {
        String::new()
    } else {
        format!("{tower}-")
    };
    match floor {
        f if f < 0 => format!("{head}B{}-{position:02}", -f),
        0 => format!("{head}{position:03}"),
        f => format!("{head}{}", f * 100 + i64::try_from(position).unwrap_or(0)),
    }
}

/// Makes the units of floors `floor_from` to `floor_to` of a tower; numbers that exist are skipped.
pub async fn generate(cx: &Cx<'_>, g: &Generate) -> ApiResult<Value> {
    let project = cx.get("projects", &g.project).await?;
    let towers = project.values.list("towers");
    if !towers.is_empty() && !towers.contains(&g.tower) {
        return Err(bad(
            "tower",
            format!("Use one of the project's towers: {}.", towers.join(", ")),
        ));
    }
    if g.floor_to < g.floor_from || g.floor_from < -10 || g.floor_to > 300 {
        return Err(bad(
            "floorTo",
            "Use floors from -10 to 300, the last one not below the first.",
        ));
    }
    if g.positions.is_empty() || g.positions.len() > 99 {
        return Err(bad("positions", "Describe 1 to 99 units on a floor."));
    }
    let count = (g.floor_to - g.floor_from + 1) * i64::try_from(g.positions.len()).unwrap_or(0);
    if count > 2000 {
        return Err(bad("floorTo", "At most 2000 units at a time."));
    }
    let kinds = cx.r.choices(cx.org, MODULE, "kind");
    for (i, p) in g.positions.iter().enumerate() {
        if !kinds.iter().any(|(value, _)| *value == p.kind) {
            return Err(bad("positions", format!("Unit {}: choose a kind.", i + 1)));
        }
        if p.carpet_area <= 0.0 {
            return Err(bad(
                "positions",
                format!("Unit {}: give the carpet area.", i + 1),
            ));
        }
    }
    let status = if g.status == "blocked" {
        "blocked"
    } else {
        "available"
    };
    let there: HashSet<String> = cx
        .find(MODULE, doc! { "values.project": &project.id }, doc! {})
        .await?
        .into_iter()
        .map(|u| u.values.s("number").to_owned())
        .collect();
    let (mut made, mut skipped) = (0, Vec::new());
    for floor in g.floor_from..=g.floor_to {
        for (i, p) in g.positions.iter().enumerate() {
            let n = number(&g.tower, floor, i + 1);
            if there.contains(&n) {
                skipped.push(n);
                continue;
            }
            let mut v = values(json!({
                "number": n, "project": project.id, "tower": g.tower, "floor": floor, "kind": p.kind, "carpetArea": p.carpet_area,
                "corner": p.corner, "status": status, "parking": 0,
            }));
            for (k, x) in [
                ("builtUpArea", p.built_up_area),
                ("superArea", p.super_area),
            ] {
                if x > 0.0 {
                    v.insert(k.into(), json!(x));
                }
            }
            for (k, x) in [("configuration", &p.configuration), ("facing", &p.facing)] {
                if !x.is_empty() {
                    v.insert(k.into(), json!(x));
                }
            }
            let price = Base::of(&project.values, &v).price();
            v.insert("price".into(), rupees(price));
            cx.create(MODULE, v).await?;
            made += 1;
        }
    }
    Ok(json!({ "made": made, "skipped": skipped }))
}

fn card(u: &RecordView, buyers: &BTreeMap<String, String>) -> Value {
    let v = &u.values;
    let holder = buyers
        .get(v.s("holdFor"))
        .or_else(|| buyers.get(v.s("buyer")));
    json!({
        "id": u.id, "number": v.s("number"), "floor": v.int("floor"), "status": v.s("status"), "kind": v.s("kind"),
        "configuration": v.s("configuration"), "carpetArea": v.f("carpetArea"), "facing": v.s("facing"), "price": v.f("price"),
        "heldBy": v.s("heldBy"), "holdUntil": v.s("holdUntil"), "holdNote": v.s("holdNote"), "who": holder, "booking": v.s("booking"),
    })
}

/// The stacking plan: each tower's floors from the top, each floor's units, and how many units stand where.
pub async fn page(cx: &Cx<'_>, project: &str) -> ApiResult<Value> {
    let p = cx.get("projects", project).await?;
    let units = cx
        .find(
            MODULE,
            doc! { "values.project": &p.id },
            doc! { "values.number": 1 },
        )
        .await?;
    let ids: Vec<&str> = units
        .iter()
        .flat_map(|u| [u.values.s("holdFor"), u.values.s("buyer")])
        .filter(|s| !s.is_empty())
        .collect();
    let buyers: BTreeMap<String, String> = cx
        .find("buyers", doc! { "_id": { "$in": ids } }, doc! {})
        .await?
        .into_iter()
        .map(|b| (b.id, b.values.s("name").to_owned()))
        .collect();
    let mut towers: BTreeMap<String, BTreeMap<i64, Vec<Value>>> = BTreeMap::new();
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let mut worth: BTreeMap<String, f64> = BTreeMap::new();
    for u in &units {
        let tower = towers.entry(u.values.s("tower").to_owned()).or_default();
        tower
            .entry(u.values.int("floor"))
            .or_default()
            .push(card(u, &buyers));
        *counts.entry(u.values.s("status").to_owned()).or_default() += 1;
        *worth.entry(u.values.s("status").to_owned()).or_default() += u.values.f("price");
    }
    let order = p.values.list("towers");
    let mut names: Vec<String> = towers.keys().cloned().collect();
    names.sort_by_key(|n| order.iter().position(|o| o == n).unwrap_or(usize::MAX));
    let towers: Vec<Value> = names
        .iter()
        .map(|name| {
            let floors: Vec<Value> = towers[name]
                .iter()
                .rev()
                .map(|(f, us)| json!({ "floor": f, "units": us }))
                .collect();
            json!({ "name": name, "floors": floors })
        })
        .collect();
    Ok(json!({
        "project": { "id": p.id, "name": p.values.s("name"), "code": p.values.s("code"), "towers": order },
        "towers": towers, "counts": counts, "worth": worth, "total": units.len(),
    }))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Lock {
    pub buyer: String,
    pub hours: i64,
    pub note: String,
}

/// hold, release, reserve, block or free a unit.
pub async fn step(cx: &Cx<'_>, id: &str, step: &str, lock: &Lock) -> ApiResult<RecordView> {
    let unit = cx.get(MODULE, id).await?;
    let status = unit.values.s("status").to_owned();
    let mine = unit.values.s("heldBy") == cx.email();
    let set: Values = match step {
        "hold" => {
            if status != "available" {
                return Err(refuse(format!(
                    "Unit {} is not available.",
                    unit.values.s("number")
                )));
            }
            let buyer = cx
                .get("buyers", &lock.buyer)
                .await
                .map_err(|_| bad("buyer", "Choose the buyer it is held for."))?;
            let s = Settings::load(cx).await?;
            let hours = if lock.hours <= 0 {
                s.hold_hours
            } else {
                lock.hours
            };
            if hours > s.hold_hours && !cx.boss {
                return Err(bad(
                    "hours",
                    format!("Hold for at most {} hours.", s.hold_hours),
                ));
            }
            if !(1..=720).contains(&hours) {
                return Err(bad("hours", "Hold for 1 to 720 hours."));
            }
            let held = cx
                .find(
                    MODULE,
                    doc! { "values.holdFor": &buyer.id, "values.status": "held" },
                    doc! {},
                )
                .await?;
            if i64::try_from(held.len()).unwrap_or(i64::MAX) >= s.holds_per_buyer {
                return Err(refuse(format!(
                    "{} already has {} units on hold.",
                    buyer.values.s("name"),
                    held.len()
                )));
            }
            values(
                json!({ "status": "held", "heldBy": cx.email(), "holdFor": buyer.id, "holdUntil": iso(now_ms() + hours * HOUR), "holdNote": lock.note.trim() }),
            )
        }
        "release" => {
            if !matches!(status.as_str(), "held" | "reserved") {
                return Err(refuse("Only a unit on hold or reserved can be released."));
            }
            if status == "reserved" || !mine {
                cx.boss_only("release a unit somebody else holds")?;
            }
            free()
        }
        "reserve" | "block" => {
            cx.boss_only("reserve units or take them off sale")?;
            if !matches!(status.as_str(), "available" | "held") {
                return Err(refuse(format!(
                    "Unit {} is {status}.",
                    unit.values.s("number")
                )));
            }
            if lock.note.trim().is_empty() {
                return Err(bad("note", "Say why, for the team."));
            }
            let to = if step == "block" {
                "blocked"
            } else {
                "reserved"
            };
            values(
                json!({ "status": to, "heldBy": cx.email(), "holdFor": Value::Null, "holdUntil": Value::Null, "holdNote": lock.note.trim() }),
            )
        }
        "free" => {
            cx.boss_only("put units back on sale")?;
            if !matches!(status.as_str(), "blocked" | "reserved") {
                return Err(refuse(
                    "Only a reserved unit or one not for sale can be put back on sale.",
                ));
            }
            free()
        }
        _ => return Err(portal_engine::error::ApiError::not_found("No such step.")),
    };
    cx.save(MODULE, &unit, set).await
}

fn free() -> Values {
    values(
        json!({ "status": "available", "heldBy": Value::Null, "holdFor": Value::Null, "holdUntil": Value::Null, "holdNote": Value::Null }),
    )
}

/// Puts units whose hold ran out back on sale, and tells whoever held them.
pub async fn expire(cx: &Cx<'_>) -> ApiResult<usize> {
    let held = cx
        .find(MODULE, doc! { "values.status": "held" }, doc! {})
        .await?;
    let now = now_ms();
    let mut n = 0;
    for u in held
        .into_iter()
        .filter(|u| ms_of(u.values.s("holdUntil")).is_some_and(|t| t <= now))
    {
        let by = u.values.s("heldBy").to_owned();
        // Somebody who booked or released it in the meantime wins.
        if cx.save(MODULE, &u, free()).await.is_err() {
            continue;
        }
        n += 1;
        let l = Letter::new(
            &by,
            "team",
            format!("Hold on unit {} ended", u.values.s("number")),
        )
        .line(format!(
            "The hold on unit {} ran out, so it is available again.",
            u.values.s("number")
        ));
        cx.notify(&l).await?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn numbers_units_as_people_read_them() {
        assert_eq!(number("A", 12, 3), "A-1203");
        assert_eq!(number("A", 1, 10), "A-110");
        assert_eq!(number("A", 0, 3), "A-003");
        assert_eq!(number("A", -1, 2), "A-B1-02");
        assert_eq!(number("", 5, 1), "501");
    }
}
