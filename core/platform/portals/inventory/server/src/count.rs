//! Stock counts: a list of what should be in a store, what somebody counted, and the correction when it is closed.

use crate::kit::{Get, conflict, find, invalid, locked, must, now_ms, patch, rupees, stamp, vals};
use crate::stock::{self, Change, exact};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewCount {
    /// Empty for the main store.
    pub store: String,
    /// Only this category; empty for everything.
    pub category: String,
}

async fn lines(records: &Records, org: &str, count: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = find(records, org, "count-lines", json!({ "count": count })).await?;
    all.sort_by(|a, b| a.s("label").cmp(b.s("label")));
    Ok(all)
}

pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let count = must(records, org, "counts", id).await?;
    let lines = lines(records, org, id).await?;
    Ok(
        json!({ "count": count.json(), "lines": lines.iter().map(RecordView::json).collect::<Vec<_>>() }),
    )
}

pub async fn start(
    records: &Records,
    org: &str,
    n: &NewCount,
    who: &Actor,
) -> ApiResult<RecordView> {
    let store = if n.store.is_empty() {
        stock::main_store(records, org).await?
    } else {
        must(records, org, "stores", &n.store).await?
    };
    locked(records, org, &format!("count:{}", store.id), async {
        let open = json!({ "store": store.id, "status": "open" });
        if !find(records, org, "counts", open).await?.is_empty() {
            return Err(conflict(format!("{} is being counted already.", store.s("name"))));
        }
        let mut which = json!({ "active": { "$ne": false } });
        if !n.category.is_empty() {
            which["category"] = json!(n.category);
        }
        let items = find(records, org, "items", which).await?;
        if items.is_empty() {
            return Err(conflict("There is nothing to count."));
        }
        let label = format!("{} {}", store.s("name"), records.today(org).await);
        let v = vals(json!({ "label": label, "store": store.id, "status": "open", "items": items.len(), "different": 0, "lost": 0, "found": 0 }));
        let count = records.create(org, "counts", &v, None, who).await?;
        for i in &items {
            let expected = stock::on_hand(records, org, &i.id, &store.id).await?;
            let v = vals(json!({ "label": i.s("name"), "count": count.id, "item": i.id, "unit": i.s("unit"), "expected": expected }));
            records.create(org, "count-lines", &v, None, who).await?;
        }
        Ok(count)
    })
    .await
}

async fn open(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    let count = must(records, org, "counts", id).await?;
    if count.s("status") == "open" {
        Ok(count)
    } else {
        Err(conflict("This count is over."))
    }
}

/// Somebody counted an item; null takes the number back.
pub async fn write(
    records: &Records,
    org: &str,
    id: &str,
    line: &str,
    counted: Option<f64>,
    who: &Actor,
) -> ApiResult<RecordView> {
    if counted.is_some_and(|c| !(0.0..=1e9).contains(&c)) {
        return Err(invalid("counted", "Write how many are there."));
    }
    locked(records, org, &format!("counting:{id}"), async {
        let count = open(records, org, id).await?;
        let l = must(records, org, "count-lines", line).await?;
        if l.s("count") != id {
            return Err(crate::kit::missing("The item"));
        }
        // What came or went since the list was made is no mistake of the count.
        let expected = stock::on_hand(records, org, l.s("item"), count.s("store")).await?;
        let difference = counted.map(|c| exact(c - expected));
        let v = vals(json!({ "expected": expected, "counted": counted.map(exact), "difference": difference }));
        patch(records, org, "count-lines", line, &v, who).await
    })
    .await
}

/// Closes a count: the stock becomes what was counted. Items nobody counted stay as they are.
pub async fn close(
    records: &Records,
    org: &str,
    id: &str,
    who: &Actor,
    email: &str,
) -> ApiResult<RecordView> {
    locked(records, org, &format!("counting:{id}"), async {
        let count = open(records, org, id).await?;
        let all = lines(records, org, id).await?;
        let counted: Vec<&RecordView> = all.iter().filter(|l| l.values.get("counted").is_some_and(Value::is_number)).collect();
        if counted.is_empty() {
            return Err(conflict("Nothing is counted yet."));
        }
        let (mut different, mut lost, mut found) = (0, 0.0, 0.0);
        for l in counted {
            let quantity = l.f("difference");
            // Also without a difference: the item was seen today.
            let c = Change { item: l.s("item"), store: count.s("store"), kind: "counted", quantity, note: count.s("label"), portal: "inventory", record: &l.id, ..Change::default() };
            let made = stock::change(records, org, &c, false, who).await?;
            let worth = made.map_or(0.0, |m| m.f("worth"));
            patch(records, org, "count-lines", &l.id, &vals(json!({ "worth": worth })), who).await?;
            if quantity < 0.0 {
                lost += worth;
            } else {
                found += worth;
            }
            different += i32::from(quantity != 0.0);
        }
        let v = json!({ "status": "closed", "different": different, "lost": rupees(lost), "found": rupees(found), "closedAt": stamp(now_ms()), "closedBy": email });
        patch(records, org, "counts", id, &vals(v), who).await
    })
    .await
}

pub async fn cancel(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    locked(records, org, &format!("counting:{id}"), async {
        open(records, org, id).await?;
        patch(
            records,
            org,
            "counts",
            id,
            &vals(json!({ "status": "cancelled" })),
            who,
        )
        .await
    })
    .await
}
