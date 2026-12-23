//! Which named parts of a page (`data-track="buy-button"`) are seen, for how long, and used. The tracking script sends a
//! `component_view` when a visit leaves a page: the part's name, where it lies on the page (shares of the page, as clicks
//! are placed) and for how long at least half of it was in view. A part counts as seen after half a second.

use crate::heatmap::picture_of;
use crate::ingest::{ELEMENT_CLICK, SCREEN_VIEW};
use crate::period::{PeriodQuery, round1};
use crate::routes::{scope, window_json};
use crate::store::{self, EVENTS};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const COMPONENT_VIEW: &str = "component_view";
/// A part seen by fewer visits than this is not called ignored: too few looked.
pub const MIN_VIEWS: i64 = 20;
const MAX_SCREENS: i64 = 200;
const MAX_PARTS: i64 = 100;

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/analytics/components", get(components))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Asked {
    pub screen: String,
}

fn number(d: &Document, key: &str) -> Option<f64> {
    match d.get(key) {
        Some(Bson::Double(n)) => Some(*n),
        Some(Bson::Int32(n)) => Some(f64::from(*n)),
        Some(Bson::Int64(n)) => Some(*n as f64),
        _ => None,
    }
}

/// One part of a screen as it is told: how many visits saw it, used it, and for how long.
fn part_of(d: &Document, clicks: i64, page_views: i64) -> Value {
    let seen = store::int(d, "views");
    let here = |key: &str| number(d, key).map(round1);
    let (x, y, w, h) = (here("x"), here("y"), here("w"), here("h"));
    let placed = [x, y, w, h].iter().all(Option::is_some) && w > Some(0.0) && h > Some(0.0);
    let pct = |n: i64, of: i64| (of > 0).then(|| round1((n as f64 * 100.0 / of as f64).min(100.0)));
    json!({
        "name": store::s(d, "_id"), "views": seen, "clicks": clicks,
        "clickRate": pct(clicks, seen),
        "seenShare": pct(seen, page_views),
        "averageExposureMs": (seen > 0).then(|| (number(d, "ms").unwrap_or(0.0) / seen as f64).round() as i64),
        "box": placed.then(|| json!({ "x": x, "y": y, "w": w, "h": h })),
        "ignored": seen >= MIN_VIEWS && clicks == 0,
    })
}

async fn aggregate(
    db: &Database,
    filter: Document,
    group: Document,
) -> Result<Vec<Document>, mongodb::error::Error> {
    store::coll(db, EVENTS)
        .aggregate([doc! { "$match": filter }, doc! { "$group": group }])
        .await?
        .try_collect()
        .await
}

/// The parts of a screen (the one with most views when none is named) with how they were seen and used.
pub async fn components_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    a: &Asked,
) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let (from, to) = (w.from, w.to);
    let mut base = doc! { "orgId": org, "occurredAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    narrow.apply(&mut base);

    let mut seen = base.clone();
    seen.extend(doc! { "eventName": COMPONENT_VIEW, "screenName": { "$gt": "" }, "elementId": { "$gt": "" } });
    let mut screens: Vec<Document> =
        aggregate(db, seen, doc! { "_id": "$screenName", "n": { "$sum": 1 } }).await?;
    screens.sort_by(|a, b| {
        store::int(b, "n")
            .cmp(&store::int(a, "n"))
            .then_with(|| store::s(a, "_id").cmp(&store::s(b, "_id")))
    });
    screens.truncate(MAX_SCREENS as usize);
    let screens: Vec<String> = screens.iter().map(|d| store::s(d, "_id")).collect();
    let wanted = a.screen.trim();
    let screen = if wanted.is_empty() {
        screens.first().cloned().unwrap_or_default()
    } else {
        wanted.to_owned()
    };
    if screen.is_empty() || !screens.contains(&screen) {
        let picture = if screen.is_empty() {
            Value::Null
        } else {
            picture_of(db, org, &screen, narrow.platform.as_deref()).await?
        };
        return Ok(
            json!({ "window": window_json(&w), "screens": screens, "screen": screen, "picture": picture, "pageViews": 0, "pageRatio": null, "parts": [] }),
        );
    }

    let mut f = base.clone();
    f.extend(
        doc! { "eventName": COMPONENT_VIEW, "screenName": &screen, "elementId": { "$gt": "" } },
    );
    let mut rows = aggregate(db, f, doc! {
        "_id": "$elementId", "views": { "$sum": 1 }, "ms": { "$sum": "$properties.exposure_ms" },
        "x": { "$avg": "$properties.box_x" }, "y": { "$avg": "$properties.box_y" },
        "w": { "$avg": "$properties.box_w" }, "h": { "$avg": "$properties.box_h" },
        "pageW": { "$avg": "$properties.page_w" }, "pageH": { "$avg": "$properties.page_h" },
    })
    .await?;
    rows.sort_by(|a, b| {
        store::int(b, "views")
            .cmp(&store::int(a, "views"))
            .then_with(|| store::s(a, "_id").cmp(&store::s(b, "_id")))
    });
    rows.truncate(MAX_PARTS as usize);

    let names: Vec<String> = rows.iter().map(|d| store::s(d, "_id")).collect();
    let mut f = base.clone();
    f.extend(
        doc! { "eventName": ELEMENT_CLICK, "screenName": &screen, "elementId": { "$in": &names } },
    );
    let clicks: HashMap<String, i64> =
        aggregate(db, f, doc! { "_id": "$elementId", "n": { "$sum": 1 } })
            .await?
            .iter()
            .map(|d| (store::s(d, "_id"), store::int(d, "n")))
            .collect();
    let mut f = base;
    f.extend(doc! { "eventName": SCREEN_VIEW, "screenName": &screen });
    let page_views: i64 = aggregate(db, f, doc! { "_id": Bson::Null, "n": { "$sum": 1 } })
        .await?
        .first()
        .map_or(0, |d| store::int(d, "n"));

    // How tall the page is against how wide, as the visits saw it: the parts are drawn in that shape.
    let ratio = {
        let sum = |key: &str| rows.iter().filter_map(|d| number(d, key)).sum::<f64>();
        let count = |key: &str| rows.iter().filter(|d| number(d, key).is_some()).count() as f64;
        let (pw, ph) = (
            sum("pageW") / count("pageW").max(1.0),
            sum("pageH") / count("pageH").max(1.0),
        );
        (pw > 0.0 && ph > 0.0).then(|| round1(ph / pw * 10.0) / 10.0)
    };
    let parts: Vec<Value> = rows
        .iter()
        .map(|d| {
            part_of(
                d,
                clicks.get(&store::s(d, "_id")).copied().unwrap_or(0),
                page_views,
            )
        })
        .collect();
    let picture = picture_of(db, org, &screen, narrow.platform.as_deref()).await?;
    Ok(json!({
        "window": window_json(&w), "screens": screens, "screen": screen, "picture": picture,
        "pageViews": page_views, "pageRatio": ratio, "minViews": MIN_VIEWS, "parts": parts,
    }))
}

async fn components(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(a): Query<Asked>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(components_of(&state.records.db, &org, &q, &a).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_part_with_its_rates_and_place() {
        let row = doc! { "_id": "buy", "views": 40_i64, "ms": 80_000.0, "x": 10.04, "y": 20.0, "w": 30.0, "h": 5.0 };
        let p = part_of(&row, 4, 80);
        assert_eq!(
            (
                p["clickRate"].clone(),
                p["seenShare"].clone(),
                p["averageExposureMs"].clone()
            ),
            (json!(10.0), json!(50.0), json!(2000))
        );
        assert_eq!(
            p["box"],
            json!({ "x": 10.0, "y": 20.0, "w": 30.0, "h": 5.0 })
        );
        assert_eq!(p["ignored"], json!(false));
        // Seen by many, used by nobody: ignored. Seen by few: not enough to say.
        assert_eq!(part_of(&row, 0, 80)["ignored"], json!(true));
        let few = doc! { "_id": "faq", "views": 3_i64 };
        let p = part_of(&few, 0, 0);
        assert_eq!(
            (
                p["ignored"].clone(),
                p["box"].clone(),
                p["seenShare"].clone()
            ),
            (json!(false), Value::Null, Value::Null)
        );
        // More people saw it than opened the page, as when a page's views are not all tracked: never above 100.
        assert_eq!(part_of(&row, 0, 10)["seenShare"], json!(100.0));
    }
}
