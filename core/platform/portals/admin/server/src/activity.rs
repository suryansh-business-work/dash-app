//! Who uses DashApp, by day. The super-admin tells once a day that someone was here (`superadmin.member.seen`: the day
//! only). From that come the members dashboard's active people and everyone's own year. The days are kept for 400 days
//! in `member_days`, apart from the records, and follow a person who changes their email.

use crate::people::{self, Caller};
use crate::routes::{self, str_of, today};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use portal_engine::values::{civil_from_days, days_from_civil, parse_date};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

pub const SEEN: &str = "superadmin.member.seen";
const DAYS: &str = "member_days";
const KEPT: Duration = Duration::from_secs(400 * 86_400);
const YEAR: i64 = 365;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/member-stats", get(stats_route))
        .route("/o/{org}/admin/members/{email}/activity", get(year_route))
}

fn days_seen(records: &Records) -> Collection<Document> {
    records.db.collection(DAYS)
}

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let ttl = IndexOptions::builder().expire_after(KEPT).build();
    days_seen(records)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "day": 1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "email": 1, "day": 1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(ttl)
                .build(),
        ])
        .await
        .map(|_| ())
}

fn number(day: &str) -> Option<i64> {
    parse_date(day).map(|(y, m, d)| days_from_civil(y, m, d))
}

/// Someone was here on this day. The same news again changes nothing.
pub async fn seen(records: &Records, data: &Value) -> ApiResult<()> {
    let text = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let (org, email, day) = (text("org"), text("email").to_lowercase(), text("day"));
    let Some(at) = number(day).filter(|_| !org.is_empty() && !email.is_empty()) else {
        return Ok(());
    };
    let set = doc! { "orgId": org, "email": &email, "day": day, "at": DateTime::from_millis(at * 86_400_000) };
    days_seen(records)
        .update_one(
            doc! { "_id": format!("{org}|{email}|{day}") },
            doc! { "$setOnInsert": set },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// The days of `from` belong to `to` now.
pub async fn rename(records: &Records, org: &str, from: &str, to: &str) -> ApiResult<()> {
    let days = days_seen(records);
    for day in days
        .distinct("day", doc! { "orgId": org, "email": from })
        .await?
    {
        seen(records, &json!({ "org": org, "email": to, "day": day })).await?;
    }
    days.delete_many(doc! { "orgId": org, "email": from })
        .await?;
    Ok(())
}

/// The rows between two days, both included; only of `people`, when they are given.
fn within(org: &str, (from, to): (&str, &str), people: Option<&[String]>) -> Document {
    let mut rows = doc! { "orgId": org, "day": { "$gte": from, "$lte": to } };
    if let Some(people) = people {
        rows.insert("email", doc! { "$in": people });
    }
    rows
}

/// How many different people were here between two days, both included.
async fn people_between(
    records: &Records,
    org: &str,
    days: (&str, &str),
    people: Option<&[String]>,
) -> ApiResult<usize> {
    let rows = within(org, days, people);
    Ok(days_seen(records).distinct("email", rows).await?.len())
}

async fn per_day(
    records: &Records,
    org: &str,
    days: (&str, &str),
    people: Option<&[String]>,
) -> ApiResult<HashMap<String, i64>> {
    let mut rows = days_seen(records)
        .aggregate([
            doc! { "$match": within(org, days, people) },
            doc! { "$group": { "_id": "$day", "n": { "$sum": 1_i64 } } },
        ])
        .await?;
    let mut out = HashMap::new();
    while rows.advance().await? {
        let row = rows.deserialize_current()?;
        out.insert(
            row.get_str("_id").unwrap_or_default().to_owned(),
            row.get_i64("n").unwrap_or_default(),
        );
    }
    Ok(out)
}

// ---- The dashboard ----

/// How many days fall on each day of a period, and how many in the one before it.
fn counted(days: &[String], keys: &[String], before: &str) -> (Vec<i64>, i64) {
    let mut by: BTreeMap<&str, i64> = keys.iter().map(|k| (k.as_str(), 0)).collect();
    let first = keys.first().map_or("", String::as_str);
    let mut earlier = 0;
    for day in days {
        if let Some(n) = by.get_mut(day.as_str()) {
            *n += 1;
        } else if (before..first).contains(&day.as_str()) {
            earlier += 1;
        }
    }
    (by.into_values().collect(), earlier)
}

/// The cities people gave, the largest first.
fn cities<'a>(profiles: impl Iterator<Item = &'a RecordView>) -> Vec<(String, i64)> {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for p in profiles {
        let city = str_of(&p.values, "city");
        if !city.is_empty() {
            *counts.entry(city.to_owned()).or_default() += 1;
        }
    }
    let mut rows: Vec<(String, i64)> = counts.into_iter().collect();
    rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    rows.truncate(50);
    rows
}

/// Where the cities are: the cities people gave, each with the place of the organization that is in it and has a
/// latitude and a longitude (the city of a location, or its name). A city with no such place has no point.
fn on_map(cities: &[(String, i64)], places: &[RecordView]) -> Vec<Value> {
    let point = |l: &RecordView| {
        let get = |k: &str| l.values.get(k).and_then(Value::as_f64);
        Some((get("latitude")?, get("longitude")?))
            .filter(|(a, o)| a.abs() <= 90.0 && o.abs() <= 180.0)
    };
    let at = |city: &str| {
        let same = |t: &str| t.trim().eq_ignore_ascii_case(city.trim());
        places
            .iter()
            .filter(|l| same(str_of(&l.values, "city")) || same(str_of(&l.values, "name")))
            .find_map(point)
    };
    cities
        .iter()
        .map(|(label, count)| {
            let (lat, lon) = at(label).unzip();
            json!({ "label": label, "count": count, "lat": lat, "lon": lon })
        })
        .collect()
}

/// What the live board shows of the days up to one.
pub struct Recent {
    pub members: i64,
    /// Different people in the seven days up to it.
    pub week: i64,
    /// The fourteen days up to it.
    pub days: Vec<(String, i64)>,
    pub cities: Vec<(String, i64)>,
}

/// The members who say they are in this city, in any letters.
pub async fn people_in(records: &Records, org: &str, city: &str) -> ApiResult<Vec<String>> {
    let city = city.trim().to_lowercase();
    let members = tenancy::members(&records.db, org).await?;
    let profiles = records.all(org, people::PROFILES, &Map::new()).await?;
    Ok(profiles
        .iter()
        .filter(|p| str_of(&p.values, "city").to_lowercase() == city)
        .map(|p| str_of(&p.values, "email").to_owned())
        .filter(|email| members.iter().any(|m| m.email == *email))
        .collect())
}

/// `only`: count nobody else.
pub async fn recent(
    records: &Records,
    org: &str,
    last: &str,
    only: Option<&[String]>,
) -> ApiResult<Recent> {
    let end = number(last).unwrap_or_default();
    let day = |back: i64| civil_from_days(end - back);
    let active = per_day(records, org, (&day(13), last), only).await?;
    let members = tenancy::members(&records.db, org).await?;
    let members: Vec<&str> = members
        .iter()
        .map(|m| m.email.as_str())
        .filter(|email| only.is_none_or(|o| o.iter().any(|e| e == email)))
        .collect();
    let profiles = records.all(org, people::PROFILES, &Map::new()).await?;
    let here = profiles
        .iter()
        .filter(|p| members.contains(&str_of(&p.values, "email")));
    let mut cities = cities(here);
    cities.truncate(10);
    let days = (0..14).rev().map(day);
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    Ok(Recent {
        members: count(members.len()),
        week: count(people_between(records, org, (&day(6), last), only).await?),
        days: days
            .map(|d| {
                let n = active.get(&d).copied().unwrap_or_default();
                (d, n)
            })
            .collect(),
        cities,
    })
}

/// The last `days` (7 to 365, 30 when left out) and as many before them: who joined, left and was active, the cities
/// people gave, and the targets of the app settings. For owners and admins.
pub async fn stats(
    records: &Records,
    org: &str,
    who: &Caller,
    days: Option<i64>,
) -> ApiResult<Value> {
    who.must_manage()?;
    who.must_see_all()?;
    let days = days.unwrap_or(30).clamp(7, YEAR);
    let to = today();
    let end = number(&to).unwrap_or_default();
    let start = end - days + 1;
    let keys: Vec<String> = (start..=end).map(civil_from_days).collect();
    let (from, before) = (civil_from_days(start), civil_from_days(start - days));

    let members = tenancy::members(&records.db, org).await?;
    let profiles = records.all(org, people::PROFILES, &Map::new()).await?;
    let current = |p: &&RecordView| {
        let email = str_of(&p.values, "email");
        members.iter().any(|m| m.email == email)
    };
    let joined: Vec<String> = profiles
        .iter()
        .map(|p| str_of(&p.values, "joinedOn").to_owned())
        .filter(|day| !day.is_empty())
        .collect();
    let undated = members.len()
        - profiles
            .iter()
            .filter(current)
            .filter(|p| !str_of(&p.values, "joinedOn").is_empty())
            .count();
    let mut left = Vec::new();
    for action in ["remove", "suspend"] {
        let matching = Map::from_iter([
            ("action".to_owned(), json!(action)),
            ("step".to_owned(), json!("done")),
        ]);
        let gone = records.all(org, people::HISTORY, &matching).await?;
        left.extend(
            gone.iter()
                .map(|h| h.created_at.chars().take(10).collect::<String>()),
        );
    }
    let cities = cities(profiles.iter().filter(current));
    let places = records
        .all(org, crate::locations::MODULE, &Map::new())
        .await?;
    let active = per_day(records, org, (&from, &to), None).await?;
    let (joined, joined_before) = counted(&joined, &keys, &before);
    let (left, left_before) = counted(&left, &keys, &before);
    let yesterday = civil_from_days(start - 1);
    let settings = routes::settings_record(records, org, "app-settings", "key", "default").await?;
    let target = |k: &str| settings.as_ref().and_then(|s| s.values.get(k)).cloned();
    Ok(json!({
        "from": from, "to": to, "days": keys,
        "members": members.len(), "undated": undated,
        "joined": joined.iter().sum::<i64>(), "left": left.iter().sum::<i64>(),
        "active": people_between(records, org, (&from, &to), None).await?,
        "activeToday": active.get(&to).copied().unwrap_or_default(),
        "previous": {
            "joined": joined_before, "left": left_before,
            "active": people_between(records, org, (&before, &yesterday), None).await?,
        },
        "trend": {
            "joined": joined, "left": left,
            "active": keys.iter().map(|d| active.get(d).copied().unwrap_or_default()).collect::<Vec<_>>(),
        },
        "cities": cities.iter().map(|(label, count)| json!({ "label": label, "count": count })).collect::<Vec<_>>(),
        "map": on_map(&cities, &places),
        "targets": { "members": target("targetMembers"), "active": target("targetActive") },
    }))
}

#[derive(Deserialize)]
struct StatsQuery {
    days: Option<i64>,
}

async fn stats_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<StatsQuery>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(stats(&state.records, &org, &who, q.days).await?))
}

// ---- One person's year ----

/// The days of the last year someone was here. People see their own; owners and admins everyone's.
pub async fn year(records: &Records, org: &str, who: &Caller, email: &str) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    if email != who.email && !who.rank.manages() {
        return Err(ApiError::not_found(
            "This person is not in the organization.",
        ));
    }
    who.must_see(records, org, &email).await?;
    let to = today();
    let from = civil_from_days(number(&to).unwrap_or_default() - YEAR + 1);
    let matching = doc! { "orgId": org, "email": &email, "day": { "$gte": &from, "$lte": &to } };
    let mut days: Vec<String> = days_seen(records)
        .distinct("day", matching)
        .await?
        .iter()
        .filter_map(|d| d.as_str().map(str::to_owned))
        .collect();
    days.sort();
    Ok(json!({ "from": from, "to": to, "days": days }))
}

async fn year_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(year(&state.records, &org, &who, &email).await?))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn counts_a_period_and_the_one_before() {
        let keys: Vec<String> = ["2026-12-03", "2026-12-04"].map(str::to_owned).into();
        let days: Vec<String> = [
            "2026-12-04",
            "2026-12-04",
            "2026-12-02",
            "2026-12-01",
            "2026-11-30",
            "2026-12-05",
        ]
        .map(str::to_owned)
        .into();
        assert_eq!(counted(&days, &keys, "2026-12-01"), (vec![0, 2], 2));
    }
}
