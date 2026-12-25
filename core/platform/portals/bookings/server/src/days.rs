//! One day of the calendar: the free times of a service, closing some of them for visitors, and hours that differ only on
//! that day.
//!
//! A block closes a person, a room or a piece of equipment (or a service that needs none of them) for a while. It is like
//! a time outside the opening hours: visitors cannot book it, the team still can, and bookings that were made stay.

use crate::cx::{Cx, DAY, Read, bad, iso, new_id, now, taken, text};
use crate::hours::{self, COMMON, Special};
use crate::setup::Setup;
use crate::slots::{Crew, Offer, Plan};
use crate::staff::{Answer, Span, desk, hours_of};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const COLL: &str = "_blocks";
/// How many blocks an organization may have ahead.
const MOST: u64 = 5000;
/// The longest one, in days.
const LONGEST: i64 = 62;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/bookings/{path}");
    Router::new()
        .route(&at("calendar/day"), get(day_page))
        .route(&at("blocks"), post(new_block))
        .route(&at("blocks/{id}/remove"), post(no_block))
        .route(&at("hours/{owner}/days/{day}"), put(save_day))
}

/// Blocks to come, from and until when, by what they close.
pub type Blocks = HashMap<String, Vec<(i64, i64)>>;

fn time(row: &Document, key: &str) -> i64 {
    row.get_datetime(key).map_or(0, |d| d.timestamp_millis())
}

async fn rows(cx: Cx<'_>, matching: Document) -> ApiResult<Vec<Document>> {
    let mut filter = doc! { "orgId": cx.org };
    filter.extend(matching);
    let found = cx.coll(COLL).find(filter).sort(doc! { "from": 1 }).await?;
    Ok(found.try_collect().await?)
}

/// Everything that is closed from now on.
pub async fn blocks(cx: Cx<'_>) -> ApiResult<Blocks> {
    let mut out = Blocks::new();
    for row in rows(cx, doc! { "until": { "$gt": DateTime::now() } }).await? {
        let thing = row.get_str("thing").unwrap_or_default().to_owned();
        let part = (time(&row, "from"), time(&row, "until"));
        out.entry(thing).or_default().push(part);
    }
    Ok(out)
}

/// The blocks between two moments as the calendar shows them, of everything or of one person, room or place.
pub async fn shown(cx: Cx<'_>, from: i64, until: i64, s: &Span) -> ApiResult<Vec<Value>> {
    let at = DateTime::from_millis;
    let mut of = doc! { "from": { "$lt": at(until) }, "until": { "$gt": at(from) } };
    for (key, id) in [("thing", &s.resource), ("place", &s.place)] {
        if !id.is_empty() {
            of.insert(key, id);
        }
    }
    let one = |row: &Document| {
        let t = |key: &str| row.get_str(key).unwrap_or_default();
        json!({
            "id": t("_id"), "thing": t("thing"), "name": t("name"), "note": t("note"), "by": t("by"), "timeZone": t("timeZone"),
            "startsAt": iso(time(row, "from")), "endsAt": iso(time(row, "until")),
        })
    };
    Ok(rows(cx, of).await?.iter().map(one).collect())
}

/// The free times of a service between two days, only those that take `resource` when one is given.
async fn offers(
    cx: Cx<'_>,
    plan: &Plan<'_>,
    from: &str,
    until: &str,
    resource: &str,
) -> ApiResult<Vec<Offer>> {
    let mut all = plan.offers(cx, from, until, 1, resource).await?;
    all.retain(|o| resource.is_empty() || o.crew.iter().any(|id| id == resource));
    Ok(all)
}

/// The free times of each day that visitors may book already: the hours they start at.
pub async fn free(cx: Cx<'_>, setup: &Setup, s: &Span) -> ApiResult<Vec<Value>> {
    if s.service.is_empty() {
        return Ok(Vec::new());
    }
    let service = cx.get("services", &s.service).await?;
    let elsewhere = !s.place.is_empty() && service.v.s("place") != s.place;
    if elsewhere || !service.v.on("active") {
        return Ok(Vec::new());
    }
    let plan = Plan::new(setup, &service, Crew::of(cx, &service.id).await?);
    let from = plan.zone.day(now()).max(s.from.clone());
    let until = plan.zone.day(plan.window().1 - DAY).min(s.until.clone());
    let mut days: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut day = from.clone();
    while day <= until {
        days.insert(day.clone(), Vec::new());
        day = portal_engine::calendar::add_days(&day, 1);
    }
    for o in offers(cx, &plan, &from, &until, &s.resource).await? {
        let local = plan.zone.local(o.start);
        let of = days.entry(local[..10].to_owned()).or_default();
        of.push(local[11..].to_owned());
    }
    let one = |(day, times): (String, Vec<String>)| json!({ "day": day, "times": times });
    Ok(days.into_iter().map(one).collect())
}

/// Whose hours decide when `thing` can be booked at `place`, as [`Setup::open`] reads them.
fn deciders(setup: &Setup, thing: &str, place: &str) -> Vec<String> {
    let home = setup.resources.get(thing).map_or("", |r| r.v.s("place"));
    let home = if home.is_empty() { place } else { home };
    let has = |id: &str| setup.hours.contains_key(id);
    let some = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
    match (has(thing), has(home), has(place)) {
        (true, _, true) => some(&[thing, place]),
        (true, _, false) => some(&[thing]),
        (false, true, _) => some(&[home]),
        _ => some(&[COMMON]),
    }
}

/// Which day of which service.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Asked {
    /// Id of the service.
    pub service: String,
    /// The day, such as 2027-03-28.
    pub day: String,
    /// Only what this person or room (id) takes.
    pub resource: String,
}

/// A day of a service: its free times, what may be closed, what is closed, and whose hours count.
pub async fn day(cx: Cx<'_>, setup: &Setup, a: &Asked) -> ApiResult<Value> {
    if !is_date(&a.day) {
        return Err(bad("day", "Use a date like 2026-12-31."));
    }
    let service = cx.get("services", &a.service).await?;
    let plan = Plan::new(setup, &service, Crew::of(cx, &service.id).await?);
    let place = service.v.s("place");
    let mut things = plan.things();
    things.retain(|id| a.resource.is_empty() || *id == a.resource);
    let name = |id: &str| {
        let known = setup.resources.get(id).or_else(|| setup.places.get(id));
        known
            .map_or(service.v.s("name"), |r| r.v.s("name"))
            .to_owned()
    };
    let owners: BTreeSet<String> = things
        .iter()
        .flat_map(|id| deciders(setup, id, place))
        .collect();
    let hours = owners.iter().map(|owner| {
        let h = setup.hours_of(owner, "");
        let special = h.days.iter().find(|d| d.date == a.day);
        let spans = special.map_or_else(|| h.usual(&a.day), |d| d.spans.clone());
        let called = if owner == COMMON { "Everyone and everywhere".to_owned() } else { name(owner) };
        json!({ "owner": owner, "name": called, "spans": spans, "special": special.is_some(), "note": special.map(|d| &d.note) })
    });
    let hours: Vec<Value> = hours.collect();
    let slots = offers(cx, &plan, &a.day, &a.day, &a.resource).await?;
    let (from, until) = (plan.zone.at(&a.day, 0), plan.zone.at(&a.day, 1440));
    let mut closed = shown(cx, from, until, &Span::default()).await?;
    closed.retain(|b| things.iter().any(|id| b["thing"] == id.as_str()));
    Ok(json!({
        "day": a.day, "timeZone": plan.zone.name, "holiday": things.iter().all(|id| setup.closed(&a.day, place, id)),
        "slots": slots.iter().map(|o| json!({ "start": iso(o.start), "end": iso(o.end), "left": o.left })).collect::<Vec<_>>(),
        "things": things.iter().map(|id| json!({ "id": id, "name": name(id) })).collect::<Vec<_>>(), "hours": hours, "blocks": closed,
    }))
}

/// A time to close.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NewBlock {
    /// Id of the service whose people and rooms it is about.
    pub service: String,
    /// Which of them (ids); empty for all.
    pub things: Vec<String>,
    /// From when, as the clock shows it there: 2027-03-28T09:00.
    pub from: String,
    /// Until when, such as 2027-03-28T10:00.
    pub until: String,
    /// Why; only the team sees it.
    pub note: String,
}

/// Closes a time for visitors. What is closed for all of it already is left as it is.
pub async fn close(cx: Cx<'_>, setup: &Setup, b: &NewBlock) -> ApiResult<()> {
    let service = cx.get("services", &b.service).await?;
    let plan = Plan::new(setup, &service, Crew::of(cx, &service.id).await?);
    let all = plan.things();
    let things = if b.things.is_empty() { &all } else { &b.things };
    if !things.iter().all(|id| all.contains(id)) {
        return Err(bad("things", "Choose from what this service takes."));
    }
    let moment = |field: &str, t: &str| {
        let at = plan.zone.parse(t);
        at.ok_or_else(|| bad(field, "Use a date and time like 2027-03-28T18:30."))
    };
    let (from, until) = (moment("from", &b.from)?, moment("until", &b.until)?);
    if until <= from || until <= now() || until - from > LONGEST * DAY {
        return Err(bad(
            "until",
            format!("Use a time to come, after the first one and at most {LONGEST} days later."),
        ));
    }
    let note = text("note", &b.note, 200)?;
    let ahead = doc! { "orgId": cx.org, "until": { "$gt": DateTime::now() } };
    if cx.coll(COLL).count_documents(ahead).await? >= MOST {
        return Err(taken("There are too many closed times. Open some again."));
    }
    for id in things {
        if setup.shut(id).iter().any(|c| c.0 <= from && until <= c.1) {
            continue;
        }
        let name = setup.resources.get(id).unwrap_or(&service).v.s("name");
        let row = doc! {
            "_id": new_id(), "orgId": cx.org, "thing": id, "name": name, "place": service.v.s("place"), "timeZone": &plan.zone.name,
            "from": DateTime::from_millis(from), "until": DateTime::from_millis(until), "note": &note, "by": &cx.who.email,
        };
        cx.coll(COLL).insert_one(row).await?;
    }
    Ok(())
}

/// Opens a closed time again.
pub async fn open(cx: Cx<'_>, id: &str) -> ApiResult<()> {
    let one = doc! { "_id": id, "orgId": cx.org };
    match cx.coll(COLL).delete_one(one).await?.deleted_count {
        0 => Err(ApiError::not_found("This time is open already.")),
        _ => Ok(()),
    }
}

/// The hours of one day.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DayHours {
    /// The hours of that day; an empty list means closed, and leaving it out makes the day as usual again.
    pub spans: Option<Vec<hours::Span>>,
    #[serde(default)]
    pub note: String,
}

/// Changes the hours of one day for whoever has hours of its own (or `common`).
pub async fn change(cx: Cx<'_>, owner: &str, day: &str, new: DayHours) -> ApiResult<Value> {
    let setup = Setup::load(cx).await?;
    if owner != COMMON && !setup.hours.contains_key(owner) {
        return Err(bad(
            "spans",
            "It has no hours of its own. Change those of its place or of everyone, or close the time.",
        ));
    }
    let mut hours = setup.hours_of(owner, "");
    hours.days.retain(|d| d.date != day);
    if let Some(spans) = new.spans {
        hours.days.push(Special {
            date: day.to_owned(),
            spans,
            note: text("note", &new.note, 200)?,
        });
    }
    hours::keep(cx, owner, Some(hours)).await?;
    hours_of(cx, owner).await
}

async fn day_page(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(a): Query<Asked>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    day(cx, &Setup::load(cx).await?, &a).await.map(Json)
}

async fn new_block(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(b): Json<NewBlock>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    close(cx, &Setup::load(cx).await?, &b).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn no_block(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    open(d.cx(&st, &org), &id).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn save_day(
    State(st): State<AppState>,
    Path((org, owner, day)): Path<(String, String, String)>,
    h: HeaderMap,
    Json(new): Json<DayHours>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    change(d.cx(&st, &org), &owner, &day, new).await.map(Json)
}
