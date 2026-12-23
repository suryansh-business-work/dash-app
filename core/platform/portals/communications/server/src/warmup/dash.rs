//! The warm-up dashboard: how the pool is doing at a glance. Average health, mailboxes by status, what the last seven
//! days sent, answered and lost, a chart per day, and the health of the sending domains.

use super::domain;
use super::log::{self, LOG};
use super::plan::{DAY_MS, HEALTH_DAYS, MAX_MAILBOXES, Status};
use super::pool;
use super::settings::{self, PLAN, number};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const CHART_DAYS: [i64; 3] = [7, 14, 30];

/// The last `days` calendar dates in the plan's time zone, newest first, as the database writes them.
async fn labels(
    records: &Records,
    org: &str,
    zone: &str,
    days: i64,
    now_ms: i64,
) -> ApiResult<Vec<String>> {
    let each = doc! { "$dateToString": { "format": "%Y-%m-%d", "timezone": zone,
    "date": { "$subtract": [DateTime::from_millis(now_ms), { "$multiply": ["$$i", DAY_MS] }] } } };
    let pipeline = vec![
        doc! { "$match": { "_id": org } },
        doc! { "$project": { "_id": 0, "days": { "$map": { "input": { "$range": [0, days] }, "as": "i", "in": each } } } },
    ];
    let rows = log::read(
        records
            .db
            .collection::<Document>(PLAN)
            .aggregate(pipeline)
            .await?,
    )
    .await?;
    Ok(rows
        .first()
        .and_then(|d| d.get_array("days").ok())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

/// Sent mails and answers and the mail that did not arrive, for each day since `since_ms`.
async fn per_day(
    records: &Records,
    org: &str,
    zone: &str,
    since_ms: i64,
) -> ApiResult<HashMap<String, (i64, i64, i64)>> {
    let when =
        doc! { "$dateToString": { "format": "%Y-%m-%d", "date": "$sentAt", "timezone": zone } };
    let count = |cond: Document| doc! { "$sum": { "$cond": [cond, 1, 0] } };
    let pipeline = vec![
        doc! { "$match": { "orgId": org, "status": "sent", "sentAt": { "$gte": DateTime::from_millis(since_ms) } } },
        doc! { "$group": { "_id": when,
        "sent": count(doc! { "$eq": ["$kind", "send"] }),
        "replies": count(doc! { "$eq": ["$kind", "reply"] }),
        "spam": count(doc! { "$eq": ["$placement", "spam"] }) } },
    ];
    let rows = log::read(
        records
            .db
            .collection::<Document>(LOG)
            .aggregate(pipeline)
            .await?,
    )
    .await?;
    Ok(rows
        .iter()
        .map(|d| {
            let n = |k: &str| number(d.get(k)).unwrap_or(0);
            (
                d.get_str("_id").unwrap_or_default().to_owned(),
                (n("sent"), n("replies"), n("spam")),
            )
        })
        .collect())
}

/// The totals of the last seven days by what happened to each row.
async fn week(records: &Records, org: &str, since_ms: i64) -> ApiResult<Value> {
    let pipeline = vec![
        doc! { "$match": { "orgId": org, "sentAt": { "$gte": DateTime::from_millis(since_ms) } } },
        doc! { "$group": { "_id": { "kind": "$kind", "status": "$status", "placement": "$placement" }, "n": { "$sum": 1 } } },
    ];
    let rows = log::read(
        records
            .db
            .collection::<Document>(LOG)
            .aggregate(pipeline)
            .await?,
    )
    .await?;
    let mut w = json!({ "sent": 0, "replies": 0, "failed": 0, "skipped": 0, "inbox": 0, "promotions": 0, "otherTab": 0,
        "spam": 0, "notFound": 0, "waiting": 0 });
    let add = |w: &mut Value, key: &str, n: i64| w[key] = json!(w[key].as_i64().unwrap_or(0) + n);
    for d in &rows {
        let Ok(id) = d.get_document("_id") else {
            continue;
        };
        let text = |k: &str| id.get_str(k).unwrap_or_default();
        let n = number(d.get("n")).unwrap_or(0);
        match (text("kind"), text("status")) {
            (_, "failed") => add(&mut w, "failed", n),
            (_, "skipped") => add(&mut w, "skipped", n),
            (kind, _) => {
                add(&mut w, if kind == "reply" { "replies" } else { "sent" }, n);
                let key = match text("placement") {
                    "inbox" => "inbox",
                    "promotions" => "promotions",
                    "other-tab" => "otherTab",
                    "spam" => "spam",
                    "not-found" => "notFound",
                    _ => "waiting",
                };
                add(&mut w, key, n);
            }
        }
    }
    Ok(w)
}

pub async fn dashboard(records: &Records, org: &str, days: i64, now_ms: i64) -> ApiResult<Value> {
    let days = if CHART_DAYS.contains(&days) { days } else { 14 };
    let plan = settings::get(records, org).await?;
    let boxes = pool::all(records, org).await?;
    let mut by_status = serde_json::Map::new();
    for s in [
        Status::Warming,
        Status::Ready,
        Status::NeedsRecovery,
        Status::Paused,
        Status::Error,
    ] {
        let n = boxes.iter().filter(|m| m.status == s).count();
        by_status.insert(s.as_str().to_owned(), json!(n));
    }
    let healths: Vec<i64> = boxes.iter().filter_map(|m| m.health).collect();
    let average = (!healths.is_empty()).then(|| {
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let mean = healths.iter().sum::<i64>() as f64 / healths.len() as f64;
        mean.round() as i64
    });
    let dates = labels(records, org, &plan.timezone, days, now_ms).await?;
    let counted = per_day(records, org, &plan.timezone, now_ms - (days + 1) * DAY_MS).await?;
    let chart: Vec<Value> = dates
        .iter()
        .rev()
        .map(|date| {
            let (sent, replies, spam) = counted.get(date).copied().unwrap_or((0, 0, 0));
            json!({ "date": date, "sent": sent, "replies": replies, "spam": spam })
        })
        .collect();
    Ok(json!({
        "mailboxes": { "total": boxes.len(), "most": MAX_MAILBOXES, "byStatus": by_status,
            "enabled": boxes.iter().filter(|m| m.enabled).count(), "averageHealth": average },
        "week": week(records, org, now_ms - HEALTH_DAYS * DAY_MS).await?,
        "chart": chart, "days": days,
        "domains": domain::list(records, org, &boxes).await?,
        "plan": plan.json(),
    }))
}
