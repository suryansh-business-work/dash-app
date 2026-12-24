//! The kitchen: a ticket (KOT) for each station of an order, and what making it used.

use crate::kit::{Get, conflict, find, must, next_in, now_ms, patch, refused, rupees, stamp, vals};
use crate::orders;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};
use std::collections::HashMap;

const STEPS: [&str; 4] = ["new", "preparing", "ready", "done"];

fn listed(lines: &[&RecordView]) -> String {
    let one = |l: &&RecordView| {
        let more: Vec<&str> = [l.s("options"), l.s("note")]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect();
        let more = if more.is_empty() {
            String::new()
        } else {
            format!(" ({})", more.join("; "))
        };
        format!("{} × {}{more}", l.f("quantity"), l.s("what"))
    };
    lines.iter().map(one).collect::<Vec<_>>().join("\n")
}

pub async fn ticket(
    records: &Records,
    org: &str,
    order: &RecordView,
    station: &str,
    lines: &[&RecordView],
    who: &Actor,
) -> ApiResult<RecordView> {
    let place = match order.s("table") {
        "" => order.s("kind").to_owned(),
        t => must(records, org, "tables", t).await?.s("name").to_owned(),
    };
    let number = format!("K{}", next_in(records, org, "tickets").await?);
    let v = vals(json!({
        "number": number, "order": order.id, "branch": order.s("branch"), "station": station, "status": "new", "items": listed(lines),
        "note": order.s("note").chars().take(200).collect::<String>(), "place": place, "recalled": false, "counted": false, "sentAt": stamp(now_ms()),
    }));
    records.create(org, "tickets", &v, None, who).await
}

/// The tickets of a station (or all) that are not handed over, the oldest first.
pub async fn board(records: &Records, org: &str, branch: &str, station: &str) -> ApiResult<Value> {
    let mut f = json!({ "status": { "$in": ["new", "preparing", "ready"] } });
    for (key, value) in [("branch", branch), ("station", station)] {
        if !value.is_empty() {
            f[key] = json!(value);
        }
    }
    let all = find(records, org, "tickets", f).await?;
    let all: Vec<Value> = all.iter().map(RecordView::json).collect();
    Ok(json!({ "tickets": all }))
}

/// Moves a ticket on: new, being made, ready, handed over.
pub async fn bump(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let t = must(records, org, "tickets", id).await?;
    let at = STEPS.iter().position(|s| *s == t.s("status"));
    let Some(next) = at.and_then(|i| STEPS.get(i + 1)) else {
        return Err(conflict("This ticket is over."));
    };
    let mut v = vals(json!({ "status": next }));
    match *next {
        "preparing" => v.insert("startedAt".into(), json!(stamp(now_ms()))),
        "ready" => v.insert("readyAt".into(), json!(stamp(now_ms()))),
        _ => None,
    };
    if *next == "ready" && !t.yes("counted") {
        used(records, org, &t, who).await?;
        v.insert("counted".into(), json!(true));
    }
    let after = patch(records, org, "tickets", id, &v, who).await?;
    if *next == "ready" {
        orders::progress(records, org, t.s("order"), who).await?;
    }
    Ok(after)
}

/// Takes a ticket back to the stove.
pub async fn recall(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let t = must(records, org, "tickets", id).await?;
    if !["ready", "done"].contains(&t.s("status")) {
        return Err(conflict("This ticket is not ready yet."));
    }
    let o = must(records, org, "orders", t.s("order")).await?;
    if !["preparing", "ready", "served"].contains(&o.s("status")) {
        return Err(conflict("This order already left."));
    }
    let v = vals(json!({ "status": "preparing", "recalled": true, "readyAt": null }));
    let after = patch(records, org, "tickets", id, &v, who).await?;
    orders::progress(records, org, t.s("order"), who).await?;
    Ok(after)
}

/// Writes down what a ticket used, by the recipes of its dishes.
async fn used(records: &Records, org: &str, t: &RecordView, who: &Actor) -> ApiResult<()> {
    let mut need: HashMap<String, f64> = HashMap::new();
    for l in find(records, org, "lines", json!({ "ticket": t.id })).await? {
        for r in find(records, org, "recipes", json!({ "dish": l.s("dish") })).await? {
            *need.entry(r.s("ingredient").to_owned()).or_default() +=
                r.f("quantity") * l.f("quantity");
        }
    }
    let day = records.today(org).await;
    for (id, quantity) in need {
        let Some(i) = records.get(org, "ingredients", &id).await? else {
            continue;
        };
        let quantity = (quantity * 1000.0).round() / 1000.0;
        let v = vals(json!({
            "name": i.s("name"), "ingredient": id, "item": i.s("item"), "quantity": quantity, "unit": i.s("unit"), "cost": rupees(quantity * i.f("cost")),
            "order": t.s("order"), "ticket": t.s("number"), "day": day,
        }));
        records.create(org, "usage", &v, None, who).await?;
    }
    Ok(())
}

/// A dish leaves its ticket; an empty ticket is cancelled.
pub async fn take_off(
    records: &Records,
    org: &str,
    line: &RecordView,
    boss: bool,
    who: &Actor,
) -> ApiResult<()> {
    let t = must(records, org, "tickets", line.s("ticket")).await?;
    if t.s("status") != "new" && !boss {
        return Err(refused(
            "The kitchen has begun. Ask an owner or admin to take it off.",
        ));
    }
    let all = find(records, org, "lines", json!({ "ticket": t.id })).await?;
    let left: Vec<&RecordView> = all.iter().filter(|l| l.id != line.id).collect();
    let v = if left.is_empty() {
        json!({ "status": "cancelled" })
    } else {
        json!({ "items": listed(&left) })
    };
    patch(records, org, "tickets", &t.id, &vals(v), who)
        .await
        .map(|_| ())
}

/// The order is cancelled: the kitchen stops.
pub async fn call_off(records: &Records, org: &str, order: &str, who: &Actor) -> ApiResult<()> {
    let open = json!({ "order": order, "status": { "$in": ["new", "preparing", "ready"] } });
    for t in find(records, org, "tickets", open).await? {
        let v = vals(json!({ "status": "cancelled" }));
        patch(records, org, "tickets", &t.id, &v, who).await?;
    }
    Ok(())
}

/// The guests sit somewhere else now.
pub async fn moved(
    records: &Records,
    org: &str,
    order: &str,
    place: &str,
    who: &Actor,
) -> ApiResult<()> {
    for t in find(records, org, "tickets", json!({ "order": order })).await? {
        let v = vals(json!({ "place": place }));
        patch(records, org, "tickets", &t.id, &v, who).await?;
    }
    Ok(())
}
