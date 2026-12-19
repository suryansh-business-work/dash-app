//! Steps an owner or admin trusts: they change records in the portals that ask first without asking. Trust belongs to
//! the step exactly as it was looked at, so a step that is changed later asks again. Only people give it, on the page.

use crate::drawing::Node;
use crate::flows::{self, Who};
use crate::runs::busy;
use crate::steps::Ctx;
use crate::store::{self, iso, now};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The kinds of step that can be trusted: those that ask before they act.
pub const KINDS: [&str; 2] = ["change_record", "agent"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trust {
    /// `<workflow>|<step>`.
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub workflow: String,
    pub node: String,
    /// What was trusted: the step's kind and settings.
    pub print: String,
    pub by: String,
    pub at: DateTime,
}

/// The step without what does not change what it does: its name and its place on the drawing.
fn print(n: &Node) -> String {
    json!([n.kind, n.config]).to_string()
}

fn key(workflow: &str, node: &str) -> String {
    format!("{workflow}|{node}")
}

/// May this step act without asking? When that cannot be read, it asks.
pub async fn trusted(c: &Ctx<'_>) -> bool {
    // An undo is drawn by the portal, not by whoever was trusted.
    if c.run.trigger == "undo" {
        return false;
    }
    let found = store::of(c.records)
        .trust()
        .find_one(doc! { "_id": key(&c.run.workflow, &c.node.id), "orgId": &c.run.org_id })
        .await;
    match found {
        Ok(t) => t.is_some_and(|t| t.print == print(c.node)),
        Err(e) => {
            tracing::warn!(error = %e, run = %c.run.id, "whether a step is trusted could not be read");
            false
        }
    }
}

/// How often people allowed and refused each step: `(allowed, refused)`.
async fn answers(
    records: &Records,
    org: &str,
    workflow: &str,
) -> ApiResult<HashMap<String, (i64, i64)>> {
    let is = |choice: &str| doc! { "$sum": { "$cond": [{ "$eq": ["$choice", choice] }, 1, 0] } };
    let rows: Vec<Document> = store::of(records)
        .raw(store::APPROVALS)
        .aggregate([
            doc! { "$match": { "orgId": org, "workflow": workflow, "kind": "allow", "status": "answered" } },
            doc! { "$lookup": { "from": store::STEPS, "localField": "step", "foreignField": "_id", "as": "of" } },
            doc! { "$unwind": "$of" },
            doc! { "$group": { "_id": "$of.node", "allowed": is("allow"), "refused": is("refuse") } },
        ])
        .await?
        .try_collect()
        .await?;
    let n = crate::insights::int;
    Ok(rows
        .iter()
        .map(|d| {
            let node = d.get_str("_id").unwrap_or_default().to_owned();
            (node, (n(d, "allowed"), n(d, "refused")))
        })
        .collect())
}

/// Every step of the newest version that can be trusted: whether it is, by whom, and how people answered it so far.
pub async fn list(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    flows::find(records, org, id).await?;
    let last = flows::latest(records, org, id).await?;
    let given: Vec<Trust> = store::of(records)
        .trust()
        .find(doc! { "orgId": org, "workflow": id })
        .await?
        .try_collect()
        .await?;
    let counted = answers(records, org, id).await?;
    let items: Vec<Value> = last
        .drawing
        .nodes
        .iter()
        .filter(|n| KINDS.contains(&n.kind.as_str()))
        .map(|n| {
            let found = given.iter().find(|t| t.node == n.id);
            let same = found.is_some_and(|t| t.print == print(n));
            let (allowed, refused) = counted.get(&n.id).copied().unwrap_or_default();
            json!({ "node": n.id, "trusted": same, "changed": found.is_some() && !same,
                "by": found.map(|t| &t.by), "at": found.map(|t| iso(t.at)),
                "allowed": allowed, "refused": refused })
        })
        .collect();
    Ok(json!({ "items": items, "revision": last.number, "mayChange": who.manager }))
}

#[derive(Debug, Clone, Deserialize)]
pub struct Wanted {
    pub node: String,
    pub trusted: bool,
    /// The version the person looked at.
    pub revision: i64,
}

pub async fn set(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    wanted: &Wanted,
) -> ApiResult<Value> {
    who.managers_only("trust a step")?;
    flows::find(records, org, id).await?;
    let table = store::of(records).trust();
    let one = doc! { "_id": key(id, &wanted.node), "orgId": org };
    if !wanted.trusted {
        table.delete_one(one).await?;
        return list(records, org, who, id).await;
    }
    let last = flows::latest(records, org, id).await?;
    if last.number != wanted.revision {
        return Err(busy(format!(
            "{} saved version {} in the meantime. Look at the step again first.",
            last.by, last.number
        )));
    }
    let node = last
        .drawing
        .node(&wanted.node)
        .filter(|n| KINDS.contains(&n.kind.as_str()))
        .ok_or_else(|| ApiError::bad_request("Pick a step that changes records."))?;
    let row = Trust {
        id: key(id, &wanted.node),
        org_id: org.to_owned(),
        workflow: id.to_owned(),
        node: wanted.node.clone(),
        print: print(node),
        by: who.email.clone(),
        at: now(),
    };
    table.replace_one(one, &row).upsert(true).await?;
    list(records, org, who, id).await
}
