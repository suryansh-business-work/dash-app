//! Team training, for owners and admins: how far each colleague is with the videos meant for them, and how much they
//! really watched. A finished video says little when somebody jumped to its end, so the time that was played is kept
//! next to the progress (`_learning_watched`): one row for a person, a video and a day, in seconds.

use crate::audience::{Who, staff_sees};
use crate::playlists::in_order;
use crate::progress::{self, Progress};
use crate::routes::{person, settings};
use crate::rules::{self, day_at, iso, now_ms, number, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::staff::PEOPLE;
use portal_engine::tenancy::MEMBERS;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const WATCHED: &str = "_learning_watched";
/// The page saves every few seconds while a video plays. A longer pause between two saves was no watching.
const LONGEST_STEP: i64 = 60;
/// Colleagues in one report.
const MOST: i64 = 1000;

fn rows(records: &Records) -> Collection<Document> {
    records.db.collection(WATCHED)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "who": 1 })
        .build();
    let made = rows(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// Seconds played between two saves: how far the video moved on, but never more than the time that went by. So a jump
/// to the end counts for nothing much.
fn played(before: Option<&Progress>, now: &Progress) -> i64 {
    let (from, gone) = before.map_or((0, LONGEST_STEP), |b| {
        (b.position_sec, (now.at - b.at) / 1000 + 1)
    });
    (now.position_sec - from).clamp(0, gone.clamp(0, LONGEST_STEP))
}

/// A learning that is deleted takes the time that was watched of it along.
pub async fn forget(records: &Records, org: &str, learning: &str) -> ApiResult<()> {
    rows(records)
        .delete_many(doc! { "orgId": org, "learning": learning })
        .await?;
    Ok(())
}

/// Adds what was played since the last save to the day.
pub async fn keep(
    records: &Records,
    org: &str,
    who: &str,
    learning: &str,
    (before, now): (Option<&Progress>, &Progress),
    offset: i64,
) -> ApiResult<()> {
    let seconds = played(before, now);
    if seconds == 0 {
        return Ok(());
    }
    let day = day_at(now.at, offset);
    rows(records)
        .update_one(
            doc! { "_id": format!("{org}|{who}|{learning}|{day}") },
            doc! {
                "$inc": { "seconds": seconds },
                "$set": { "orgId": org, "who": who, "learning": learning, "day": day },
            },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// What one person watched: seconds by day, and by learning.
#[derive(Default)]
struct Time {
    days: BTreeMap<String, i64>,
    learnings: HashMap<String, i64>,
}

async fn time_of(records: &Records, filter: Document) -> ApiResult<HashMap<String, Time>> {
    let all: Vec<Document> = rows(records).find(filter).await?.try_collect().await?;
    let mut out: HashMap<String, Time> = HashMap::new();
    for r in &all {
        let word = |key: &str| r.get_str(key).unwrap_or_default().to_owned();
        let seconds = r
            .get_i64("seconds")
            .or_else(|_| r.get_i32("seconds").map(i64::from))
            .unwrap_or_default();
        let time = out.entry(word("who")).or_default();
        *time.days.entry(word("day")).or_default() += seconds;
        *time.learnings.entry(word("learning")).or_default() += seconds;
    }
    Ok(out)
}

/// Days in a row with some watching, up to today or yesterday.
fn streak(days: &BTreeSet<&str>, today: &str) -> usize {
    let start = i64::from(!days.contains(today));
    (start..)
        .take_while(|n| days.contains(add_days(today, -n).as_str()))
        .count()
}

struct Member {
    who: Who,
    name: String,
}

/// The people of the organization, or the one asked for, by name.
async fn members(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Member>> {
    let mut filter = doc! { "org": org };
    if !email.is_empty() {
        filter.insert("email", email.to_lowercase());
    }
    let found: Vec<Document> = records
        .db
        .collection::<Document>(MEMBERS)
        .find(filter)
        .limit(MOST)
        .await?
        .try_collect()
        .await?;
    let emails: Vec<&str> = found
        .iter()
        .filter_map(|m| m.get_str("email").ok())
        .collect();
    let people: Vec<Document> = records
        .db
        .collection::<Document>(PEOPLE)
        .find(doc! { "_id": { "$in": &emails } })
        .await?
        .try_collect()
        .await?;
    let names: HashMap<&str, &str> = people
        .iter()
        .filter_map(|p| Some((p.get_str("_id").ok()?, p.get_str("name").ok()?)))
        .filter(|(_, name)| !name.trim().is_empty())
        .collect();
    let mut all: Vec<Member> = found
        .iter()
        .filter_map(|m| {
            let email = m.get_str("email").ok()?;
            let role = m.get_str("role").unwrap_or("member").to_owned();
            let portals = m.get_array("portals").ok().into_iter().flatten();
            Some(Member {
                name: (*names.get(email).unwrap_or(&email)).to_owned(),
                who: Who {
                    email: email.to_lowercase(),
                    manager: role != "member",
                    portals: portals
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect(),
                    role,
                },
            })
        })
        .collect();
    all.sort_by_key(|m| (m.name.to_lowercase(), m.who.email.clone()));
    Ok(all)
}

/// The published videos of `area` (all when empty), in the order of the library.
async fn videos(records: &Records, org: &str, area: &str) -> ApiResult<Vec<RecordView>> {
    let mut matching = Map::new();
    matching.insert("status".into(), json!("published"));
    if !area.is_empty() {
        matching.insert("area".into(), json!(area));
    }
    let mut all = records.all(org, "learnings", &matching).await?;
    in_order(&mut all);
    Ok(all)
}

fn length_of(l: &RecordView) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    number(&l.values, "durationSec").map_or(0, |n| n as i64)
}

fn share(part: usize, whole: usize) -> usize {
    (part * 100).checked_div(whole).unwrap_or(0)
}

/// What a report covers: `YYYY-MM-DD` days (the last 30 without them) and one area of the library, or all.
#[derive(Default)]
pub struct Ask<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub area: &'a str,
}

struct Period {
    from: String,
    to: String,
    today: String,
    days: Vec<String>,
}

async fn period(records: &Records, org: &str, ask: &Ask<'_>) -> ApiResult<Period> {
    let offset = settings(records, org).await?.utc_offset_minutes;
    let today = day_at(now_ms(), offset);
    let to = if ask.to.is_empty() { &today } else { ask.to };
    let from = if ask.from.is_empty() {
        add_days(to, -29)
    } else {
        ask.from.to_owned()
    };
    let days = rules::window(&from, to).map_err(ApiError::bad_request)?;
    Ok(Period {
        from,
        to: to.to_owned(),
        today,
        days,
    })
}

/// One colleague's line: how many of the videos meant for them they finished, and what they watched in the period.
fn line(
    m: &Member,
    videos: &[RecordView],
    kept: &HashMap<String, Progress>,
    time: Option<&Time>,
    p: &Period,
) -> Value {
    let theirs: Vec<&RecordView> = videos
        .iter()
        .filter(|l| staff_sees(&l.values, &m.who))
        .collect();
    let of = |l: &&&RecordView| kept.get(&l.id);
    let done = theirs
        .iter()
        .filter(|l| of(l).is_some_and(|k| k.done))
        .count();
    let started = theirs
        .iter()
        .filter(|l| of(l).is_some_and(Progress::started))
        .count();
    let last = kept.values().map(|k| k.at).max();
    let empty = BTreeMap::new();
    let days = time.map_or(&empty, |t| &t.days);
    let within: Vec<i64> = days
        .range(p.from.clone()..=p.to.clone())
        .map(|(_, s)| *s)
        .collect();
    let active: BTreeSet<&str> = days.keys().map(String::as_str).collect();
    json!({
        "email": m.who.email, "name": m.name, "role": m.who.role, "videos": theirs.len(), "done": done,
        "started": started, "percent": share(done, theirs.len()), "minutes": within.iter().sum::<i64>() / 60,
        "activeDays": within.len(), "streak": streak(&active, &p.today), "lastAt": last.map(iso),
    })
}

/// Every colleague with how far they are.
pub async fn report(records: &Records, org: &str, ask: &Ask<'_>) -> ApiResult<Value> {
    let p = period(records, org, ask).await?;
    let videos = videos(records, org, ask.area).await?;
    // A year back is enough for the days in a row.
    let since = add_days(&p.today, -366).min(p.from.clone());
    let recent = doc! { "orgId": org, "day": { "$gte": since } };
    let time = time_of(records, recent).await?;
    let mut kept = progress::of_everyone(records, org).await?;
    let mut people = Vec::new();
    for m in members(records, org, "").await? {
        let mine = kept.remove(&m.who.email).unwrap_or_default();
        people.push(line(&m, &videos, &mine, time.get(&m.who.email), &p));
    }
    let areas: Vec<Value> = records
        .choices(org, "learnings", "area")
        .into_iter()
        .map(|(value, label)| json!({ "value": value, "label": label }))
        .collect();
    Ok(
        json!({ "from": p.from, "to": p.to, "videos": videos.len(), "areas": areas, "people": people }),
    )
}

/// One colleague: their line, each video meant for them, and the minutes of each day of the period.
pub async fn one(records: &Records, org: &str, email: &str, ask: &Ask<'_>) -> ApiResult<Value> {
    let p = period(records, org, ask).await?;
    let found = members(records, org, email).await?;
    let m = found
        .first()
        .filter(|_| !email.is_empty())
        .ok_or_else(|| ApiError::not_found("This person is not in your organization any more."))?;
    let videos = videos(records, org, ask.area).await?;
    let kept = progress::of_person(records, org, &m.who.email).await?;
    let mut time = time_of(records, doc! { "orgId": org, "who": &m.who.email }).await?;
    let time = time.remove(&m.who.email).unwrap_or_default();
    let rows: Vec<Value> = videos
        .iter()
        .filter(|l| staff_sees(&l.values, &m.who))
        .map(|l| {
            let length = length_of(l);
            let mine = kept.get(&l.id);
            let done = mine.is_some_and(|k| k.done);
            let seconds = time.learnings.get(&l.id).copied().unwrap_or(0);
            // Without a length, or for a video watched before the time was kept, nobody can tell how much was played.
            let coverage = (length > 0 && seconds > 0).then(|| (seconds * 100 / length).min(100));
            json!({
                "id": l.id, "title": text(&l.values, "title"), "durationSec": length, "done": done,
                "percent": mine.map_or(0, |k| k.percent(length)), "played": coverage,
                "skipped": done && coverage.is_some_and(|c| c < 50), "lastAt": mine.map(|k| iso(k.at)),
            })
        })
        .collect();
    let daily: Vec<Value> = p
        .days
        .iter()
        .map(|d| json!({ "date": d, "minutes": time.days.get(d).copied().unwrap_or(0) / 60 }))
        .collect();
    Ok(json!({
        "from": p.from, "to": p.to, "person": line(m, &videos, &kept, Some(&time), &p), "videos": rows, "daily": daily,
    }))
}

type Q = Query<HashMap<String, String>>;

async fn managers(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<()> {
    let (_, manager) = person(state, headers, org).await?;
    if manager {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "Only owners and admins see how the team is doing.",
    ))
}

fn asked(q: &Q) -> Ask<'_> {
    let word = |key: &str| q.get(key).map_or("", |v| v.trim());
    Ask {
        from: word("from"),
        to: word("to"),
        area: word("area"),
    }
}

async fn report_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    q: Q,
) -> ApiResult<Json<Value>> {
    managers(&state, &headers, &org).await?;
    Ok(Json(report(&state.records, &org, &asked(&q)).await?))
}

async fn one_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    q: Q,
) -> ApiResult<Json<Value>> {
    managers(&state, &headers, &org).await?;
    Ok(Json(one(&state.records, &org, &email, &asked(&q)).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/support/team-training", get(report_route))
        .route("/o/{org}/support/team-training/{email}", get(one_route))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(position_sec: i64, at: i64) -> Progress {
        Progress {
            position_sec,
            done: false,
            at,
        }
    }

    #[test]
    fn a_jump_is_no_watching() {
        let start = at(10, 0);
        assert_eq!(played(Some(&start), &at(20, 10_000)), 10);
        assert_eq!(played(Some(&start), &at(900, 10_000)), 11);
        assert_eq!(played(Some(&start), &at(900, 86_400_000)), LONGEST_STEP);
        assert_eq!(played(Some(&start), &at(5, 10_000)), 0);
        assert_eq!(played(None, &at(12, 0)), 12);
    }

    #[test]
    fn a_streak_ends_with_the_first_day_missed() {
        let days = BTreeSet::from(["2026-12-20", "2026-12-22", "2026-12-23"]);
        assert_eq!(streak(&days, "2026-12-23"), 2);
        assert_eq!(streak(&days, "2026-12-24"), 2);
        assert_eq!(streak(&days, "2026-12-25"), 0);
    }
}
