//! A target on a figure: what it should reach, or stay under. A total (sign-ups, revenue, sessions) is set for a month
//! and measured for the days on the page; a rate, an average or a count of people is compared as it was set.

use crate::audit;
use crate::boards::{AREAS, area_of};
use crate::period::round1;
use crate::routes::manager;
use crate::store;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::put;
use axum::{Json, Router};
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const TARGETS: &str = "_tile_targets";
const MONTH_DAYS: f64 = 30.0;
const MOST: f64 = 1e15;
/// Counts and amounts that do not add up over days: people seen twice are one person, an average is no total.
const NOT_TOTALS: [&str; 31] = [
    "product-active-users",
    "product-daily-average",
    "product-weekly",
    "product-monthly",
    "revenue-avg-payment",
    "revenue-payers",
    "costs-per-day",
    "costs-providers",
    "testing-suites-failed",
    "payments-open-cases",
    "payouts-waiting",
    "payouts-overdue",
    "support-open",
    "support-rating",
    "people-headcount",
    "people-on-notice",
    "legal-outdated",
    "legal-unanswered",
    "forms-waiting",
    "customers-all",
    "customers-active",
    "customers-worth",
    "messages-each",
    "social-followers",
    "social-accounts",
    "social-lost",
    "social-each",
    "errors-open",
    "errors-back",
    "files-size",
    "files-count",
];

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/analytics/targets/{key}", put(set_target))
}

/// Whether a figure grows with the days counted, so its target is one for a month.
pub fn is_total(key: &str, format: &str) -> bool {
    matches!(format, "number" | "currency") && !NOT_TOTALS.contains(&key)
}

pub async fn of_org(
    db: &Database,
    org: &str,
) -> Result<HashMap<String, f64>, mongodb::error::Error> {
    let d = store::coll(db, TARGETS)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(d.as_ref()
        .and_then(|d| d.get_document("values").ok())
        .map(|v| {
            v.iter()
                .filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n)))
                .collect()
        })
        .unwrap_or_default())
}

/// Puts each tile's target on it: as set, for these days, and whether the figure is there.
pub fn attach(tiles: &mut Value, targets: &HashMap<String, f64>, days: i64) {
    for t in tiles.as_array_mut().into_iter().flatten() {
        let key = t["key"].as_str().unwrap_or_default().to_owned();
        let monthly = is_total(&key, t["format"].as_str().unwrap_or_default());
        t["monthly"] = json!(monthly);
        let Some(goal) = targets.get(&key) else {
            continue;
        };
        let line = if monthly {
            round1(goal * days as f64 / MONTH_DAYS)
        } else {
            *goal
        };
        let higher = t["higherIsBetter"].as_bool().unwrap_or(true);
        let met = t["value"]
            .as_f64()
            .map(|v| if higher { v >= line } else { v <= line });
        t["target"] = json!({ "goal": goal, "line": line, "met": met });
    }
}

/// Sets a figure's target; None takes it away.
pub async fn save(
    records: &Records,
    org: &str,
    by: &str,
    key: &str,
    value: Option<f64>,
) -> ApiResult<Value> {
    let plain = key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !plain || !key.contains('-') || !AREAS.iter().any(|(a, _)| *a == area_of(key)) {
        return Err(ApiError::not_found("No such figure."));
    }
    if value.is_some_and(|v| !(0.0..=MOST).contains(&v)) {
        let mut e = FieldErrors::new();
        e.insert("value".into(), "Use a number from 0 up.".into());
        return Err(ApiError::invalid(e));
    }
    let field = format!("values.{key}");
    let mut change = Document::new();
    let mut one = Document::new();
    one.insert(
        field,
        value.map_or(Bson::String(String::new()), Bson::Double),
    );
    change.insert(if value.is_some() { "$set" } else { "$unset" }, one);
    change
        .entry("$set".into())
        .or_insert_with(|| Bson::Document(Document::new()));
    if let Ok(set) = change.get_document_mut("$set") {
        set.insert("updatedBy", by);
        set.insert("updatedAt", DateTime::now());
    }
    store::coll(&records.db, TARGETS)
        .update_one(doc! { "_id": org }, change)
        .upsert(true)
        .await?;
    let told = json!({ "target": value });
    audit::publish(records, org, by, "targets.updated", (key, key), told).await;
    Ok(json!({ "key": key, "target": value }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetBody {
    value: Option<f64>,
}

async fn set_target(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
    Json(b): Json<TargetBody>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, "set targets").await?;
    if area_of(&key) == "testing" && !user.admin {
        return Err(ApiError::forbidden(
            "Test runs are for dashapp's platform team.",
        ));
    }
    Ok(Json(
        save(&state.records, &org, &user.email, &key, b.value).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_a_months_target_for_the_days_shown() {
        let mut tiles = json!([
            { "key": "revenue-collected", "format": "currency", "value": 400.0, "higherIsBetter": true },
            { "key": "revenue-refund-rate", "format": "percent", "value": 4.0, "higherIsBetter": false },
            { "key": "product-weekly", "format": "number", "value": null, "higherIsBetter": true },
            { "key": "growth-signups", "format": "number", "value": 3.0, "higherIsBetter": true },
        ]);
        let set = HashMap::from([
            ("revenue-collected".to_owned(), 3000.0),
            ("revenue-refund-rate".to_owned(), 5.0),
            ("product-weekly".to_owned(), 10.0),
        ]);
        attach(&mut tiles, &set, 7);
        assert_eq!(
            tiles[0]["target"],
            json!({ "goal": 3000.0, "line": 700.0, "met": false })
        );
        assert_eq!(tiles[1]["target"]["met"], true, "lower is better");
        assert_eq!(
            tiles[2]["target"],
            json!({ "goal": 10.0, "line": 10.0, "met": null }),
            "a figure nobody measured is neither met nor missed"
        );
        assert!(tiles[3].get("target").is_none());
        assert_eq!(
            (tiles[3]["monthly"].clone(), tiles[2]["monthly"].clone()),
            (json!(true), json!(false))
        );
    }
}
