//! Garments sent between branches: a store sends what it took in to the plant, the plant sends finished pieces back.
//! Sending counts the tags out (the pieces are in transfer); receiving counts them in at the other branch, where they
//! carry on from the stage they had. Tags that do not arrive are reported missing, with a quality issue each.

use crate::flow::{self, Move};
use crate::kit::{Get, conflict, find, invalid, must, next_in, now_ms, patch, stamp, vals};
use crate::quality::{self, Report};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Send {
    /// Id of the branch sending.
    pub from: String,
    /// Id of the branch receiving.
    pub to: String,
    /// Tags of the pieces.
    pub tags: Vec<String>,
}

pub async fn send(records: &Records, org: &str, s: &Send, who: &Actor) -> ApiResult<RecordView> {
    if s.from == s.to {
        return Err(invalid("to", "Choose another branch."));
    }
    must(records, org, "branches", &s.from).await?;
    must(records, org, "branches", &s.to).await?;
    if s.tags.is_empty() || s.tags.len() > 1000 {
        return Err(invalid("tags", "Scan 1 to 1000 pieces."));
    }
    let mut items: Vec<RecordView> = vec![];
    for tag in &s.tags {
        let item = flow::by_tag(records, org, tag).await?;
        if item.s("branch") != s.from {
            return Err(conflict(format!(
                "{} is not at the sending branch.",
                item.s("tag")
            )));
        }
        if matches!(
            item.s("stage"),
            "transfer" | "out" | "delivered" | "missing"
        ) {
            return Err(conflict(format!(
                "{} is {}.",
                item.s("tag"),
                flow::label(item.s("stage"))
            )));
        }
        if !items.iter().any(|i| i.id == item.id) {
            items.push(item);
        }
    }
    let number = format!("TR{}", next_in(records, org, "transfer").await? + 100);
    let tags: Vec<&str> = items.iter().map(|i| i.s("tag")).collect();
    let v = vals(json!({
        "number": number, "from": s.from, "to": s.to, "status": "sent", "pieces": items.len(), "received": 0,
        "sentAt": stamp(now_ms()), "driver": who.email, "missing": "",
    }));
    let t = records.create(org, "transfers", &v, None, who).await?;
    for item in &items {
        let m = Move {
            act: "sent",
            by: &who.email,
            note: &number,
            ..Move::default()
        };
        flow::shift(records, org, item, "transfer", &m).await?;
    }
    records
        .db
        .collection::<mongodb::bson::Document>("_laundry_transfer_tags")
        .insert_one(mongodb::bson::doc! { "orgId": org, "transfer": &t.id, "tags": tags })
        .await?;
    Ok(t)
}

/// The tags a transfer carried.
async fn tags_of(records: &Records, org: &str, id: &str) -> ApiResult<Vec<String>> {
    let d = records
        .db
        .collection::<mongodb::bson::Document>("_laundry_transfer_tags")
        .find_one(mongodb::bson::doc! { "orgId": org, "transfer": id })
        .await?;
    Ok(d.and_then(|d| d.get_array("tags").ok().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|b| b.as_str().map(str::to_owned))
        .collect())
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receive {
    /// Tags counted in; every other tag of the transfer is missing.
    pub tags: Vec<String>,
}

pub async fn receive(
    records: &Records,
    org: &str,
    id: &str,
    r: &Receive,
    who: &Actor,
) -> ApiResult<Value> {
    let t = must(records, org, "transfers", id).await?;
    if t.s("status") != "sent" {
        return Err(conflict("This transfer was already received."));
    }
    let sent = tags_of(records, org, id).await?;
    let got: Vec<String> = r.tags.iter().map(|x| x.trim().to_uppercase()).collect();
    if let Some(stray) = got.iter().find(|g| !sent.contains(g)) {
        return Err(invalid(
            "tags",
            format!("{stray} was not in this transfer."),
        ));
    }
    let mut orders = vec![];
    for tag in &sent {
        let item = flow::by_tag(records, org, tag).await?;
        if item.s("stage") != "transfer" {
            continue;
        }
        if got.contains(tag) {
            let back = flow::before(records, org, &item.id).await?;
            patch(
                records,
                org,
                "items",
                &item.id,
                &vals(json!({ "branch": t.s("to") })),
                who,
            )
            .await?;
            let item = must(records, org, "items", &item.id).await?;
            let m = Move {
                act: "received",
                by: &who.email,
                note: t.s("number"),
                ..Move::default()
            };
            flow::shift(
                records,
                org,
                &item,
                if back.is_empty() { "received" } else { &back },
                &m,
            )
            .await?;
        } else {
            let report = Report {
                tag: tag.clone(),
                kind: "missing".into(),
                severity: "total".into(),
                notes: format!("Not received with transfer {}.", t.s("number")),
            };
            quality::report(records, org, &report, who).await?;
        }
        orders.push(item.s("order").to_owned());
    }
    orders.sort();
    orders.dedup();
    for o in &orders {
        flow::rollup(records, org, o).await?;
    }
    let missing: Vec<&String> = sent.iter().filter(|s| !got.contains(s)).collect();
    let v = vals(json!({
        "status": if missing.is_empty() { "received" } else { "short" }, "received": got.len(),
        "receivedAt": stamp(now_ms()),
        "missing": missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "),
    }));
    let after = patch(records, org, "transfers", id, &v, who).await?;
    Ok(json!({ "transfer": after.json(), "missing": missing }))
}

pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let t = must(records, org, "transfers", id).await?;
    let tags = tags_of(records, org, id).await?;
    let mut pieces = vec![];
    for tag in &tags {
        if let Some(i) = find(records, org, "items", json!({ "tag": tag }))
            .await?
            .into_iter()
            .next()
        {
            pieces.push(
                json!({ "tag": tag, "stage": i.s("stage"), "branch": i.s("branch"), "id": i.id }),
            );
        }
    }
    Ok(json!({ "transfer": t.json(), "pieces": pieces }))
}
