//! A garment's way through the plant. Each piece follows the path of its service (received, its processing stages,
//! quality check, packing, ready); a worker scans its tag when a stage is done and it moves to the next one. Every
//! scan is logged: the log is the garment's history, the customer's tracking and the base of piece wages. Quality
//! may send a piece back (re-work), anyone may hold it or report it missing, and the order's status follows its
//! pieces.

use crate::kit::{Get, Values, conflict, find, invalid, missing, now_ms, patch, stamp, vals};
use crate::notify;
use crate::price::Catalogue;
use crate::settings::{self, PAID_STAGES};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SCANS: &str = "_laundry_scans";

/// What a scan does to a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Act {
    /// The current stage is done: the piece moves to the next one.
    Done,
    /// Quality sends the piece back to be done again.
    Rework,
    /// Put aside (waiting for the customer, a part, a decision).
    Hold,
    /// Back from hold, re-work or missing to where it was.
    Resume,
    /// Cannot be found.
    Missing,
}

/// Where a piece goes from `stage` when `act` happens, along `path` (its service's stages). `before` is the stage it
/// had before a hold or a report of missing.
pub fn next(path: &[&str], stage: &str, act: Act, before: &str) -> Result<String, String> {
    let at = |s: &str| path.iter().position(|p| *p == s);
    match act {
        Act::Done => match stage {
            "rework" => Ok("quality".into()),
            "ready" | "out" | "delivered" => Err("This piece is already finished.".into()),
            "hold" | "missing" | "transfer" => {
                Err(format!("This piece is {}; resume it first.", label(stage)))
            }
            s => {
                let i = at(s).ok_or_else(|| {
                    format!("{} is not a stage of this piece's service.", label(s))
                })?;
                Ok(path.get(i + 1).copied().unwrap_or("ready").to_owned())
            }
        },
        Act::Rework => match stage {
            "quality" | "packing" | "ready" => Ok("rework".into()),
            _ => Err("Only pieces at quality check, packing or ready can be sent back.".into()),
        },
        Act::Hold => match stage {
            "delivered" | "out" | "hold" | "missing" => {
                Err(format!("A piece that is {} cannot be held.", label(stage)))
            }
            _ => Ok("hold".into()),
        },
        Act::Missing => match stage {
            "delivered" | "missing" => Err(format!(
                "A piece that is {} cannot go missing.",
                label(stage)
            )),
            _ => Ok("missing".into()),
        },
        Act::Resume => match stage {
            "hold" | "missing" => Ok(if before.is_empty() {
                "received".into()
            } else {
                before.to_owned()
            }),
            _ => Err("Only pieces on hold or missing are resumed.".into()),
        },
    }
}

pub fn label(stage: &str) -> &str {
    match stage {
        "received" => "received",
        "sorting" => "at sorting",
        "stain" => "at stain treatment",
        "washing" => "at washing",
        "dry-cleaning" => "at dry cleaning",
        "drying" => "at drying",
        "ironing" => "at ironing",
        "quality" => "at quality check",
        "packing" => "at packing",
        "ready" => "ready",
        "transfer" => "in transfer",
        "out" => "out for delivery",
        "delivered" => "delivered",
        "rework" => "back for re-work",
        "hold" => "on hold",
        "missing" => "missing",
        other => other,
    }
}

/// One move of one piece, as logged.
#[derive(Debug, Clone, Default)]
pub struct Move<'a> {
    pub act: &'a str,
    pub by: &'a str,
    pub machine: &'a str,
    pub batch: &'a str,
    pub note: &'a str,
}

/// Moves a piece to `to` and logs it. A stage finished by a worker (a paid stage left by "done") is credited to them.
pub async fn shift(
    records: &Records,
    org: &str,
    item: &RecordView,
    to: &str,
    m: &Move<'_>,
) -> ApiResult<RecordView> {
    let from = item.s("stage").to_owned();
    let mut changes = vals(json!({ "stage": to }));
    if !m.by.is_empty() && m.act != "system" {
        changes.insert("worker".into(), json!(m.by));
    }
    if !m.batch.is_empty() {
        changes.insert("batch".into(), json!(m.batch));
    }
    let who = Actor::person(if m.by.is_empty() {
        notify::SYSTEM
    } else {
        m.by
    });
    let after = patch(records, org, "items", &item.id, &changes, &who).await?;
    let at = now_ms();
    let paid = m.act == "done" && PAID_STAGES.contains(&from.as_str());
    let log = doc! {
        "orgId": org, "item": &item.id, "tag": item.s("tag"), "order": item.s("order"), "branch": item.s("branch"),
        "from": &from, "to": to, "act": m.act, "by": m.by, "machine": m.machine, "batch": m.batch, "note": m.note,
        "paid": paid, "express": item.yes("express"), "at": at, "when": stamp(at),
    };
    records
        .db
        .collection::<Document>(SCANS)
        .insert_one(log)
        .await?;
    Ok(after)
}

/// The stage a piece had before it was held, reported missing or sent away.
pub async fn before(records: &Records, org: &str, item: &str) -> ApiResult<String> {
    let last = records
        .db
        .collection::<Document>(SCANS)
        .find_one(
            doc! { "orgId": org, "item": item, "to": { "$in": ["hold", "missing", "transfer"] } },
        )
        .sort(doc! { "at": -1 })
        .await?;
    Ok(last
        .and_then(|d| d.get_str("from").ok().map(str::to_owned))
        .unwrap_or_default())
}

/// The piece with this tag (any case, spaces ignored).
pub async fn by_tag(records: &Records, org: &str, tag: &str) -> ApiResult<RecordView> {
    let clean: String = tag
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase();
    if clean.is_empty() {
        return Err(invalid("tag", "Scan or type a tag."));
    }
    let found = find(records, org, "items", json!({ "tag": clean })).await?;
    found
        .into_iter()
        .next()
        .ok_or_else(|| missing(&format!("A garment with tag {clean}")))
}

/// What a person asks a scan to do.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scan {
    /// The tag printed on the piece, such as AND1024-03.
    pub tag: String,
    pub act: Act,
    /// When "done": the stage the worker finished. A piece somewhere else is refused, so a wrong scan does not move it.
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub note: String,
}

/// A scan by a person: checks it and moves the piece.
pub async fn scan(records: &Records, org: &str, by: &str, s: &Scan) -> ApiResult<Value> {
    let item = by_tag(records, org, &s.tag).await?;
    let stage = item.s("stage").to_owned();
    if s.act == Act::Done && !s.stage.is_empty() && s.stage != stage {
        return Err(conflict(format!(
            "{} is {}, not {}.",
            item.s("tag"),
            label(&stage),
            label(&s.stage)
        )));
    }
    if s.note.chars().count() > 500 {
        return Err(invalid("note", "Use at most 500 characters."));
    }
    let cat = Catalogue::load(records, org).await?;
    let service = cat
        .services
        .get(item.s("service"))
        .cloned()
        .unwrap_or_default();
    let was = if s.act == Act::Resume {
        before(records, org, &item.id).await?
    } else {
        String::new()
    };
    let to = next(&service.path(), &stage, s.act, &was).map_err(|e| invalid("tag", e))?;
    let act = match s.act {
        Act::Done => "done",
        Act::Rework => "rework",
        Act::Hold => "hold",
        Act::Resume => "resume",
        Act::Missing => "missing",
    };
    let m = Move {
        act,
        by,
        note: &s.note,
        ..Move::default()
    };
    let after = shift(records, org, &item, &to, &m).await?;
    let order = rollup(records, org, item.s("order")).await?;
    Ok(json!({ "item": after.json(), "from": stage, "to": to, "order": order.map(|o| o.json()) }))
}

/// Sets an order's status from its pieces and tells the customer when it became ready, went out or was delivered.
pub async fn rollup(records: &Records, org: &str, order_id: &str) -> ApiResult<Option<RecordView>> {
    let Some(order) = records.get(org, "orders", order_id).await? else {
        return Ok(None);
    };
    let items = find(records, org, "items", json!({ "order": order_id })).await?;
    let stages: Vec<&str> = items.iter().map(|i| i.s("stage")).collect();
    let now = order.s("status").to_owned();
    let Some(status) = status_of(&now, &stages) else {
        return Ok(Some(order));
    };
    if status == now {
        return Ok(Some(order));
    }
    let mut changes = json!({ "status": status });
    if status == "delivered" {
        changes["deliveryAt"] = json!(stamp(now_ms()));
    }
    let after = patch(
        records,
        org,
        "orders",
        order_id,
        &vals(changes),
        &Actor::person(notify::SYSTEM),
    )
    .await?;
    if matches!(status, "ready" | "out" | "delivered") {
        let s = settings::load(records, org).await?;
        notify::customer(records, org, &s, &after, status, "").await?;
    }
    if status == "delivered" {
        delivered(records, org, &after).await?;
    }
    Ok(Some(after))
}

/// The status an order has with pieces at these stages; `None` leaves it as it is.
pub fn status_of(now: &str, stages: &[&str]) -> Option<&'static str> {
    if stages.is_empty() || now == "cancelled" {
        return None;
    }
    let all = |set: &[&str]| stages.iter().all(|s| set.contains(s));
    Some(if all(&["delivered"]) {
        "delivered"
    } else if all(&["ready", "out", "delivered"]) && stages.contains(&"out") {
        "out"
    } else if all(&["ready", "out", "delivered"]) {
        "ready"
    } else if all(&["received"]) {
        "received"
    } else {
        "processing"
    })
}

/// A delivered order earns the customer its points.
async fn delivered(records: &Records, org: &str, order: &RecordView) -> ApiResult<()> {
    let points = order.f("points");
    if points > 0.0
        && let Some(c) = records.get(org, "customers", order.s("customer")).await?
    {
        let total = c.f("points") + points;
        let who = Actor::person(notify::SYSTEM);
        patch(
            records,
            org,
            "customers",
            &c.id,
            &vals(json!({ "points": total })),
            &who,
        )
        .await?;
    }
    Ok(())
}

/// The history of a piece, newest first.
pub async fn history(records: &Records, org: &str, item: &str) -> ApiResult<Vec<Value>> {
    let found = records
        .db
        .collection::<Document>(SCANS)
        .find(doc! { "orgId": org, "item": item })
        .sort(doc! { "at": -1 })
        .limit(200)
        .await?;
    let all: Vec<Document> = found.try_collect().await?;
    Ok(all.iter().map(scan_json).collect())
}

pub fn scan_json(d: &Document) -> Value {
    let s = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
    json!({
        "tag": s("tag"), "from": s("from"), "to": s("to"), "act": s("act"), "by": s("by"),
        "machine": s("machine"), "batch": s("batch"), "note": s("note"), "at": s("when"),
    })
}

/// Pieces of a stage at a branch, for a station's queue (oldest first, express first).
pub async fn queue(
    records: &Records,
    org: &str,
    stage: &str,
    branch: &str,
) -> ApiResult<Vec<Values>> {
    let mut want = json!({ "stage": stage });
    if !branch.is_empty() {
        want["branch"] = json!(branch);
    }
    let mut items = find(records, org, "items", want).await?;
    items.sort_by(|a, b| {
        b.yes("express")
            .cmp(&a.yes("express"))
            .then(a.created_at.cmp(&b.created_at))
    });
    Ok(items
        .into_iter()
        .take(500)
        .map(|i| {
            let mut v = i.values.clone();
            v.insert("id".into(), json!(i.id));
            v
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: [&str; 5] = ["received", "ironing", "quality", "packing", "ready"];

    #[test]
    fn moves_along_the_path() {
        let go = |stage: &str, act: Act| next(&PATH, stage, act, "ironing");
        assert_eq!(go("received", Act::Done).unwrap(), "ironing");
        assert_eq!(go("ironing", Act::Done).unwrap(), "quality");
        assert_eq!(go("packing", Act::Done).unwrap(), "ready");
        assert_eq!(go("rework", Act::Done).unwrap(), "quality");
        assert!(go("ready", Act::Done).is_err());
        assert!(go("hold", Act::Done).is_err());
        assert!(go("washing", Act::Done).is_err());
        assert_eq!(go("quality", Act::Rework).unwrap(), "rework");
        assert!(go("ironing", Act::Rework).is_err());
        assert_eq!(go("ironing", Act::Hold).unwrap(), "hold");
        assert!(go("delivered", Act::Hold).is_err());
        assert_eq!(go("ready", Act::Missing).unwrap(), "missing");
        assert!(go("delivered", Act::Missing).is_err());
        assert_eq!(go("hold", Act::Resume).unwrap(), "ironing");
        assert_eq!(next(&PATH, "missing", Act::Resume, "").unwrap(), "received");
        assert!(go("ironing", Act::Resume).is_err());
        let path = ["received", "ironing"];
        assert_eq!(next(&path, "ironing", Act::Done, "").unwrap(), "ready");
    }

    #[test]
    fn order_status_follows_pieces() {
        assert_eq!(
            status_of("received", &["delivered", "delivered"]),
            Some("delivered")
        );
        assert_eq!(status_of("ready", &["out", "delivered"]), Some("out"));
        assert_eq!(status_of("processing", &["ready", "ready"]), Some("ready"));
        assert_eq!(status_of("received", &["received"]), Some("received"));
        assert_eq!(
            status_of("received", &["ironing", "ready"]),
            Some("processing")
        );
        assert_eq!(status_of("booked", &[]), None);
        assert_eq!(status_of("cancelled", &["ready"]), None);
        for s in [
            "received",
            "sorting",
            "stain",
            "washing",
            "dry-cleaning",
            "drying",
            "ironing",
            "quality",
            "packing",
            "ready",
            "transfer",
            "out",
            "delivered",
            "rework",
            "hold",
            "missing",
        ] {
            assert_ne!(label(s), "");
        }
        assert_eq!(label("x"), "x");
    }
}
