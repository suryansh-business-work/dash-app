//! The live board: how many people use DashApp right now. Every portal tells twice a minute who was there
//! (`<portal>.presence.snapshot`); this keeps who was where in which half hour, for two days, and shows only counts. Owners
//! and admins also look at one city or at an earlier day ([`look`]); the days go back further than the half hours.

use crate::activity;
use crate::people::Caller;
use crate::routes::one;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::aggregate::valid_tz;
use portal_engine::boards::{Board, BoardCtx};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::presence;
use portal_engine::records::Records;
use portal_engine::tenancy;
use portal_engine::values::{civil_from_days, days_from_civil, parse_date};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

const PRESENCE: &str = "presence";
/// Seen in the last five minutes: here now.
const NOW_MS: i64 = 5 * 60_000;
const SLOT_MS: i64 = 30 * 60_000;
const HOUR_MS: i64 = 3_600_000;
const KEPT: Duration = Duration::from_secs(50 * 3600);
/// How many days back the days of people are kept (`activity`).
const DAYS_BACK: i64 = 399;

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/admin/live-figures", get(look_route))
}

pub fn bindings() -> Vec<String> {
    vec![format!("*{}", presence::SUFFIX)]
}

pub fn board() -> Board {
    Board::new("live", "Live board", |ctx| async move {
        figures(&ctx, None).await
    })
    .every(15)
}

fn rows(records: &Records) -> Collection<Document> {
    records.db.collection(PRESENCE)
}

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let ttl = IndexOptions::builder().expire_after(KEPT).build();
    let recent = IndexModel::builder().keys(doc! { "orgId": 1, "at": 1 });
    let old = IndexModel::builder().keys(doc! { "at": 1 }).options(ttl);
    rows(records)
        .create_indexes([recent.build(), old.build()])
        .await
        .map(|_| ())
}

/// The people a portal saw. Only members count: the platform team looks in as well.
pub async fn seen(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let portal = ev.source.as_str();
    let org = ev.org_id.as_str();
    let at = DateTime::parse_rfc3339_str(&ev.occurred_at)
        .unwrap_or_else(|_| DateTime::now())
        .min(DateTime::now());
    let slot = at.timestamp_millis().div_euclid(SLOT_MS) * SLOT_MS;
    let rows = rows(records);
    let members = tenancy::members(&records.db, org).await?;
    let told = ev.data["people"].as_array().cloned().unwrap_or_default();
    for m in members {
        if !told.iter().any(|p| p.as_str() == Some(m.email.as_str())) {
            continue;
        }
        let id = format!("{org}|{portal}|{}|{slot}", m.email);
        let new = doc! { "orgId": org, "portal": portal, "email": &m.email, "slot": DateTime::from_millis(slot) };
        // An older word that comes late does not make anyone leave.
        let set = doc! { "$setOnInsert": new, "$max": { "at": at } };
        let put = rows.update_one(doc! { "_id": id }, set);
        put.upsert(true).await?;
    }
    Ok(())
}

/// Who of the organization any portal saw in the last five minutes (team chat shows them as here).
pub async fn here_now(
    records: &Records,
    org: &str,
) -> ApiResult<std::collections::HashSet<String>> {
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - NOW_MS);
    let found = rows(records)
        .distinct("email", doc! { "orgId": org, "at": { "$gte": since } })
        .await?;
    Ok(found
        .iter()
        .filter_map(|e| e.as_str().map(str::to_owned))
        .collect())
}

/// Different people per value of `key` (an expression), among the rows that match.
async fn people_by(
    records: &Records,
    matching: Document,
    key: impl Into<mongodb::bson::Bson>,
) -> ApiResult<HashMap<String, i64>> {
    let steps = [
        doc! { "$match": matching },
        doc! { "$group": { "_id": key.into(), "who": { "$addToSet": "$email" } } },
        doc! { "$project": { "n": { "$toLong": { "$size": "$who" } } } },
    ];
    let mut found = rows(records).aggregate(steps).await?;
    let mut out = HashMap::new();
    while found.advance().await? {
        let row = found.deserialize_current()?;
        let key = row.get_str("_id").unwrap_or_default().to_owned();
        out.insert(key, row.get_i64("n").unwrap_or_default());
    }
    Ok(out)
}

fn chart(id: &str, title: &str, about: &str, kind: &str, rows: Vec<(String, i64)>) -> Value {
    let (labels, data): (Vec<String>, Vec<i64>) = rows.into_iter().unzip();
    json!({ "id": id, "title": title, "description": about, "type": kind,
        "axis": if id == "days" { "date" } else { "category" }, "labels": labels,
        "series": [{ "key": "people", "label": "People", "data": data }], "format": "number" })
}

fn kpi(id: &str, label: &str, value: i64, hint: &str) -> Value {
    json!({ "id": id, "label": label, "value": value, "format": "number", "hint": hint })
}

/// The portals by name, the fullest first.
fn named(portals: HashMap<String, i64>) -> Vec<(String, i64)> {
    let name = |id: String| catalog().app(&id).map_or(id, |a| a.name.clone());
    let mut rows: Vec<(String, i64)> = portals.into_iter().map(|(id, n)| (name(id), n)).collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    rows
}

/// The rows of `org`, only of `people` when they are given.
fn of(org: &str, people: Option<&[String]>) -> Document {
    match people {
        Some(people) => doc! { "orgId": org, "email": { "$in": people } },
        None => doc! { "orgId": org },
    }
}

async fn figures(ctx: &BoardCtx, only: Option<&[String]>) -> ApiResult<Value> {
    let (records, org) = (&ctx.records, ctx.org.as_str());
    let now = DateTime::now().timestamp_millis();
    let since = |ms: i64| {
        let mut rows = of(org, only);
        rows.insert("at", doc! { "$gte": DateTime::from_millis(now - ms) });
        rows
    };
    let part = |format: &str, date: &str| doc! { "$dateToString": { "date": date, "format": format, "timezone": &ctx.tz } };

    let on_now = people_by(records, since(NOW_MS), "all").await?;
    let on_now = on_now.get("all").copied().unwrap_or_default();
    let here = people_by(records, since(NOW_MS), "$portal").await?;
    let hours = people_by(
        records,
        since(24 * HOUR_MS),
        part("%Y-%m-%d %H:00", "$slot"),
    )
    .await?;
    let days = people_by(records, since(48 * HOUR_MS), part("%Y-%m-%d", "$slot")).await?;

    // The last 24 hours as the clock of who looks shows them.
    let clock = (0..24)
        .rev()
        .map(|back| DateTime::from_millis(now - back * HOUR_MS));
    let mut by_hour = Vec::new();
    for hour in names(records, clock.collect(), part("%Y-%m-%d %H:00", "$$at")).await? {
        let people = hours.get(&hour).copied().unwrap_or_default();
        by_hour.push((hour, people));
    }
    let today = |hour: &str| hour.starts_with(&ctx.today);
    let of_today = by_hour.iter().filter(|(h, _)| today(h));
    let busiest = of_today.map(|(_, n)| *n).max().unwrap_or_default();
    let by_hour = by_hour
        .into_iter()
        .map(|(h, n)| (h.get(11..).unwrap_or_default().to_owned(), n))
        .collect();

    let portals = named(here);
    let past = activity::recent(records, org, &ctx.today, only).await?;
    Ok(json!({
        "kpis": [
            kpi("now", "On now", on_now, "Used a portal in the last 5 minutes"),
            kpi("today", "Here today", days.get(&ctx.today).copied().unwrap_or_default(), "Different people since midnight"),
            kpi("busiest", "Busiest hour", busiest, "The most people in one hour today"),
            kpi("week", "Last 7 days", past.week, "Different people"),
            kpi("members", "Members", past.members, "Everyone in the organization"),
        ],
        "charts": [
            chart("hours", "Last 24 hours", "Different people in each hour.", "line", by_hour),
            chart("portals", "On now, by portal", "Someone in two portals counts in both.", "bar", portals),
            chart("days", "Last 14 days", "Different people on each day.", "line", past.days),
            chart("cities", "Members by city", "Where people say they are, the ten largest.", "bar", past.cities),
        ],
    }))
}

/// An earlier day: who was here, and for the last two days also in which hour and portal.
async fn day_figures(ctx: &BoardCtx, day: &str, only: Option<&[String]>) -> ApiResult<Value> {
    let (records, org) = (&ctx.records, ctx.org.as_str());
    let past = activity::recent(records, org, day, only).await?;
    let here = past.days.last().map_or(0, |(_, n)| *n);
    let mut kpis = vec![
        kpi("day", "Here that day", here, "Different people"),
        kpi("week", "7 days up to it", past.week, "Different people"),
        kpi(
            "members",
            "Members",
            past.members,
            "Everyone who is in today",
        ),
    ];
    let mut charts = vec![chart(
        "days",
        "14 days up to it",
        "Different people on each day.",
        "line",
        past.days,
    )];
    // The rows of yesterday are all still there, those of the day before no more.
    if number(&ctx.today) - number(day) <= 1 {
        let part = |format: &str| doc! { "$dateToString": { "date": "$slot", "format": format, "timezone": &ctx.tz } };
        let mut that_day = of(org, only);
        that_day.insert("$expr", doc! { "$eq": [part("%Y-%m-%d"), day] });
        let hours = people_by(records, that_day.clone(), part("%H:00")).await?;
        let by_hour: Vec<(String, i64)> = (0..24)
            .map(|h| format!("{h:02}:00"))
            .map(|h| {
                let n = hours.get(&h).copied().unwrap_or_default();
                (h, n)
            })
            .collect();
        let busiest = by_hour.iter().map(|(_, n)| *n).max().unwrap_or_default();
        kpis.insert(
            1,
            kpi(
                "busiest",
                "Busiest hour",
                busiest,
                "The most people in one hour",
            ),
        );
        let portals = named(people_by(records, that_day, "$portal").await?);
        charts.insert(
            0,
            chart(
                "hours",
                "Hour by hour",
                "Different people in each hour.",
                "line",
                by_hour,
            ),
        );
        charts.insert(
            1,
            chart(
                "portals",
                "By portal",
                "Someone in two portals counts in both.",
                "bar",
                portals,
            ),
        );
    }
    Ok(json!({ "kpis": kpis, "charts": charts }))
}

fn number(day: &str) -> i64 {
    parse_date(day).map_or(0, |(y, m, d)| days_from_civil(y, m, d))
}

/// What to look at: one city, an earlier day, or both. Empty: everyone, now.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Look {
    pub city: String,
    /// `2026-12-19`.
    pub date: String,
    /// The time zone of who looks.
    pub tz: String,
}

/// The live board for one city or an earlier day. For owners and admins.
pub async fn look(records: &Records, org: &str, who: &Caller, at: &Look) -> ApiResult<Value> {
    who.must_manage()?;
    let tz = if at.tz.is_empty() { "UTC" } else { &at.tz };
    if !valid_tz(tz) {
        return Err(ApiError::bad_request("Unknown time zone."));
    }
    let day = doc! { "$dateToString": { "date": "$$at", "format": "%Y-%m-%d", "timezone": tz } };
    let today = names(records, vec![DateTime::now()], day).await?.concat();
    let date = at.date.trim();
    if !date.is_empty() {
        let back = number(&today) - number(date);
        if parse_date(date).is_none() || !(0..=DAYS_BACK).contains(&back) {
            let first = civil_from_days(number(&today) - DAYS_BACK);
            return Err(one("date", &format!("Choose a day from {first} to today.")));
        }
    }
    let city = at.city.trim();
    match (&who.place, city) {
        (None, _) => {}
        (Some(_), "") => who.must_see_all()?,
        (Some(place), city) if !place.has_city(city) => {
            return Err(ApiError::forbidden(
                "You can only look at the cities of your own places.",
            ));
        }
        _ => {}
    }
    let only = match city {
        "" => None,
        city => Some(activity::people_in(records, org, city).await?),
    };
    let ctx = BoardCtx {
        records: records.clone(),
        org: org.to_owned(),
        tz: tz.to_owned(),
        today,
    };
    if date.is_empty() || date == ctx.today {
        figures(&ctx, only.as_deref()).await
    } else {
        day_figures(&ctx, date, only.as_deref()).await
    }
}

async fn look_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(at): Query<Look>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(look(&state.records, &org, &who, &at).await?))
}

/// What the database calls these moments, so labels and groups agree in every time zone.
async fn names(records: &Records, all: Vec<DateTime>, name: Document) -> ApiResult<Vec<String>> {
    let steps = [
        doc! { "$documents": [{ "all": all }] },
        doc! { "$project": { "all": { "$map": { "input": "$all", "as": "at", "in": name } } } },
    ];
    let mut found = records.db.aggregate(steps).await?;
    if !found.advance().await? {
        return Ok(Vec::new());
    }
    let row = found.deserialize_current()?;
    let names = row
        .get_array("all")
        .map_err(|e| ApiError::internal(&e))?
        .iter();
    Ok(names
        .filter_map(|n| n.as_str().map(str::to_owned))
        .collect())
}
