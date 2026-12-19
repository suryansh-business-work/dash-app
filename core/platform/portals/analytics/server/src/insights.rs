//! What deserves a look, found by the server itself: figures that missed their target, figures that moved a lot
//! against the compared period, and what records of the other portals did much more or less of than before. Small
//! numbers are left out, because one order more is no news. Nothing here is a guess: each line is two figures and the
//! way to what is behind them.

use crate::activity::{self, DAYS};
use crate::boards;
use crate::business::change_of;
use crate::explain::{self, Explained};
use crate::metrics::{Metric, Viewer, figure_options, label_of};
use crate::period::{PeriodQuery, Window, round1};
use crate::readers;
use crate::routes::{scope, window_json};
use crate::store;
use crate::targets;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::def::FieldType;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Serialize;
use serde_json::{Value, json};
use std::cmp::Ordering;

/// A change under this many percent is the usual ups and downs.
const LEAST_CHANGE: f64 = 20.0;
/// A rate must move this many points.
const LEAST_POINTS: f64 = 5.0;
/// Counts smaller than this in both periods say nothing.
const LEAST_COUNT: f64 = 10.0;
/// Lines shown, and of one portal or dashboard.
const MOST: usize = 15;
const MOST_OF_ONE: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Insight {
    /// target (it was missed), change, or new (there was none before).
    pub kind: &'static str,
    pub title: String,
    pub format: &'static str,
    pub value: Option<f64>,
    pub previous: Option<f64>,
    /// In percent; None when there was nothing before.
    pub change: Option<f64>,
    /// Whether that is good news; None says neither.
    pub good: Option<bool>,
    /// The target's line for these days, when it was missed.
    pub target: Option<f64>,
    pub metric: Metric,
    /// The dashboard or portal it is from.
    #[serde(skip)]
    group: String,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/analytics/insights", get(view))
}

/// Whether two values differ enough to tell somebody: the kind of news, if any.
fn news(value: Option<f64>, previous: Option<f64>, format: &str) -> Option<&'static str> {
    let (now, before) = (value?, previous?);
    if format == "percent" {
        return ((now - before).abs() >= LEAST_POINTS).then_some("change");
    }
    if format == "number" && now.max(before) < LEAST_COUNT {
        return None;
    }
    match change_of(value, previous) {
        None => (now > 0.0).then_some("new"),
        Some(c) => (c.abs() >= LEAST_CHANGE).then_some("change"),
    }
}

/// Missed targets first, then bad news, then the largest change; only a few of one place.
fn ranked(mut all: Vec<Insight>) -> Vec<Insight> {
    let rank = |i: &Insight| match (i.kind, i.good) {
        ("target", _) => 0,
        (_, Some(false)) => 1,
        _ => 2,
    };
    let size = |i: &Insight| i.change.map_or(LEAST_CHANGE, f64::abs);
    all.sort_by(|a, b| {
        let by_size = size(b).partial_cmp(&size(a)).unwrap_or(Ordering::Equal);
        rank(a)
            .cmp(&rank(b))
            .then(by_size)
            .then(a.title.cmp(&b.title))
    });
    let mut out: Vec<Insight> = Vec::new();
    for i in all {
        let same = out.iter().filter(|o| o.group == i.group).count();
        if same < MOST_OF_ONE && out.len() < MOST {
            out.push(i);
        }
    }
    out
}

async fn of_boards(
    records: &Records,
    org: &str,
    viewer: &Viewer,
    w: &Window,
) -> Result<Vec<Insight>, mongodb::error::Error> {
    let db = &records.db;
    let set = targets::of_org(db, org).await?;
    let options = figure_options(records);
    let mut out = Vec::new();
    let rules = readers::rules_of(db, org).await?;
    let open = |a: &str| a != "testing" && a != boards::WORK && rules.open(viewer, a);
    for (area, _) in boards::AREAS.iter().filter(|(a, _)| open(a)) {
        let Some(board) = boards::load(db, org, area, w, store::now()).await? else {
            continue;
        };
        let mut tiles = json!(board.tiles);
        targets::attach(&mut tiles, &set, w.days);
        for (t, kept) in board
            .tiles
            .iter()
            .zip(tiles.as_array().into_iter().flatten())
        {
            let Some((_, title)) = options.iter().find(|(k, _)| *k == t.key) else {
                continue;
            };
            let missed = kept["target"]["met"] == json!(false);
            let Some(kind) = (if missed {
                Some("target")
            } else {
                news(t.value, t.previous, t.format)
            }) else {
                continue;
            };
            let change = change_of(t.value, t.previous).map(round1);
            let moved = t.value.zip(t.previous).map(|(a, b)| a - b);
            out.push(Insight {
                kind,
                title: title.clone(),
                format: t.format,
                value: t.value,
                previous: t.previous,
                change,
                good: if missed {
                    Some(false)
                } else {
                    moved.map(|m| (m > 0.0) == t.higher_is_better)
                },
                target: if missed {
                    kept["target"]["line"].as_f64()
                } else {
                    None
                },
                metric: Metric {
                    source: "figures".into(),
                    figure: t.key.clone(),
                    ..Metric::default()
                },
                group: (*area).to_owned(),
            });
        }
    }
    Ok(out)
}

/// What records did, per module and per value of their choice fields, added up by the database.
async fn of_records(
    records: &Records,
    org: &str,
    viewer: &Viewer,
    w: &Window,
) -> Result<Vec<Insight>, mongodb::error::Error> {
    let db = &records.db;
    let [now, before] = activity::spans(w);
    // Counting that began inside the compared time would make everything look like growth.
    if activity::since(db, org)
        .await?
        .is_none_or(|since| since > before.0)
    {
        return Ok(Vec::new());
    }
    let inside = |(first, last): &(String, String)| doc! { "$and": [{ "$gte": ["$day", first] }, { "$lte": ["$day", last] }] };
    let sum = |span: &(String, String), what: &str| doc! { "$sum": { "$cond": [inside(span), { "$ifNull": [format!("${what}"), 0_i64] }, 0_i64] } };
    let rows: Vec<Document> = store::coll(db, DAYS)
        .aggregate([
            doc! { "$match": { "orgId": org, "$or": [
                { "day": { "$gte": &now.0, "$lte": &now.1 } },
                { "day": { "$gte": &before.0, "$lte": &before.1 } },
            ] } },
            doc! { "$group": {
                "_id": { "portal": "$portal", "module": "$module", "field": "$field", "value": "$value" },
                "created": sum(&now, "created"), "createdBefore": sum(&before, "created"),
                "reached": sum(&now, "reached"), "reachedBefore": sum(&before, "reached"),
            } },
        ])
        .await?
        .try_collect()
        .await?;
    let book = records.definitions();
    let mut out = Vec::new();
    for d in &rows {
        let Ok(id) = d.get_document("_id") else {
            continue;
        };
        let at = |k: &str| store::s(id, k);
        let field = at("field");
        let m = Metric {
            source: "records".into(),
            portal: at("portal"),
            module: at("module"),
            measure: if field.is_empty() {
                "created"
            } else {
                "reached"
            }
            .into(),
            value: at("value"),
            field,
            ..Metric::default()
        };
        let Some(module) = book.module(&m.portal, &m.module) else {
            continue;
        };
        // Whose records they are is nobody's news, and neither is a yes or no.
        let told = m.field.is_empty()
            || module
                .field(&m.field)
                .is_some_and(|f| f.kind == FieldType::Select && !f.private);
        if !told || module.admin_only || !viewer.sees(&m, &book) {
            continue;
        }
        let n = |k: &str| Some(store::int(d, k) as f64);
        let value = n(&m.measure);
        let previous = n(&format!("{}Before", m.measure));
        let Some(kind) = news(value, previous, "number") else {
            continue;
        };
        out.push(Insight {
            kind,
            title: label_of(records, &m),
            format: "number",
            value,
            previous,
            change: change_of(value, previous).map(round1),
            good: None,
            target: None,
            group: m.portal.clone(),
            metric: m,
        });
    }
    Ok(out)
}

pub async fn find(
    records: &Records,
    org: &str,
    viewer: &Viewer,
    q: &PeriodQuery,
) -> ApiResult<(Window, Vec<Insight>)> {
    let (w, _) = scope(&records.db, org, q).await?;
    let mut all = of_boards(records, org, viewer, &w).await?;
    all.extend(of_records(records, org, viewer, &w).await?);
    Ok((w, ranked(all)))
}

pub async fn list_of(
    records: &Records,
    org: &str,
    viewer: &Viewer,
    q: &PeriodQuery,
) -> ApiResult<Value> {
    let (w, found) = find(records, org, viewer, q).await?;
    Ok(json!({ "window": window_json(&w), "insights": found }))
}

/// The AI's words about exactly the lines the page shows.
pub async fn explained(
    records: &Records,
    org: &str,
    viewer: &Viewer,
    q: &PeriodQuery,
) -> ApiResult<Explained> {
    let (w, found) = find(records, org, viewer, q).await?;
    if found.is_empty() {
        return Err(ApiError::bad_request(
            "Nothing changed enough in this period to explain.",
        ));
    }
    let figures = json!({ "period": explain::period_json(&w), "changes": found.iter().map(line_json).collect::<Vec<_>>() });
    explain::explain(records, org, &figures, &viewer.email).await
}

fn line_json(i: &Insight) -> Value {
    json!({
        "name": i.title, "unit": i.format, "now": i.value, "before": i.previous, "changePercent": i.change,
        "goodNews": i.good, "missedTarget": i.target,
    })
}

async fn view(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let viewer = Viewer::of(&user, &access);
    Ok(Json(list_of(&state.records, &org, &viewer, &q).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_numbers_and_small_changes_are_no_news() {
        for (value, previous, format, want) in [
            (Some(3.0), Some(1.0), "number", None),
            (Some(100.0), Some(90.0), "number", None),
            (Some(100.0), Some(50.0), "number", Some("change")),
            (Some(40.0), Some(0.0), "number", Some("new")),
            (Some(0.0), Some(0.0), "currency", None),
            (Some(0.0), Some(300.0), "currency", Some("change")),
            (Some(12.0), Some(8.0), "percent", None),
            (Some(22.0), Some(8.0), "percent", Some("change")),
            (Some(22.0), None, "number", None),
        ] {
            assert_eq!(
                news(value, previous, format),
                want,
                "{value:?} {previous:?}"
            );
        }
    }

    #[test]
    fn missed_targets_come_first_and_no_place_fills_the_list() {
        let one =
            |kind: &'static str, title: &str, change: f64, good: Option<bool>, group: &str| {
                Insight {
                    kind,
                    title: title.into(),
                    format: "number",
                    value: None,
                    previous: None,
                    change: Some(change),
                    good,
                    target: None,
                    metric: Metric::default(),
                    group: group.into(),
                }
            };
        let mut all = vec![
            one("change", "up", 90.0, Some(true), "a"),
            one("change", "down", -30.0, Some(false), "a"),
            one("target", "missed", 1.0, Some(false), "b"),
        ];
        for n in 0..6 {
            all.push(one("change", &format!("c{n}"), 50.0, None, "c"));
        }
        let titles: Vec<String> = ranked(all).into_iter().map(|i| i.title).collect();
        assert_eq!(titles, ["missed", "down", "up", "c0", "c1", "c2", "c3"]);
    }
}
