//! The plant: machine loads and packing batches, machines with their capacity and service plan, consumables taken from
//! stock as loads end, and the workload of each stage against what the machines and the branch can do.
//!
//! A load puts pieces that wait at one stage into one machine of the right kind, never more than its capacity. When it
//! ends, the pieces move on, the machine counts a cycle (and asks for a service every so many), and the chemicals of
//! the branch are taken from stock by the kilos washed. A pack closes pieces at packing and uses packing material.

use crate::flow::{self, Move};
use crate::kit::{
    Get, Values, conflict, find, invalid, must, next_in, now_ms, patch, rupees, stamp, vals,
};
use crate::notify;
use crate::price::Catalogue;
use crate::settings;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const STOCK: &str = "_laundry_stock";

/// The kinds of machine that do a stage.
pub fn machines_for(stage: &str) -> &'static [&'static str] {
    match stage {
        "washing" => &["washer"],
        "drying" => &["dryer"],
        "dry-cleaning" => &["dry-clean"],
        "ironing" => &["press", "steamer"],
        "packing" => &["folder"],
        _ => &[],
    }
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewBatch {
    /// load (a machine) or pack (packing).
    pub kind: String,
    /// The stage the pieces wait at: washing, drying, dry-cleaning or ironing for a load; packing for a pack.
    pub stage: String,
    /// Id of the machine (loads).
    #[serde(default)]
    pub machine: String,
    /// Tags of the pieces.
    pub tags: Vec<String>,
    #[serde(default)]
    pub program: String,
}

/// Starts a load or a pack.
pub async fn start(
    records: &Records,
    org: &str,
    b: &NewBatch,
    who: &Actor,
) -> ApiResult<RecordView> {
    if b.tags.is_empty() || b.tags.len() > 400 {
        return Err(invalid("tags", "Scan 1 to 400 pieces."));
    }
    let load = match b.kind.as_str() {
        "load" => true,
        "pack" => false,
        _ => return Err(invalid("kind", "Use load or pack.")),
    };
    if load && machines_for(&b.stage).is_empty() || !load && b.stage != "packing" {
        return Err(invalid("stage", "No machine does this stage."));
    }
    let mut items = Vec::with_capacity(b.tags.len());
    for tag in &b.tags {
        let item = flow::by_tag(records, org, tag).await?;
        if item.s("stage") != b.stage {
            return Err(conflict(format!(
                "{} is {}, not {}.",
                item.s("tag"),
                flow::label(item.s("stage")),
                flow::label(&b.stage)
            )));
        }
        if !item.s("batch").is_empty() && open_batch(records, org, item.s("batch")).await? {
            return Err(conflict(format!(
                "{} is already in a running batch.",
                item.s("tag")
            )));
        }
        if items.iter().any(|i: &RecordView| i.id == item.id) {
            continue;
        }
        items.push(item);
    }
    let weight = rupees(items.iter().map(|i| i.f("weightKg")).sum());
    let branch = items[0].s("branch").to_owned();
    if items.iter().any(|i| i.s("branch") != branch) {
        return Err(invalid("tags", "Every piece must be at one branch."));
    }
    let mut v = vals(json!({
        "kind": b.kind, "stage": b.stage, "pieces": items.len(), "weightKg": weight, "status": "running",
        "startedAt": stamp(now_ms()), "worker": who.email, "branch": branch,
    }));
    if load {
        let m = must(records, org, "machines", &b.machine).await?;
        if !machines_for(&b.stage).contains(&m.s("kind")) {
            return Err(invalid(
                "machine",
                format!("A {} does not do {}.", m.s("kind"), b.stage),
            ));
        }
        if m.s("status") != "ready" {
            return Err(conflict(format!("{} is {}.", m.s("name"), m.s("status"))));
        }
        if m.f("capacityKg") > 0.0 && weight > m.f("capacityKg") + 0.001 {
            return Err(invalid(
                "tags",
                format!(
                    "{weight} kg is more than {} takes ({} kg).",
                    m.s("name"),
                    m.f("capacityKg")
                ),
            ));
        }
        if items.iter().any(|i| i.s("branch") != m.s("branch")) {
            return Err(invalid(
                "tags",
                "Every piece must be at the machine's branch.",
            ));
        }
        v.insert("machine".into(), json!(m.id));
        v.insert("service".into(), json!(items[0].s("service")));
        patch(
            records,
            org,
            "machines",
            &m.id,
            &vals(json!({ "status": "running" })),
            who,
        )
        .await?;
    }
    if !b.program.trim().is_empty() {
        v.insert("program".into(), json!(b.program.trim()));
    }
    let prefix = if load { "L" } else { "P" };
    v.insert(
        "number".into(),
        json!(format!(
            "{prefix}{}",
            next_in(records, org, prefix).await? + 1000
        )),
    );
    let batch = records.create(org, "batches", &v, None, who).await?;
    for i in &items {
        patch(
            records,
            org,
            "items",
            &i.id,
            &vals(json!({ "batch": batch.id })),
            who,
        )
        .await?;
    }
    Ok(batch)
}

async fn open_batch(records: &Records, org: &str, id: &str) -> ApiResult<bool> {
    Ok(records
        .get(org, "batches", id)
        .await?
        .is_some_and(|b| b.s("status") == "running"))
}

/// Ends a load or pack: its pieces move on, the machine counts a cycle, consumables are taken from stock.
pub async fn finish(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<Value> {
    let b = must(records, org, "batches", id).await?;
    if b.s("status") != "running" {
        return Err(conflict("This batch is not running."));
    }
    let items = find(records, org, "items", json!({ "batch": id })).await?;
    let cat = Catalogue::load(records, org).await?;
    let mut moved = 0;
    for item in items.iter().filter(|i| i.s("stage") == b.s("stage")) {
        let service = cat
            .services
            .get(item.s("service"))
            .cloned()
            .unwrap_or_default();
        let Ok(to) = flow::next(&service.path(), item.s("stage"), flow::Act::Done, "") else {
            continue;
        };
        let m = Move {
            act: "done",
            by: &who.email,
            machine: b.s("machine"),
            batch: id,
            note: "",
        };
        flow::shift(records, org, item, &to, &m).await?;
        moved += 1;
    }
    let mut orders: Vec<&str> = items.iter().map(|i| i.s("order")).collect();
    orders.sort_unstable();
    orders.dedup();
    for o in orders {
        flow::rollup(records, org, o).await?;
    }
    let done = vals(json!({ "status": "done", "endedAt": stamp(now_ms()) }));
    let after = patch(records, org, "batches", id, &done, who).await?;
    let codes: Vec<String> = items
        .iter()
        .filter_map(|i| cat.services.get(i.s("service")).map(|s| s.code.clone()))
        .collect();
    let used = consume(
        records,
        org,
        b.s("branch"),
        b.s("kind"),
        b.f("weightKg"),
        b.f("pieces"),
        &codes,
        id,
        who,
    )
    .await?;
    if !b.s("machine").is_empty() {
        cycle(records, org, b.s("machine"), who).await?;
    }
    Ok(json!({ "batch": after.json(), "moved": moved, "used": used }))
}

/// Takes what a batch used from the branch's stock; tells the team about stock that fell to its reorder level.
#[allow(clippy::too_many_arguments)]
async fn consume(
    records: &Records,
    org: &str,
    branch: &str,
    kind: &str,
    kg: f64,
    pieces: f64,
    codes: &[String],
    batch: &str,
    who: &Actor,
) -> ApiResult<Vec<Value>> {
    let all = find(records, org, "consumables", json!({ "branch": branch })).await?;
    let mut used = vec![];
    for c in all {
        let only = c.s("forService");
        if !only.is_empty() && !codes.iter().any(|x| x == only) {
            continue;
        }
        let qty = rupees(if kind == "load" {
            c.f("perKg") * kg
        } else {
            c.f("perPiece") * pieces
        });
        if qty <= 0.0 {
            continue;
        }
        let after = move_stock(records, org, &c, -qty, "used", batch, who).await?;
        used.push(json!({ "name": c.s("name"), "qty": qty, "unit": c.s("unit"), "left": after.f("stock") }));
    }
    Ok(used)
}

/// Changes a consumable's stock and logs it; mails the team when it falls to its reorder level.
pub async fn move_stock(
    records: &Records,
    org: &str,
    c: &RecordView,
    qty: f64,
    kind: &str,
    note: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let before = c.f("stock");
    let left = rupees(before + qty);
    let after = patch(
        records,
        org,
        "consumables",
        &c.id,
        &vals(json!({ "stock": left })),
        who,
    )
    .await?;
    let at = now_ms();
    let log = doc! {
        "orgId": org, "consumable": &c.id, "branch": c.s("branch"), "qty": qty, "kind": kind, "note": note,
        "left": left, "by": &who.email, "at": at, "when": stamp(at),
    };
    records
        .db
        .collection::<Document>(STOCK)
        .insert_one(log)
        .await?;
    let reorder = c.f("reorderAt");
    if reorder > 0.0 && before > reorder && left <= reorder {
        let s = settings::load(records, org).await?;
        let subject = format!("Low stock: {}", c.s("name"));
        let body = format!(
            "{} is down to {left} {} (reorder at {reorder}).",
            c.s("name"),
            c.s("unit")
        );
        notify::team(records, org, &s, &subject, &body).await?;
    }
    Ok(after)
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StockChange {
    /// in (bought), out (used or thrown away) or count (what a count found).
    pub kind: String,
    pub qty: f64,
    #[serde(default)]
    pub note: String,
}

pub async fn change_stock(
    records: &Records,
    org: &str,
    id: &str,
    s: &StockChange,
    who: &Actor,
) -> ApiResult<RecordView> {
    let c = must(records, org, "consumables", id).await?;
    if !(0.0..=1_000_000.0).contains(&s.qty) {
        return Err(invalid("qty", "Use 0 to 1000000."));
    }
    let delta = match s.kind.as_str() {
        "in" => s.qty,
        "out" => -s.qty,
        "count" => s.qty - c.f("stock"),
        _ => return Err(invalid("kind", "Use in, out or count.")),
    };
    if c.f("stock") + delta < 0.0 {
        return Err(invalid(
            "qty",
            format!("Only {} {} in stock.", c.f("stock"), c.s("unit")),
        ));
    }
    move_stock(records, org, &c, delta, &s.kind, s.note.trim(), who).await
}

/// One more cycle of a machine; at each service interval a planned service is added (unless one is open).
async fn cycle(records: &Records, org: &str, machine: &str, who: &Actor) -> ApiResult<()> {
    let m = must(records, org, "machines", machine).await?;
    let cycles = m.f("cycles") + 1.0;
    let mut v = vals(json!({ "cycles": cycles }));
    if m.s("status") == "running" {
        v.insert("status".into(), json!("ready"));
    }
    let every = m.f("serviceEvery");
    if every > 0.0 && cycles % every == 0.0 {
        let today = records.today(org).await;
        let open = find(
            records,
            org,
            "maintenance",
            json!({ "machine": machine, "status": "planned" }),
        )
        .await?;
        if open.is_empty() {
            let job = vals(json!({
                "title": format!("Service after {cycles} cycles"), "machine": machine, "kind": "service",
                "status": "planned", "due": today,
            }));
            records.create(org, "maintenance", &job, None, who).await?;
        }
        v.insert("nextService".into(), json!(today));
    }
    patch(records, org, "machines", machine, &v, who).await?;
    Ok(())
}

/// A machine broke down, went for service or is back.
pub async fn machine_status(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    note: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let m = must(records, org, "machines", id).await?;
    if !matches!(status, "ready" | "down" | "service") {
        return Err(invalid("status", "Use ready, down or service."));
    }
    if m.s("status") == "running" && status != "down" {
        return Err(conflict("The machine is running a load. End it first."));
    }
    if status == "down" {
        let job = vals(json!({
            "title": format!("Repair: {}", if note.trim().is_empty() { "broke down" } else { note.trim() }),
            "machine": id, "kind": "repair", "status": "planned", "due": records.today(org).await,
        }));
        records.create(org, "maintenance", &job, None, who).await?;
        let s = settings::load(records, org).await?;
        let body = format!("{} broke down. {}", m.s("name"), note.trim());
        notify::team(
            records,
            org,
            &s,
            &format!("Machine down: {}", m.s("name")),
            body.trim(),
        )
        .await?;
    }
    patch(
        records,
        org,
        "machines",
        id,
        &vals(json!({ "status": status })),
        who,
    )
    .await
}

/// A maintenance job saved as done puts its machine back to work (from the generic screens).
pub async fn job_done(records: &Records, org: &str, job: &Values, who: &Actor) -> ApiResult<()> {
    let Some(m) = records.get(org, "machines", job.s("machine")).await? else {
        return Ok(());
    };
    let day = if job.s("doneOn").is_empty() {
        records.today(org).await
    } else {
        job.s("doneOn").to_owned()
    };
    let mut v = vals(json!({ "lastService": day }));
    if matches!(m.s("status"), "down" | "service") {
        v.insert("status".into(), json!("ready"));
    }
    patch(records, org, "machines", &m.id, &v, who).await?;
    Ok(())
}

/// The plant's workload: pieces waiting per stage, what each kind of machine must still run, overdue orders, and
/// pieces due by tomorrow against what the branch can do in a day.
pub async fn load(records: &Records, org: &str, branch: &str) -> ApiResult<Value> {
    let mut want = json!({});
    if !branch.is_empty() {
        want["branch"] = json!(branch);
    }
    let items = find(records, org, "items", want.clone()).await?;
    let open: Vec<&RecordView> = items
        .iter()
        .filter(|i| !matches!(i.s("stage"), "delivered" | "ready" | "out"))
        .collect();
    let mut stages: BTreeMap<String, (u32, f64, u32)> = BTreeMap::new();
    for i in &open {
        let e = stages.entry(i.s("stage").to_owned()).or_default();
        e.0 += 1;
        e.1 += i.f("weightKg");
        e.2 += u32::from(i.yes("express"));
    }
    let machines = find(records, org, "machines", want.clone()).await?;
    let mut kinds = vec![];
    for stage in ["washing", "drying", "dry-cleaning", "ironing"] {
        let (pieces, kg, _) = stages.get(stage).copied().unwrap_or_default();
        let fit: Vec<&RecordView> = machines
            .iter()
            .filter(|m| machines_for(stage).contains(&m.s("kind")))
            .collect();
        let working: Vec<&&RecordView> = fit
            .iter()
            .filter(|m| matches!(m.s("status"), "ready" | "running"))
            .collect();
        let hours = hours_needed(
            stage,
            f64::from(pieces),
            kg,
            &working
                .iter()
                .map(|m| (m.f("capacityKg"), m.f("piecesPerHour"), m.f("cycleMinutes")))
                .collect::<Vec<_>>(),
        );
        kinds.push(json!({
            "stage": stage, "pieces": pieces, "kg": rupees(kg), "machines": fit.len(), "working": working.len(),
            "hours": hours,
        }));
    }
    let now = stamp(now_ms());
    let tomorrow_end = stamp(now_ms() + 2 * 86_400_000);
    let mut ow = json!({});
    if !branch.is_empty() {
        ow["branch"] = json!(branch);
    }
    let orders = find(records, org, "orders", ow).await?;
    let active: Vec<&RecordView> = orders
        .iter()
        .filter(|o| matches!(o.s("status"), "received" | "processing"))
        .collect();
    let overdue: Vec<Value> = active
        .iter()
        .filter(|o| !o.s("dueAt").is_empty() && o.s("dueAt") < now.as_str())
        .map(|o| json!({ "id": o.id, "number": o.s("number"), "dueAt": o.s("dueAt"), "customer": o.s("customerName") }))
        .collect();
    let due_soon: f64 = active
        .iter()
        .filter(|o| o.s("dueAt") <= tomorrow_end.as_str())
        .map(|o| o.f("pieces"))
        .sum();
    let capacity = if branch.is_empty() {
        let all = find(records, org, "branches", json!({})).await?;
        all.iter().map(|b| b.f("dailyCapacity")).sum()
    } else {
        records
            .get(org, "branches", branch)
            .await?
            .map_or(0.0, |b| b.f("dailyCapacity"))
    };
    let stages: Vec<Value> = stages
        .into_iter()
        .map(|(s, (n, kg, express))| json!({ "stage": s, "pieces": n, "kg": rupees(kg), "express": express }))
        .collect();
    Ok(json!({
        "stages": stages, "machines": kinds, "overdue": overdue, "dueByTomorrow": due_soon,
        "dailyCapacity": capacity, "overCapacity": capacity > 0.0 && due_soon > capacity * 2.0,
    }))
}

/// Hours the working machines of a stage need for what waits there, `None` when no machine can do it. Loads are
/// run in parallel on every machine; a piece-per-hour machine (a press) takes pieces, the others take kilos.
pub fn hours_needed(
    stage: &str,
    pieces: f64,
    kg: f64,
    machines: &[(f64, f64, f64)],
) -> Option<f64> {
    if pieces <= 0.0 {
        return Some(0.0);
    }
    if machines.is_empty() {
        return None;
    }
    let per_hour: f64 = machines
        .iter()
        .map(|(cap, pph, minutes)| {
            if stage == "ironing" || *pph > 0.0 {
                pph.max(0.0)
            } else if *cap > 0.0 && *minutes > 0.0 {
                cap * 60.0 / minutes
            } else {
                0.0
            }
        })
        .sum();
    if per_hour <= 0.0 {
        return None;
    }
    let work = if stage == "ironing" {
        pieces
    } else {
        kg.max(pieces * 0.3)
    };
    Some((work / per_hour * 10.0).ceil() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machines_and_hours() {
        assert_eq!(machines_for("washing"), &["washer"]);
        assert_eq!(machines_for("ironing"), &["press", "steamer"]);
        assert!(machines_for("quality").is_empty());
        assert_eq!(machines_for("packing"), &["folder"]);
        assert_eq!(machines_for("drying"), &["dryer"]);
        assert_eq!(machines_for("dry-cleaning"), &["dry-clean"]);
        assert_eq!(hours_needed("washing", 0.0, 0.0, &[]), Some(0.0));
        assert_eq!(hours_needed("washing", 10.0, 5.0, &[]), None);
        // Two 10 kg washers of 60 minutes do 20 kg an hour: 30 kg is 1.5 h.
        assert_eq!(
            hours_needed(
                "washing",
                60.0,
                30.0,
                &[(10.0, 0.0, 60.0), (10.0, 0.0, 60.0)]
            ),
            Some(1.5)
        );
        assert_eq!(
            hours_needed("ironing", 90.0, 0.0, &[(0.0, 30.0, 0.0)]),
            Some(3.0)
        );
        assert_eq!(hours_needed("washing", 5.0, 5.0, &[(0.0, 0.0, 0.0)]), None);
    }
}
