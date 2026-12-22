//! Quality and claims. Anyone who finds a damaged, missing or badly finished piece reports it on its tag: the piece is
//! sent back for re-work, held, or marked missing, the customer hears about it when it is serious, and the issue says
//! who answers for it. Settling decides what the customer is paid and what comes off the responsible worker's wages
//! (owners and admins); a missing piece that turns up goes back to where it was.

use crate::flow::{self, Act, Move};
use crate::kit::{Get, conflict, find, invalid, must, patch, rupees, vals};
use crate::notify;
use crate::settings;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const KINDS: [&str; 7] = [
    "damaged",
    "missing",
    "stain-left",
    "shrunk",
    "colour-run",
    "poor-finish",
    "wrong-item",
];

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    pub tag: String,
    /// damaged, missing, stain-left, shrunk, colour-run, poor-finish or wrong-item.
    pub kind: String,
    /// minor, major or total.
    #[serde(default = "minor")]
    pub severity: String,
    #[serde(default)]
    pub notes: String,
}

fn minor() -> String {
    "minor".into()
}

/// The worker who last finished a stage of the piece before it reached `now`: who answers for it.
async fn responsible(records: &Records, org: &str, item: &str) -> ApiResult<String> {
    let last: Vec<Document> = records
        .db
        .collection::<Document>(flow::SCANS)
        .find(doc! { "orgId": org, "item": item, "act": "done", "paid": true, "from": { "$nin": ["quality", "packing", "sorting"] } })
        .sort(doc! { "at": -1 })
        .limit(1)
        .await?
        .try_collect()
        .await?;
    Ok(last
        .first()
        .and_then(|d| d.get_str("by").ok())
        .unwrap_or_default()
        .to_owned())
}

/// Reports a problem with a piece.
pub async fn report(records: &Records, org: &str, r: &Report, who: &Actor) -> ApiResult<Value> {
    if !KINDS.contains(&r.kind.as_str()) {
        return Err(invalid("kind", "Choose what is wrong."));
    }
    if !matches!(r.severity.as_str(), "minor" | "major" | "total") {
        return Err(invalid("severity", "Use minor, major or total."));
    }
    if r.notes.chars().count() > 2000 {
        return Err(invalid("notes", "Use at most 2000 characters."));
    }
    let item = flow::by_tag(records, org, &r.tag).await?;
    let open = find(records, org, "issues", json!({ "item": item.id })).await?;
    if open
        .iter()
        .any(|i| matches!(i.s("status"), "open" | "rework" | "claim") && i.s("kind") == r.kind)
    {
        return Err(conflict("This problem is already reported for this piece."));
    }
    let stage = item.s("stage").to_owned();
    // What happens to the piece: lost pieces are missing, what can be fixed is re-done, the rest waits.
    let (act, status) = match (r.kind.as_str(), r.severity.as_str()) {
        ("missing", _) => (Act::Missing, "open"),
        ("stain-left" | "poor-finish", _)
            if matches!(stage.as_str(), "quality" | "packing" | "ready") =>
        {
            (Act::Rework, "rework")
        }
        (_, "minor") => (Act::Rework, "rework"),
        _ => (Act::Hold, "claim"),
    };
    let act = if act == Act::Rework && !matches!(stage.as_str(), "quality" | "packing" | "ready") {
        Act::Hold
    } else {
        act
    };
    let status = if act == Act::Hold && status == "rework" {
        "open"
    } else {
        status
    };
    let worker = responsible(records, org, &item.id).await?;
    let title = format!("{} {}", item.s("tag"), r.kind.replace('-', " "));
    let mut v = vals(json!({
        "title": title, "item": item.id, "order": item.s("order"), "kind": r.kind, "stage": stage,
        "severity": r.severity, "status": status, "notes": r.notes.trim(),
    }));
    if !worker.is_empty() {
        v.insert("worker".into(), json!(worker));
    }
    // The move is checked first, so a refused report leaves no issue behind.
    let to = flow::next(&[], &stage, act, "").map_err(|e| invalid("tag", e))?;
    let issue = records.create(org, "issues", &v, None, who).await?;
    let m = Move {
        act: if act == Act::Rework {
            "rework"
        } else {
            "issue"
        },
        by: &who.email,
        note: &r.kind,
        ..Move::default()
    };
    let moved = flow::shift(records, org, &item, &to, &m).await?;
    flow::rollup(records, org, item.s("order")).await?;
    let s = settings::load(records, org).await?;
    if r.severity != "minor" || r.kind == "missing" {
        if let Some(order) = records.get(org, "orders", item.s("order")).await? {
            let what = format!(
                "{} ({}) is {}",
                item.s("tag"),
                r.kind.replace('-', " "),
                flow::label(&to)
            );
            notify::customer(records, org, &s, &order, "issue", &what).await?;
        }
        notify::team(
            records,
            org,
            &s,
            &format!("Quality: {title}"),
            r.notes.trim(),
        )
        .await?;
    }
    Ok(json!({ "issue": issue.json(), "item": moved.json() }))
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settle {
    /// settled (paid or agreed), found (a missing piece turned up) or closed (nothing owed).
    pub status: String,
    /// Paid to the customer.
    #[serde(default)]
    pub compensation: f64,
    /// Taken from the responsible worker's next wages.
    #[serde(default)]
    pub deduction: f64,
    #[serde(default)]
    pub notes: String,
}

/// Decides an issue.
pub async fn settle(
    records: &Records,
    org: &str,
    id: &str,
    s: &Settle,
    who: &Actor,
) -> ApiResult<RecordView> {
    let issue = must(records, org, "issues", id).await?;
    if matches!(issue.s("status"), "settled" | "found" | "closed") {
        return Err(conflict("This issue is already decided."));
    }
    if !matches!(s.status.as_str(), "settled" | "found" | "closed") {
        return Err(invalid("status", "Use settled, found or closed."));
    }
    if s.status == "found" && issue.s("kind") != "missing" {
        return Err(invalid("status", "Only a missing piece can be found."));
    }
    if !(0.0..=1_000_000.0).contains(&s.compensation) {
        return Err(invalid("compensation", "Use 0 to 1000000."));
    }
    if !(0.0..=1_000_000.0).contains(&s.deduction) {
        return Err(invalid("deduction", "Use 0 to 1000000."));
    }
    if s.deduction > 0.0 && issue.s("worker").is_empty() {
        return Err(invalid(
            "deduction",
            "Nobody is responsible for this piece.",
        ));
    }
    let item = records.get(org, "items", issue.s("item")).await?;
    if let Some(item) = item.filter(|i| matches!(i.s("stage"), "hold" | "missing")) {
        let back = flow::before(records, org, &item.id).await?;
        let to = flow::next(&[], item.s("stage"), Act::Resume, &back)
            .map_err(|e| invalid("status", e))?;
        let m = Move {
            act: "resume",
            by: &who.email,
            note: &s.status,
            ..Move::default()
        };
        flow::shift(records, org, &item, &to, &m).await?;
        flow::rollup(records, org, item.s("order")).await?;
    }
    let notes = format!("{}\n{}", issue.s("notes"), s.notes.trim())
        .trim()
        .to_owned();
    let v = vals(json!({
        "status": s.status, "compensation": rupees(s.compensation), "deduction": rupees(s.deduction), "notes": notes,
    }));
    patch(records, org, "issues", id, &v, who).await
}

#[cfg(test)]
mod tests {
    #[test]
    fn kinds_match_the_definition() {
        let def: serde_json::Value = serde_json::from_str(crate::DEFINITION).unwrap();
        let issues = def["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "issues")
            .unwrap();
        let kind = issues["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == "kind")
            .unwrap();
        let values: Vec<&str> = kind["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["value"].as_str().unwrap())
            .collect();
        assert_eq!(values, super::KINDS);
    }
}
