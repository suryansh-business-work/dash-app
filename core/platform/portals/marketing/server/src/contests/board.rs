//! Leaderboards: everybody with points on a board in a month, a year or all time, the most points first. Equal points
//! never depend on chance: who reached them first is in front. Months and years follow the organization's clock.

use super::points::{HOLDERS, LEDGER, Plan, Prize, plan};
use super::results::{self, Place, reward};
use crate::common::{business, conflict, refuse};
use crate::engagement::{allowed, customer};
use crate::util::{day_key, day_start, instant, now_ms};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Places the team sees.
const SHOWN: i64 = 100;

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/boards/{board}", get(look))
        .route("/p/{org}/boards/{board}/me", post(mine))
}

/// A month, a year or all time, as instants; without them it is all time.
pub struct Window {
    /// "2026-11", "2026" or "all".
    pub key: String,
    /// month, year or all.
    pub period: &'static str,
    pub days: Option<(i64, i64)>,
}

/// Reads "month" and "year" (the running ones), "2026-11", "2026" and "all".
pub async fn window(records: &Records, org: &str, asked: &str, now: i64) -> ApiResult<Window> {
    let offset = crate::api_planner::clock(records, org).await?;
    let today = day_key(now, offset);
    let key = match asked.trim() {
        "" | "month" => today[..7].to_owned(),
        "year" => today[..4].to_owned(),
        given => given.to_owned(),
    };
    if key == "all" {
        return Ok(Window {
            key,
            period: "all",
            days: None,
        });
    }
    let (period, first) = match key.len() {
        4 => ("year", format!("{key}-01-01")),
        _ => ("month", format!("{key}-01")),
    };
    let no = || refuse("Ask for month, year, all, or one like 2026-11 or 2026.");
    let from = day_start(&first, offset).ok_or_else(no)?;
    // Some day of the next one, taken back to its first.
    let later = day_key(
        from + (if period == "year" { 370 } else { 32 }) * crate::util::DAY_MS,
        offset,
    );
    let next = if period == "year" {
        format!("{}-01-01", &later[..4])
    } else {
        format!("{}-01", &later[..7])
    };
    let until = day_start(&next, offset).ok_or_else(no)?;
    Ok(Window {
        key,
        period,
        days: Some((from, until)),
    })
}

/// People by points in a window: match, add up, leave out who has none.
fn steps(org: &str, board: &str, w: &Window, person: Option<&str>) -> Vec<Document> {
    let mut f = doc! { "orgId": org, "board": board };
    if let Some((from, until)) = w.days {
        f.insert("counts", doc! { "$gte": from, "$lt": until });
    }
    if let Some(p) = person {
        f.insert("person", p);
    }
    // The last moment somebody gained something is when they reached what they have.
    let gained = doc! { "$cond": [{ "$gt": ["$points", 0] }, "$counts", 0_i64] };
    vec![
        doc! { "$match": f },
        doc! { "$group": { "_id": "$person", "points": { "$sum": "$points" }, "reached": { "$max": gained } } },
        doc! { "$match": { "points": { "$gt": 0 } } },
    ]
}

async fn read(records: &Records, steps: Vec<Document>) -> ApiResult<Vec<Document>> {
    let ledger = records.db.collection::<Document>(LEDGER);
    Ok(ledger.aggregate(steps).await?.try_collect().await?)
}

async fn how_many(records: &Records, mut of: Vec<Document>) -> ApiResult<i64> {
    of.push(doc! { "$count": "n" });
    let found = read(records, of).await?;
    Ok(found
        .first()
        .and_then(|d| d.get_i32("n").ok())
        .map_or(0, i64::from))
}

/// The best places of a board.
#[allow(clippy::cast_precision_loss)]
async fn places(
    records: &Records,
    org: &str,
    board: &str,
    w: &Window,
    limit: i64,
) -> ApiResult<Vec<Place>> {
    let mut all = steps(org, board, w, None);
    all.push(doc! { "$sort": { "points": -1, "reached": 1, "_id": 1 } });
    all.push(doc! { "$limit": limit });
    let rows = read(records, all).await?;
    let people: Vec<&str> = rows.iter().filter_map(|r| r.get_str("_id").ok()).collect();
    let who = doc! { "orgId": org, "board": board, "person": { "$in": people } };
    let holders = records.db.collection::<Document>(HOLDERS);
    let held: Vec<Document> = holders.find(who).await?.try_collect().await?;
    let by_person = |d| (Document::get_str(d, "person").unwrap_or_default(), d);
    let names: HashMap<&str, &Document> = held.iter().map(by_person).collect();
    let place = |(rank, r): (i64, &Document)| {
        let person = r.get_str("_id").unwrap_or_default();
        let get = |k: &str| {
            names
                .get(person)
                .and_then(|d| d.get_str(k).ok())
                .unwrap_or_default()
        };
        let shown = match get("shown") {
            "" => super::play::initials(get("name")),
            own => own.to_owned(),
        };
        Place {
            rank,
            who: person.to_owned(),
            name: get("name").to_owned(),
            shown,
            email: person.to_owned(),
            score: r.get_i64("points").unwrap_or(0) as f64,
            ..Place::default()
        }
    };
    Ok((1..).zip(&rows).map(place).collect())
}

/// The rewards that are on for a board and period.
fn rewards(plan: &Plan, board: &str, period: &str) -> Vec<super::Reward> {
    let on = plan
        .rewards
        .iter()
        .filter(|r| r.on && r.board == board && r.period == period);
    let mut all: Vec<super::Reward> = on.map(Prize::reward).collect();
    all.sort_by_key(|r| (r.from, r.to));
    all
}

fn gone() -> ApiError {
    ApiError::not_found("There is no leaderboard at this address.")
}

/// A board for the team: places with names, how many people, what the places bring and what was published.
pub async fn show(records: &Records, org: &str, board: &str, asked: &str) -> ApiResult<Value> {
    let plan = plan(records, org).await?;
    let b = plan.board(board).ok_or_else(gone)?;
    let now = now_ms();
    let w = window(records, org, asked, now).await?;
    let mut rows = places(records, org, board, &w, SHOWN).await?;
    let brings = rewards(&plan, board, w.period);
    reward(&mut rows, &brings);
    Ok(json!({
        "board": b, "period": w.period, "key": w.key, "from": w.days.map(|d| instant(d.0)),
        "until": w.days.map(|d| instant(d.1)), "over": w.days.is_some_and(|d| d.1 <= now), "rows": rows,
        "people": how_many(records, steps(org, board, &w, None)).await?, "rewards": brings,
        "versions": results::versions(records, org, &format!("board:{board}:{}", w.key)).await?,
    }))
}

/// What publishing a finished month or year of a board would say; `rest` is `<board>:<2026-11 or 2026>`.
pub async fn closing(records: &Records, org: &str, rest: &str) -> ApiResult<(String, Vec<Place>)> {
    let (board, key) = rest.split_once(':').unwrap_or((rest, ""));
    let plan = plan(records, org).await?;
    let b = plan.board(board).ok_or_else(gone)?;
    let now = now_ms();
    let w = window(records, org, key, now).await?;
    if w.key != key || w.days.is_none_or(|d| d.1 > now) {
        return Err(conflict("Publish a month or year once it is over."));
    }
    let brings = rewards(&plan, board, w.period);
    let last = brings.iter().map(|r| r.to).max().unwrap_or(3);
    let mut rows = places(records, org, board, &w, last).await?;
    reward(&mut rows, &brings);
    Ok((format!("{}, {}", b.name, w.key), rows))
}

// ---- The public page ----

/// The boards anyone may look at.
pub async fn open_boards(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let plan = plan(records, org).await?;
    let open = plan.boards.iter().filter(|b| b.public);
    Ok(open
        .map(|b| json!({ "id": b.id, "name": b.name, "about": b.about }))
        .collect())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Asked {
    pub period: String,
}

type Res = ApiResult<Json<Value>>;
type One = Path<(String, String)>;

async fn look(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, board)): One,
    Query(q): Query<Asked>,
) -> Res {
    allowed(&st, &h, &org).await?;
    let records = &st.records;
    let plan = plan(records, &org).await?;
    let b = plan.board(&board).filter(|b| b.public).ok_or_else(gone)?;
    let w = window(records, &org, &q.period, now_ms()).await?;
    let mut rows = places(records, &org, &board, &w, b.top).await?;
    let brings = rewards(&plan, &board, w.period);
    reward(&mut rows, &brings);
    let published = results::latest(records, &org, &format!("board:{board}:{}", w.key)).await?;
    let earns = plan
        .rules
        .iter()
        .filter(|r| r.on && r.board == board && r.points > 0);
    let earns = earns.map(|r| json!({ "name": r.name, "points": r.points, "per": r.per }));
    Ok(Json(json!({
        "org": business(records, &org).await?, "board": { "id": b.id, "name": b.name, "about": b.about },
        "period": w.period, "key": w.key, "rows": rows.iter().map(Place::public).collect::<Vec<_>>(),
        "people": how_many(records, steps(&org, &board, &w, None)).await?, "rewards": brings,
        "earns": earns.collect::<Vec<_>>(), "published": published.map(|p| p.data.public(p.at)),
    })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Mine {
    email: String,
    signature: String,
    period: String,
}

/// A signed-in customer's own place, asked by the organization's app with the signature of its server.
async fn mine(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, board)): One,
    Json(i): Json<Mine>,
) -> Res {
    allowed(&st, &h, &org).await?;
    let records = &st.records;
    let email = customer(records, &org, &i.email, &i.signature).await?;
    plan(records, &org).await?.board(&board).ok_or_else(gone)?;
    let w = window(records, &org, &i.period, now_ms()).await?;
    let found = read(records, steps(&org, &board, &w, Some(&email))).await?;
    let Some(me) = found.first() else {
        return Ok(Json(
            json!({ "points": 0, "rank": null, "period": w.period, "key": w.key }),
        ));
    };
    let get = |k: &str| me.get_i64(k).unwrap_or(0);
    let (points, reached) = (get("points"), get("reached"));
    let mut ahead = steps(&org, &board, &w, None);
    ahead.push(doc! { "$match": { "$or": [
        { "points": { "$gt": points } }, { "points": points, "reached": { "$lt": reached } },
        { "points": points, "reached": reached, "_id": { "$lt": &email } },
    ] } });
    let rank = how_many(records, ahead).await? + 1;
    Ok(Json(
        json!({ "points": points, "rank": rank, "period": w.period, "key": w.key }),
    ))
}
