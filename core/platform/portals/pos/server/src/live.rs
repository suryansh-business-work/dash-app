//! The live desk: on one page, the tables that are busy and since when, today's bills and takings by hour, the orders
//! waiting in the kitchen, the calls of the guests, and today's orders. "Today" is the shop's day (the offset in Settings).

use crate::desk::{Desk, major, minor, now_ms, num, text};
use crate::menu::offset;
use crate::rules::Rules;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::ApiResult;
use serde_json::{Value, json};

const DAY_MS: i64 = 86_400_000;

/// When the shop's day began, as records keep times, for an offset of `minutes`.
pub fn day_start(at_ms: i64, minutes: i64) -> String {
    let shift = minutes * 60_000;
    let start = (at_ms + shift).div_euclid(DAY_MS) * DAY_MS - shift;
    DateTime::from_millis(start)
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

/// The shop's hour of a time records keep.
fn hour_of(at: &str, minutes: i64) -> Option<i64> {
    let ms = DateTime::parse_rfc3339_str(at).ok()?.timestamp_millis();
    Some((ms + minutes * 60_000).rem_euclid(DAY_MS) / 3_600_000)
}

/// When today began for the shop.
pub async fn today_from(d: &Desk<'_>) -> ApiResult<String> {
    Ok(day_start(
        now_ms(),
        offset(&Rules::load(d).await?.utc_offset),
    ))
}

pub async fn board(d: &Desk<'_>) -> ApiResult<Value> {
    let minutes = offset(&Rules::load(d).await?.utc_offset);
    let from = day_start(now_ms(), minutes);
    let sold = d
        .find(
            "sales",
            doc! { "values.soldAt": { "$gte": &from }, "values.status": { "$ne": "voided" } },
        )
        .await?;
    let mut hours = [0_i64; 24];
    let mut takings = 0;
    for s in &sold {
        let cents = minor(num(&s.values, "total")) - minor(num(&s.values, "refunded"));
        takings += cents;
        if let Some(h) = hour_of(text(&s.values, "soldAt"), minutes) {
            hours[usize::try_from(h).unwrap_or(0)] += cents;
        }
    }
    let by_hour: Vec<Value> = hours
        .iter()
        .enumerate()
        .filter(|(_, c)| **c != 0)
        .map(|(h, c)| json!({ "hour": h, "takings": major(*c) }))
        .collect();
    let floor = crate::service::floor(d).await?;
    let tables = floor["tables"].as_array().cloned().unwrap_or_default();
    let busy: Vec<&Value> = tables.iter().filter(|t| t["status"] == "busy").collect();
    let kitchen = crate::kitchen::board(d, "").await?;
    let waiting: Vec<&Value> = kitchen["tickets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["status"] != "ready")
        .collect();
    let calls: Vec<Value> = tables
        .iter()
        .flat_map(|t| {
            t["calls"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut c| {
                    c["table"] = t["name"].clone();
                    c
                })
        })
        .collect();
    Ok(json!({
        "from": from, "tables": { "busy": busy, "count": tables.len() },
        "sales": { "bills": sold.len(), "takings": major(takings), "byHour": by_hour },
        "kitchen": waiting, "calls": calls, "orders": crate::orders::today(d, &from).await?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_shops_day_and_hour() {
        let at = DateTime::parse_rfc3339_str("2026-12-22T20:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(day_start(at, 0), "2026-12-22T00:00:00Z");
        assert_eq!(day_start(at, 330), "2026-12-22T18:30:00Z");
        assert_eq!(day_start(at, -300), "2026-12-22T05:00:00Z");
        assert_eq!(hour_of("2026-12-22T20:00:00Z", 330), Some(1));
        assert_eq!(hour_of("never", 0), None);
    }
}
