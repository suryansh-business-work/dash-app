//! The shop at a glance: sales and orders of a period with their trend, what sells, and what waits to be done.

use crate::money;
use crate::own::{rows, whole};
use crate::parcels::desk;
use crate::settings::Settings;
use crate::stock::{self, LevelQuery};
use crate::util::{bad_field, iso};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Query {
    /// 7, 30 (when left out), 90 or 365 days up to now.
    pub days: Option<i64>,
    /// Minutes the reader's clock is ahead of UTC, for where a day starts.
    pub offset: i64,
}

/// `+05:30`
pub fn zone(offset: i64) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    format!("{sign}{:02}:{:02}", offset.abs() / 60, offset.abs() % 60)
}

/// The day a moment falls on, on a clock `offset` minutes ahead of UTC.
pub fn day_of(at: i64, offset: i64) -> String {
    iso(DateTime::from_millis(at + offset * 60_000))
        .chars()
        .take(10)
        .collect()
}

/// `{ total, orders, units }` of the orders made between two moments, without cancelled ones.
async fn sold(records: &Records, org: &str, from: i64, to: i64) -> ApiResult<Document> {
    let made = doc! { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) };
    let found = rows(records, "orders", vec![
        doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "createdAt": made, "values.status": { "$ne": "cancelled" }, "detail.test": { "$ne": true } } },
        doc! { "$group": {
            "_id": Bson::Null, "total": { "$sum": "$detail.total" }, "orders": { "$sum": 1_i64 },
            "units": { "$sum": "$values.units" }, "refunded": { "$sum": "$detail.refunded" },
            "buyers": { "$addToSet": "$values.customer" },
        } },
        doc! { "$set": { "buyers": { "$size": { "$setDifference": ["$buyers", [Bson::Null]] } } } },
    ])
    .await?;
    Ok(found.into_iter().next().unwrap_or_default())
}

async fn count(records: &Records, org: &str, module: &str, matching: Document) -> ApiResult<u64> {
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null, "detail.test": { "$ne": true } };
    filter.extend(matching);
    Ok(records.coll(module).count_documents(filter).await?)
}

pub async fn dashboard(records: &Records, org: &str, q: &Query) -> ApiResult<Value> {
    let days = q.days.unwrap_or(30);
    if ![7, 30, 90, 365].contains(&days) {
        return Err(bad_field("days", "Choose 7, 30, 90 or 365 days."));
    }
    if q.offset.abs() > 14 * 60 {
        return Err(bad_field("offset", "Use the minutes ahead of UTC."));
    }
    let now = DateTime::now().timestamp_millis();
    let shift = q.offset * 60_000;
    let today = (now + shift).div_euclid(DAY) * DAY - shift;
    let from = today - (days - 1) * DAY;
    let to = today + DAY;
    let now_sold = sold(records, org, from, to).await?;
    let before = sold(records, org, from - days * DAY, from).await?;
    let live = |matching: Document| {
        let mut m = doc! { "orgId": org, "deletedAt": Bson::Null, "detail.test": { "$ne": true }, "createdAt": { "$gte": DateTime::from_millis(from) } };
        m.extend(matching);
        m
    };

    let per_day = rows(records, "orders", vec![
        doc! { "$match": live(doc! { "values.status": { "$ne": "cancelled" } }) },
        doc! { "$group": {
            "_id": { "$dateToString": { "date": "$createdAt", "format": "%Y-%m-%d", "timezone": zone(q.offset) } },
            "total": { "$sum": "$detail.total" }, "orders": { "$sum": 1_i64 },
        } },
    ])
    .await?;
    let per_day: HashMap<&str, &Document> = per_day
        .iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?, d)))
        .collect();
    let trend: Vec<Value> = (0..days)
        .map(|i| {
            let day = day_of(from + i * DAY, q.offset);
            let d = per_day.get(day.as_str());
            json!({
                "day": day,
                "sales": money::major(d.map_or(0, |d| whole(d, "total"))),
                "orders": d.map_or(0, |d| whole(d, "orders")),
            })
        })
        .collect();

    let group = |field: &str| {
        vec![
            doc! { "$match": live(Document::new()) },
            doc! { "$group": { "_id": format!("$values.{field}"), "count": { "$sum": 1_i64 }, "total": { "$sum": "$detail.total" } } },
            doc! { "$sort": { "count": -1, "_id": 1 } },
        ]
    };
    let mut groups = Vec::new();
    for field in ["status", "channel"] {
        let labels: HashMap<String, String> =
            records.choices(org, "orders", field).into_iter().collect();
        let list: Vec<Value> = rows(records, "orders", group(field))
            .await?
            .iter()
            .map(|d| {
                let value = d.get_str("_id").unwrap_or_default();
                let label = labels.get(value).map_or("Not set", String::as_str);
                json!({ "value": value, "label": label, "count": whole(d, "count"), "sales": money::major(whole(d, "total")) })
            })
            .collect();
        groups.push(list);
    }

    let top: Vec<Value> = rows(records, "orders", vec![
        doc! { "$match": live(doc! { "values.status": { "$ne": "cancelled" } }) },
        doc! { "$unwind": "$detail.lines" },
        doc! { "$group": {
            "_id": "$detail.lines.product", "name": { "$last": "$detail.lines.name" }, "image": { "$last": "$detail.lines.image" },
            "units": { "$sum": "$detail.lines.quantity" }, "sales": { "$sum": "$detail.lines.total" },
        } },
        doc! { "$sort": { "units": -1, "sales": -1, "_id": 1 } },
        doc! { "$limit": 8 },
    ])
    .await?
    .iter()
    .map(|d| {
        json!({
            "product": d.get_str("_id").unwrap_or_default(), "name": d.get_str("name").unwrap_or_default(),
            "image": d.get_str("image").ok(), "units": whole(d, "units"), "sales": money::major(whole(d, "sales")),
        })
    })
    .collect();

    let low = LevelQuery {
        only: "low".into(),
        active: true,
        page_size: Some(8),
        ..LevelQuery::default()
    };
    let low = stock::levels(records, org, &low).await?;
    let on_delivery = doc! { "values.status": "pending", "values.payOnDelivery": true };
    let waiting = [
        (
            "pack",
            "orders",
            doc! { "$or": [{ "values.status": "paid" }, on_delivery] },
        ),
        ("ship", "orders", doc! { "values.status": "packed" }),
        ("deliver", "orders", doc! { "values.status": "shipped" }),
        (
            "unpaid",
            "orders",
            doc! { "values.status": { "$ne": "cancelled" }, "values.due": { "$gt": 0 } },
        ),
        (
            "owed",
            "orders",
            doc! { "values.status": "cancelled", "$expr": { "$gt": ["$detail.paid", "$detail.refunded"] } },
        ),
        (
            "returns",
            "returns",
            doc! { "values.status": { "$in": ["requested", "approved", "received"] } },
        ),
        ("reviews", "reviews", doc! { "values.status": "pending" }),
        (
            "out",
            "products",
            doc! { "values.status": "active", "values.stockStatus": "out-of-stock" },
        ),
    ];
    let mut todo = serde_json::Map::new();
    for (key, module, matching) in waiting {
        todo.insert(
            key.into(),
            json!(count(records, org, module, matching).await?),
        );
    }
    todo.insert("low".into(), low["total"].clone());
    let expiring = LevelQuery {
        only: "expiring".into(),
        page_size: Some(1),
        ..LevelQuery::default()
    };
    let expiring = stock::levels(records, org, &expiring).await?;
    todo.insert("expiring".into(), expiring["total"].clone());

    // Parcels that wait for an answer: booking, pickup, delivery and back.
    todo.extend(desk::counts(records, org).await?);

    let of = |d: &Document, k: &str| whole(d, k);
    let average = |d: &Document| money::mul_div(whole(d, "total"), 1, whole(d, "orders"));
    let new_customers = doc! { "createdAt": { "$gte": DateTime::from_millis(from) } };
    let cancelled =
        doc! { "createdAt": { "$gte": DateTime::from_millis(from) }, "values.status": "cancelled" };
    Ok(json!({
        "days": days,
        "from": day_of(from, q.offset),
        "to": day_of(today, q.offset),
        "currency": records.currency(org),
        "open": Settings::of(records, org).await?.open,
        "sales": money::major(of(&now_sold, "total")),
        "salesBefore": money::major(of(&before, "total")),
        "orders": of(&now_sold, "orders"),
        "ordersBefore": of(&before, "orders"),
        "average": money::major(average(&now_sold)),
        "averageBefore": money::major(average(&before)),
        "units": of(&now_sold, "units"),
        "refunded": money::major(of(&now_sold, "refunded")),
        "buyers": of(&now_sold, "buyers"),
        "newCustomers": count(records, org, "customers", new_customers).await?,
        "cancelled": count(records, org, "orders", cancelled).await?,
        "trend": trend,
        "byStatus": groups[0],
        "byChannel": groups[1],
        "topProducts": top,
        "lowStock": low["items"],
        "todo": todo,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_days_and_zones() {
        assert_eq!(zone(330), "+05:30");
        assert_eq!(zone(-210), "-03:30");
        let at = DateTime::parse_rfc3339_str("2026-03-31T20:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(day_of(at, 330), "2026-04-01");
        assert_eq!(day_of(at, 0), "2026-03-31");
    }
}
