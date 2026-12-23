//! Where on a screen people click and how far down they get, from the positions the tracker sends with its clicks and
//! when a page is left. Positions are shares of the page, so visits on large and small windows add up. One screen can
//! be laid beside itself: in the period before, on another platform or in another version.

use crate::ingest::{APP_BACKGROUND, ELEMENT_CLICK, SCREEN_VIEW};
use crate::period::{PeriodQuery, round1};
use crate::routes::{scope, window_json};
use crate::store::{self, EVENTS, Narrow};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The page is cut in this many columns and rows.
pub const COLUMNS: i32 = 10;
pub const ROWS: i32 = 20;
const MAX_SCREENS: i64 = 200;
/// The records that hold a picture of a screen.
pub const PICTURES: &str = "screen-pictures";

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/analytics/heatmap", get(heatmap))
}

/// One screen, and what it is laid beside.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Asked {
    pub screen: String,
    /// before (the compared period), platform or version; nothing for one heatmap.
    pub by: String,
    /// The other platform or version.
    pub against: String,
}

/// One part of the page that was clicked.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cell {
    pub row: i32,
    pub column: i32,
    pub clicks: i64,
    /// Of all the clicks on this screen, in percent.
    pub share: f64,
    /// What is clicked there most.
    pub element: String,
}

/// How many visits got at least this far down.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reach {
    pub depth: i32,
    pub visits: i64,
    pub share: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heat {
    pub clicks: i64,
    pub cells: Vec<Cell>,
    /// Visits whose scrolling is known.
    pub visits: i64,
    pub average_depth: Option<f64>,
    pub reach: Vec<Reach>,
}

/// Clicks by place and element, put together by place.
fn cells_of(rows: &[(i32, i32, String, i64)]) -> (i64, Vec<Cell>) {
    let mut places: HashMap<(i32, i32), (i64, i64, &str)> = HashMap::new();
    for (row, column, element, n) in rows {
        let at = places.entry((*row, *column)).or_default();
        at.0 += n;
        if !element.is_empty() && (*n, at.2) > (at.1, element.as_str()) {
            (at.1, at.2) = (*n, element);
        }
    }
    let all: i64 = places.values().map(|p| p.0).sum();
    let mut out: Vec<Cell> = places
        .into_iter()
        .map(|((row, column), (clicks, _, element))| Cell {
            row,
            column,
            clicks,
            share: round1(clicks as f64 * 100.0 / all as f64),
            element: element.to_owned(),
        })
        .collect();
    out.sort_by_key(|c| (-c.clicks, c.row, c.column));
    (all, out)
}

/// Visits by the tenth of the page they got to, turned into how many got at least to each.
fn reach_of(tenths: &HashMap<i32, i64>) -> Vec<Reach> {
    let all: i64 = tenths.values().sum();
    if all == 0 {
        return Vec::new();
    }
    (1..=10)
        .map(|t| {
            let visits: i64 = tenths
                .iter()
                .filter(|(k, _)| **k >= t)
                .map(|(_, n)| n)
                .sum();
            Reach {
                depth: t * 10,
                visits,
                share: round1(visits as f64 * 100.0 / all as f64),
            }
        })
        .collect()
}

fn int32(d: &Document, key: &str) -> i32 {
    i32::try_from(store::int(d, key)).unwrap_or_default()
}

async fn heat(
    db: &Database,
    org: &str,
    screen: &str,
    (from, to): (i64, i64),
    narrow: &Narrow,
) -> Result<Heat, mongodb::error::Error> {
    let mut base = doc! { "orgId": org, "occurredAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    narrow.apply(&mut base);
    let within = doc! { "$type": "number", "$gte": 0, "$lte": 100 };
    let mut clicked = base.clone();
    clicked.extend(doc! { "eventName": ELEMENT_CLICK, "screenName": screen, "properties.click_x": &within, "properties.click_y": &within });
    let part = |field: &str, parts: i32| {
        let share = doc! { "$floor": { "$multiply": [{ "$divide": [field, 100] }, parts] } };
        doc! { "$min": [parts - 1, share] }
    };
    let rows: Vec<Document> = store::coll(db, EVENTS)
        .aggregate([
            doc! { "$match": clicked },
            doc! { "$group": {
                "_id": { "r": part("$properties.click_y", ROWS), "c": part("$properties.click_x", COLUMNS), "e": { "$ifNull": ["$elementName", ""] } },
                "n": { "$sum": 1 },
            } },
        ])
        .await?
        .try_collect()
        .await?;
    let found: Vec<(i32, i32, String, i64)> = rows
        .iter()
        .filter_map(|d| {
            let id = d.get_document("_id").ok()?;
            Some((
                int32(id, "r"),
                int32(id, "c"),
                store::s(id, "e"),
                store::int(d, "n"),
            ))
        })
        .collect();
    let (clicks, cells) = cells_of(&found);

    // The depth comes with the next page's view, or when the page goes to the background: once or more a visit.
    let mut left = base;
    left.extend(doc! { "properties.scroll_depth": within, "$or": [
        { "eventName": SCREEN_VIEW, "previousScreen": screen },
        { "eventName": APP_BACKGROUND, "screenName": screen },
    ] });
    let rows: Vec<Document> = store::coll(db, EVENTS)
        .aggregate([
            doc! { "$match": left },
            doc! { "$group": { "_id": "$sessionId", "depth": { "$max": "$properties.scroll_depth" } } },
            doc! { "$group": { "_id": { "$floor": { "$divide": ["$depth", 10] } }, "n": { "$sum": 1 }, "sum": { "$sum": "$depth" } } },
        ])
        .await?
        .try_collect()
        .await?;
    let tenths: HashMap<i32, i64> = rows
        .iter()
        .map(|d| (int32(d, "_id"), store::int(d, "n")))
        .collect();
    let visits: i64 = tenths.values().sum();
    let total: f64 = rows
        .iter()
        .map(|d| match d.get("sum") {
            Some(Bson::Double(n)) => *n,
            _ => store::int(d, "sum") as f64,
        })
        .sum();
    Ok(Heat {
        clicks,
        cells,
        visits,
        average_depth: (visits > 0).then(|| round1(total / visits as f64)),
        reach: reach_of(&tenths),
    })
}

/// Each place's share of the clicks here less its share there, in points; only where there is a difference.
fn difference(here: &Heat, there: &Heat) -> Vec<Value> {
    let share = |h: &Heat, at: (i32, i32)| {
        let cell = h.cells.iter().find(|c| (c.row, c.column) == at);
        cell.map_or(0.0, |c| c.share)
    };
    let mut places: Vec<(i32, i32)> = [here, there]
        .iter()
        .flat_map(|h| h.cells.iter().map(|c| (c.row, c.column)))
        .collect();
    places.sort_unstable();
    places.dedup();
    let mut out: Vec<(f64, (i32, i32))> = places
        .into_iter()
        .map(|at| (round1(share(here, at) - share(there, at)), at))
        .filter(|(points, _)| *points != 0.0)
        .collect();
    out.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    out.into_iter()
        .map(|(points, (row, column))| json!({ "row": row, "column": column, "points": points }))
        .collect()
}

async fn screens(
    db: &Database,
    org: &str,
    (from, to): (i64, i64),
    narrow: &Narrow,
) -> Result<Vec<String>, mongodb::error::Error> {
    let mut f = doc! { "orgId": org, "eventName": SCREEN_VIEW, "screenName": { "$gt": "" }, "occurredAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } };
    narrow.apply(&mut f);
    let rows: Vec<Document> = store::coll(db, EVENTS)
        .aggregate([
            doc! { "$match": f },
            doc! { "$group": { "_id": "$screenName", "n": { "$sum": 1 } } },
            doc! { "$sort": { "n": -1, "_id": 1 } },
            doc! { "$limit": MAX_SCREENS },
        ])
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(|d| store::s(d, "_id")).collect())
}

/// The picture kept for a screen: the one for this platform, else the one for every platform. `null` when there is none.
pub async fn picture_of(
    db: &Database,
    org: &str,
    screen: &str,
    platform: Option<&str>,
) -> Result<Value, mongodb::error::Error> {
    let wanted: Vec<&str> = platform.into_iter().chain(["any"]).collect();
    let rows: Vec<Document> = store::coll(db, PICTURES)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.screen": screen, "values.platform": { "$in": &wanted } })
        .await?
        .try_collect()
        .await?;
    let rows: Vec<RecordView> = rows.iter().map(RecordView::from_doc).collect();
    for platform in wanted {
        let found = rows
            .iter()
            .find(|r| r.values.get("platform").and_then(Value::as_str) == Some(platform));
        let Some(id) = found.and_then(|r| r.values.get("picture")?.get("id")?.as_str()) else {
            continue;
        };
        return Ok(json!({
            "id": id, "url": format!("/api/o/{org}/files/{id}"), "platform": platform,
            "record": found.map(|r| r.id.clone()),
        }));
    }
    Ok(Value::Null)
}

/// The heatmap of a screen (the one seen most when none is named), and of what it is laid beside.
pub async fn heatmap_of(db: &Database, org: &str, q: &PeriodQuery, a: &Asked) -> ApiResult<Value> {
    let (w, narrow) = scope(db, org, q).await?;
    let now = (w.from, w.to);
    let screens = screens(db, org, now, &narrow).await?;
    let wanted = a.screen.trim();
    let screen = if wanted.is_empty() {
        screens.first().cloned().unwrap_or_default()
    } else {
        wanted.to_owned()
    };
    let against = a.against.trim();
    let beside = match a.by.as_str() {
        "" => None,
        "before" => Some(((w.prev_from, w.prev_to), narrow.clone())),
        "platform" | "version" if against.is_empty() => {
            return Err(ApiError::bad_request(format!(
                "Name the {} to compare with.",
                a.by
            )));
        }
        "platform" => Some((
            now,
            Narrow {
                platform: Some(against.to_owned()),
                ..narrow.clone()
            },
        )),
        "version" => Some((
            now,
            Narrow {
                app_version: Some(against.to_owned()),
                ..narrow.clone()
            },
        )),
        _ => {
            return Err(ApiError::bad_request(
                "Compare by before, platform or version.",
            ));
        }
    };
    let here = heat(db, org, &screen, now, &narrow).await?;
    let compared = match beside {
        None => None,
        Some((when, narrow)) => Some(heat(db, org, &screen, when, &narrow).await?),
    };
    let picture = picture_of(db, org, &screen, narrow.platform.as_deref()).await?;
    Ok(json!({
        "window": window_json(&w), "screens": screens, "screen": screen, "picture": picture, "columns": COLUMNS, "rows": ROWS,
        "difference": compared.as_ref().map(|c| difference(&here, c)), "heat": here, "compared": compared,
    }))
}

async fn heatmap(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(a): Query<Asked>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(heatmap_of(&state.records.db, &org, &q, &a).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_clicks_together_by_place() {
        let (all, cells) = cells_of(&[
            (0, 1, "Menu".into(), 2),
            (0, 1, "Logo".into(), 1),
            (4, 5, String::new(), 1),
        ]);
        assert_eq!(all, 4);
        assert_eq!(
            (cells[0].clicks, cells[0].share, cells[0].element.as_str()),
            (3, 75.0, "Menu")
        );
        assert_eq!(
            (cells[1].row, cells[1].column, cells[1].element.as_str()),
            (4, 5, "")
        );
    }

    #[test]
    fn counts_who_got_at_least_that_far() {
        assert!(reach_of(&HashMap::new()).is_empty());
        let r = reach_of(&HashMap::from([(0, 1), (3, 1), (10, 2)]));
        assert_eq!((r[0].depth, r[0].visits, r[0].share), (10, 3, 75.0));
        assert_eq!((r[2].visits, r[3].visits, r[9].visits), (3, 2, 2));
    }

    #[test]
    fn a_difference_is_in_points_of_share() {
        let of = |rows: &[(i32, i32, String, i64)]| {
            let (clicks, cells) = cells_of(rows);
            Heat {
                clicks,
                cells,
                ..Heat::default()
            }
        };
        let here = of(&[(0, 0, String::new(), 3), (1, 1, String::new(), 1)]);
        let there = of(&[
            (0, 0, String::new(), 1),
            (2, 2, String::new(), 1),
            (1, 1, String::new(), 2),
        ]);
        let d = difference(&here, &there);
        assert_eq!(d[0], json!({ "row": 0, "column": 0, "points": 50.0 }));
        assert_eq!(d.len(), 3);
        assert!(difference(&here, &here).is_empty());
    }
}
