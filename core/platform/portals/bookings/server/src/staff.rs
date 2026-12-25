//! What the team does: the day at a glance, the calendar, bookings, events, the door, hours and settings. Members work
//! with bookings and events; money given back, prices the team changes by hand, calling an event off and the settings
//! are for owners and admins.

use crate::bookings::{self, Ask, Booking, By, Edit, MODULE, Money, Off, To};
use crate::cx::{Cx, DAY, Read, Rec, amount, bad, iso, ms_of, now};
use crate::events::{self, Plan};
use crate::hours::{self, COMMON, Hours};
use crate::series::{self, Rule};
use crate::setup::{Settings, Setup};
use crate::slots::{self, Crew};
use crate::visits::{self, Asked};
use crate::{
    asks, days, door, group, invites, lengths, meetings, outcome, public, ratings, stock, upi,
};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::calendar::{add_days, calendar_days};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::Actor;
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/bookings/{path}");
    Router::new()
        .route(&at("today"), get(today_page))
        .route(&at("calendar"), get(calendar_page))
        .route(&at("insights"), get(insights))
        .route(&at("settings"), get(settings).put(save_settings))
        .route(&at("hours/{owner}"), get(hours_page).put(save_hours))
        .route(&at("services/{id}/crew"), get(crew_page).put(save_crew))
        .route(&at("services/{id}/slots"), get(slots_page))
        .route(&at("services/{id}/lengths"), get(lengths_page))
        .route(&at("book"), post(book))
        .route(&at("quote"), post(quote))
        .route(&at("bookings/{id}"), get(one).put(edit))
        .route(&at("bookings/{id}/tickets"), get(tickets))
        .route(&at("bookings/{id}/{step}"), post(step))
        .route(&at("events"), post(new_event))
        .route(&at("events/{id}"), get(event_page).put(edit_event))
        .route(&at("events/{id}/{step}"), post(event_step))
        .route(&at("series"), post(new_series))
        .route(&at("series/{id}"), get(series_page).put(edit_series))
        .route(&at("series/{id}/stop"), post(stop_series))
        .route(&at("waitlist/{id}/leave"), post(unwait))
        .route(&at("check-in"), post(check_in))
        .route(&at("check-in/find"), get(look_up))
        .route(&at("check-in/code"), post(send_code))
        .route(&at("check-in/enter"), post(code_in))
        .route(&at("meetings"), get(meeting_list))
        .route(&at("meetings/{id}"), get(meeting))
        .route(&at("meetings/{id}/actions/{index}"), post(meeting_tick))
        .route(
            &at("bookings/{id}/meetings"),
            get(booking_meetings).post(send_note_taker),
        )
        .merge(days::router())
        .merge(stock::router())
        .merge(group::router())
}

/// Who asks, and whether they run the organization.
pub struct Desk {
    who: Actor,
    boss: bool,
}

impl Desk {
    fn boss(&self, what: &str) -> ApiResult<()> {
        boss(self.boss, what)
    }
    pub fn cx<'a>(&'a self, st: &'a AppState, org: &'a str) -> Cx<'a> {
        Cx {
            r: &st.records,
            org,
            who: &self.who,
        }
    }
}

/// Lets in whoever works in the organization.
pub async fn desk(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Desk> {
    let (user, access) = st.org(h, org).await?;
    Ok(Desk {
        who: Actor::person(&user.email),
        boss: !limited(&user, &access),
    })
}

pub fn boss(is: bool, what: &str) -> ApiResult<()> {
    if is {
        Ok(())
    } else {
        Err(ApiError::forbidden(format!(
            "Only owners and admins can {what}."
        )))
    }
}

/// A booking for a list or calendar.
pub fn row(setup: &Setup, b: &Rec) -> Value {
    let v = &b.v;
    json!({
        "id": b.id, "number": v.s("number"), "kind": v.s("kind"), "what": v.s("what"), "ticketType": v.s("ticketType"), "name": v.s("name"), "guests": v.n("guests"),
        "startsAt": v.s("startsAt"), "endsAt": v.s("endsAt"), "timeZone": v.s("timeZone"), "status": v.s("status"),
        "attended": v.n("attended"), "payment": v.s("payment"), "resource": v.s("resource"),
        "with": setup.resources.get(v.s("resource")).map(|r| r.v.s("name")), "refundDue": amount(v.cents("refundDue")),
        "upiReference": v.s("upiReference"),
    })
}

/// The money of the bookings of an event that still count.
#[derive(Clone, Copy, Default)]
struct Sums {
    /// Paid and still here: what goes back if it is called off.
    held: i64,
    /// What they pay all together, now or later.
    worth: i64,
}

async fn sums_by_event(cx: Cx<'_>, list: &[Rec]) -> ApiResult<HashMap<String, Sums>> {
    let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
    let live = doc! { "values.event": { "$in": ids }, "values.status": { "$in": ["pending", "confirmed"] } };
    let mut sums: HashMap<String, Sums> = HashMap::new();
    for b in cx.find(MODULE, live, doc! {}).await? {
        let of = sums.entry(b.v.s("event").to_owned()).or_default();
        of.held += b.v.cents("paid") - b.v.cents("refunded");
        of.worth += b.v.cents("price");
    }
    Ok(sums)
}

/// An event with too few people: how many are missing, how much money would go back, and how much of its costs the
/// bookings do not pay for.
fn at_risk(mut card: Value, e: &Rec, sums: &HashMap<String, Sums>) -> Value {
    let of = sums.get(&e.id).copied().unwrap_or_default();
    let cost = e.v.cents("cost");
    card["missing"] = json!((e.v.n("minGuests") - e.v.n("booked")).max(0));
    card["held"] = amount(of.held);
    card["cost"] = amount(cost);
    card["shortfall"] = amount((cost - of.worth).max(0));
    card
}

/// The day: who comes, what waits for somebody, which events need people, and how full everyone is.
pub async fn today(cx: Cx<'_>, setup: &Setup) -> ApiResult<Value> {
    let zone = &setup.zone;
    let day = zone.day(now());
    let (from, until) = (zone.at(&day, 0), zone.at(&add_days(&day, 1), 0));
    let by_start = || doc! { "values.startsAt": 1 };
    let here = doc! { "values.startsAt": { "$gte": iso(from), "$lt": iso(until) }, "values.status": { "$nin": ["cancelled", "draft"] } };
    let visits = cx.find(MODULE, here.clone(), by_start()).await?;
    let events = cx.find(events::MODULE, here, by_start()).await?;
    let pending = cx
        .find(MODULE, doc! { "values.status": "pending" }, by_start())
        .await?;
    let refunds = cx
        .find(
            MODULE,
            doc! { "values.refundDue": { "$gt": 0 } },
            by_start(),
        )
        .await?;
    let claims = doc! { "values.upiReference": { "$type": "string" } };
    let claims = cx.find(MODULE, claims, by_start()).await?;
    let soon = doc! {
        "values.status": "published", "values.minGuests": { "$gt": 0 }, "values.startsAt": { "$gt": iso(now()), "$lt": iso(now() + 14 * DAY) },
        "$expr": { "$lt": ["$values.booked", "$values.minGuests"] },
    };
    let risk = cx.find(events::MODULE, soon, by_start()).await?;
    let sums = sums_by_event(cx, &risk).await?;
    let week = slots::load(cx, setup, &day, &add_days(&day, 6)).await?;
    let since = |days: i64| doc! { "values.startsAt": { "$gte": iso(from - days * DAY), "$lt": iso(until - DAY) }, "values.status": { "$in": ["confirmed", "completed"] } };
    let last = cx.find(MODULE, since(7), doc! {}).await?;
    let before = cx.find(MODULE, since(14), doc! {}).await?.len() - last.len();
    let rows =
        |list: &[Rec]| -> Vec<Value> { list.iter().take(100).map(|b| row(setup, b)).collect() };
    let event = |e: &Rec| {
        let v = &e.v;
        json!({
            "id": e.id, "title": v.s("title"), "startsAt": v.s("startsAt"), "endsAt": v.s("endsAt"), "timeZone": v.s("timeZone"), "seats": v.n("seats"),
            "booked": v.n("booked"), "attended": v.n("attended"), "waiting": v.n("waiting"), "minGuests": v.n("minGuests"), "closesAt": v.s("closesAt"),
        })
    };
    let due: i64 = refunds.iter().map(|b| b.v.cents("refundDue")).sum();
    Ok(json!({
        "day": day, "timeZone": zone.name, "page": setup.settings.page,
        "visits": rows(&visits), "events": events.iter().map(event).collect::<Vec<_>>(), "pending": rows(&pending), "upi": rows(&claims), "refunds": rows(&refunds),
        "refundsDue": amount(due), "atRisk": risk.iter().map(|e| at_risk(event(e), e, &sums)).collect::<Vec<_>>(),
        "heldAtRisk": amount(sums.values().map(|s| s.held).sum()),
        "lastWeek": last.len(), "weekBefore": before,
        "load": week.iter().map(|(id, used, open)| json!({ "id": id, "name": setup.resources[id].v.s("name"), "used": used, "open": open })).collect::<Vec<_>>(),
    }))
}

async fn today_page(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    today(cx, &Setup::load(cx).await?).await.map(Json)
}

/// How often the pages were opened, how many booked, and what people thought.
async fn insights(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(a): Query<Asked>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    visits::report(cx, &Setup::load(cx).await?, &a)
        .await
        .map(Json)
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Span {
    /// First day, such as 2027-03-01.
    pub from: String,
    /// Last day, at most 62 days later.
    pub until: String,
    /// Only this person or room (id).
    pub resource: String,
    /// Only this place (id).
    pub place: String,
    /// Also the free times of this service (id).
    pub service: String,
}

/// Appointments, events, days off and closed times between two days, and the free times of one service.
pub async fn calendar(cx: Cx<'_>, setup: &Setup, s: &Span) -> ApiResult<Value> {
    let days = calendar_days(&s.from, &s.until);
    if !is_date(&s.from) || !is_date(&s.until) || !(1..=62).contains(&days) {
        return Err(bad("until", "Ask for 1 to 62 days."));
    }
    let zone = &setup.zone;
    let (from, until) = (zone.at(&s.from, 0), zone.at(&add_days(&s.until, 1), 0));
    let between =
        doc! { "values.startsAt": { "$lt": iso(until) }, "values.endsAt": { "$gt": iso(from) } };
    let mut of = between.clone();
    of.extend(doc! { "values.kind": "service", "values.status": { "$ne": "cancelled" } });
    let mut on = between;
    on.insert("values.status", doc! { "$ne": "cancelled" });
    if !s.place.is_empty() {
        of.insert("values.place", &s.place);
        on.insert("values.place", &s.place);
    }
    if !s.resource.is_empty() {
        of.insert("detail.crew", &s.resource);
        on.insert(
            "$or",
            vec![
                doc! { "values.leader": &s.resource },
                doc! { "values.room": &s.resource },
            ],
        );
    }
    let visits = cx.find(MODULE, of, doc! { "values.startsAt": 1 }).await?;
    let events = cx
        .find(events::MODULE, on, doc! { "values.startsAt": 1 })
        .await?;
    let closed = (0..days)
        .map(|i| add_days(&s.from, i))
        .filter(|d| setup.closed(d, &s.place, &s.resource));
    let card = |e: &Rec| {
        let v = &e.v;
        json!({
            "id": e.id, "title": v.s("title"), "startsAt": v.s("startsAt"), "endsAt": v.s("endsAt"), "timeZone": v.s("timeZone"),
            "status": v.s("status"), "seats": v.n("seats"), "booked": v.n("booked"),
        })
    };
    Ok(json!({
        "timeZone": zone.name, "closed": closed.collect::<Vec<_>>(), "blocks": days::shown(cx, from, until, s).await?, "free": days::free(cx, setup, s).await?,
        "visits": visits.iter().map(|b| row(setup, b)).collect::<Vec<_>>(), "events": events.iter().map(card).collect::<Vec<_>>(),
    }))
}

async fn calendar_page(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(s): Query<Span>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    calendar(cx, &Setup::load(cx).await?, &s).await.map(Json)
}

pub fn json_of<T: Serialize>(v: &T) -> ApiResult<Value> {
    serde_json::to_value(v).map_err(|e| ApiError::internal(&e))
}

async fn settings(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let setup = Setup::load(d.cx(&st, &org)).await?;
    let mut out = json_of(&setup.settings)?;
    out["usedName"] = json!(setup.name);
    out["usedZone"] = json!(setup.zone.name);
    out["address"] = json!(crate::notices::page(&org, ""));
    out["canEdit"] = json!(d.boss);
    Ok(Json(out))
}

async fn save_settings(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(s): Json<Settings>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    d.boss("change these settings")?;
    let saved = s.save(d.cx(&st, &org)).await?;
    json_of(&saved).map(Json)
}

/// The hours of a place, person or room (`common` for everybody), and whether they are its own.
pub async fn hours_of(cx: Cx<'_>, owner: &str) -> ApiResult<Value> {
    if owner != COMMON && cx.get("resources", owner).await.is_err() {
        cx.get("places", owner).await?;
    }
    let setup = Setup::load(cx).await?;
    let place = setup.resources.get(owner).map_or("", |r| r.v.s("place"));
    let zone = setup.zone_of(if place.is_empty() { owner } else { place });
    Ok(
        json!({ "own": setup.hours.contains_key(owner), "hours": setup.hours_of(owner, place), "timeZone": zone.name }),
    )
}

async fn hours_page(
    State(st): State<AppState>,
    Path((org, owner)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    hours_of(d.cx(&st, &org), &owner).await.map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoursBody {
    /// `null`: no hours of its own any more.
    hours: Option<Hours>,
}

async fn save_hours(
    State(st): State<AppState>,
    Path((org, owner)): Path<(String, String)>,
    h: HeaderMap,
    Json(b): Json<HoursBody>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    hours_of(cx, &owner).await?;
    hours::keep(cx, &owner, b.hours).await?;
    hours_of(cx, &owner).await.map(Json)
}

async fn crew_page(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    json_of(&Crew::of(d.cx(&st, &org), &id).await?).map(Json)
}

async fn save_crew(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(c): Json<Crew>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    c.keep(cx, &cx.get("services", &id).await?).await?;
    json_of(&c).map(Json)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Free {
    from: String,
    days: i64,
    guests: i64,
    with: String,
    minutes: i64,
}

async fn slots_page(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Free>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let setup = Setup::load(cx).await?;
    let asked = public::Days {
        service: id,
        from: q.from,
        days: q.days,
        guests: q.guests,
        with: q.with,
        minutes: q.minutes,
    };
    public::free(cx, &setup, &asked).await.map(Json)
}

/// The lengths visitors of a service choose from; none when it has a fixed one.
async fn lengths_page(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let service = d.cx(&st, &org).get("services", &id).await?;
    Ok(Json(json!({ "lengths": lengths::all(&service.v) })))
}

/// A booking the team makes for somebody.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct NewBooking {
    /// Id of the service (with a start), or leave it out and give an event.
    pub service: String,
    /// When it starts: 2027-03-28T17:30:00Z, as free times are listed.
    pub start: String,
    /// How long in minutes, for a service whose visitors choose; leave it out for its usual length.
    pub minutes: i64,
    /// Id of the event.
    pub event: String,
    /// Id of the ticket type, for an event that has some (get_event lists them).
    pub ticket_type: String,
    /// How many people.
    pub guests: i64,
    /// Names of the people after the first.
    pub names: Vec<String>,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub note: String,
    pub answers: Vec<String>,
    /// Email addresses of others who get the invite: one for each person after the first, or up to 10 for an
    /// appointment that is for one booking alone.
    pub invites: Vec<String>,
    pub coupon: String,
    /// Id of the person they want.
    pub with: String,
    /// Book although the visitor has something else at that time.
    pub overlap_ok: bool,
}

impl NewBooking {
    pub fn ask(self, channel: &'static str) -> Ask {
        Ask {
            service: self.service,
            start: ms_of(&self.start).unwrap_or(0),
            minutes: self.minutes,
            event: self.event,
            ticket: self.ticket_type,
            guests: self.guests.max(1),
            names: self.names,
            name: self.name,
            email: self.email,
            phone: self.phone,
            note: self.note,
            answers: self.answers,
            invites: self.invites,
            coupon: self.coupon,
            with: self.with,
            channel,
            idem: String::new(),
            overlap: self.overlap_ok,
            team: true,
            offer: String::new(),
            partner: None,
        }
    }
}

async fn book(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(b): Json<NewBooking>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let setup = Setup::load(cx).await?;
    if b.event.is_empty() && ms_of(&b.start).is_none() {
        return Err(bad("start", "Choose a time."));
    }
    let (b, _) = bookings::make(cx, &setup, &b.ask("staff")).await?;
    full(cx, &setup, &b).await.map(Json)
}

async fn quote(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(b): Json<NewBooking>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let q = bookings::quote(cx, &Setup::load(cx).await?, &b.ask("staff")).await?;
    Ok(Json(q.json()))
}

/// Everything the team sees of a booking.
pub async fn full(cx: Cx<'_>, setup: &Setup, b: &Booking) -> ApiResult<Value> {
    let d = &b.detail;
    let v = &b.rec.v;
    let money = cx
        .find(
            "payments",
            doc! { "values.booking": &b.rec.id },
            doc! { "createdAt": 1 },
        )
        .await?;
    let names: Vec<&str> = d
        .crew
        .iter()
        .filter_map(|id| setup.resources.get(id))
        .map(|r| r.v.s("name"))
        .collect();
    let guests: Vec<Value> = d
        .guests
        .iter()
        .map(|g| json!({ "name": g.name, "code": crate::ticket::spaced(&g.code), "came": g.came }))
        .collect();
    let pays: Vec<Value> = money
        .iter()
        .map(|p| json!({ "id": p.id, "number": p.v.s("number"), "kind": p.v.s("kind"), "amount": amount(p.v.cents("amount")), "method": p.v.s("method"), "reference": p.v.s("reference"), "note": p.v.s("note"), "tax": amount(p.v.cents("tax")), "at": p.view().created_at }))
        .collect();
    let back = if d.free {
        b.kept()
    } else {
        d.policy.back(b.kept(), v.at("startsAt"), now())
    };
    Ok(json!({
        "record": b.rec.view(), "guests": guests, "answers": d.answers, "policy": { "name": d.policy.name, "lines": d.policy.lines() },
        "crew": names, "place": setup.place(v.s("place")).map(|p| p.v.s("name")), "rule": d.rule, "fee": amount(d.fee), "waitPay": d.wait_pay, "waitTeam": d.wait_team,
        "owed": amount(b.owed()), "kept": amount(b.kept()), "flying": amount(b.flying()), "back": amount(back), "accepted": d.accepted, "log": d.log, "payments": pays,
        "partner": d.partner.as_ref().map(|p| &p.name), "talk": door::talk(cx, &b.rec.id).await?, "link": b.link(), "ask": d.ask.json(), "outcome": outcome::json(outcome::of(cx, &b.rec.id).await?.as_ref()),
        "invites": d.invites.iter().map(|i| &i.email).collect::<Vec<_>>(), "invitesMost": invites::most(b), "rating": ratings::json(ratings::of(cx, &b.rec.id).await?.as_ref()),
        "claims": d.claims.iter().map(|c| json!({ "reference": c.reference, "amount": amount(c.cents), "at": c.at, "status": c.status, "by": c.by, "note": c.note })).collect::<Vec<_>>(),
    }))
}

async fn one(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    full(cx, &Setup::load(cx).await?, &Booking::of(cx, &id).await?)
        .await
        .map(Json)
}

async fn edit(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(e): Json<Edit>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let setup = Setup::load(cx).await?;
    let b = bookings::edit(cx, &setup, &id, &e).await?;
    full(cx, &setup, &b).await.map(Json)
}

async fn tickets(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    public::tickets_pdf(&Setup::load(cx).await?, &Booking::of(cx, &id).await?)
}

/// What a step needs to know; each uses its own part.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Step {
    pub reason: String,
    pub note: String,
    /// What the team gives back instead of what the rules say.
    pub refund: Option<f64>,
    pub start: String,
    pub with: String,
    pub event: String,
    /// Id of the ticket type at that event; empty for the same one.
    pub ticket_type: String,
    pub amount: f64,
    pub method: String,
    pub reference: String,
    pub text: String,
    pub guest: usize,
    pub came: Option<bool>,
}

#[allow(clippy::cast_possible_truncation)]
fn cents(field: &str, n: f64) -> ApiResult<i64> {
    if n.is_finite() && (0.0..1e11).contains(&n) {
        return Ok((n * 100.0).round() as i64);
    }
    Err(bad(field, "Enter an amount of 0 or more."))
}

/// One step of a booking: `cancel`, `move`, `confirm`, `decline`, `pay`, `upi-confirm`, `upi-reject`, `refund`, `ask-refund`, `unask`, `say`, `came`, `finish`,
/// `decide` or `resend`.
pub async fn act(cx: Cx<'_>, is_boss: bool, id: &str, step: &str, s: &Step) -> ApiResult<Booking> {
    let setup = Setup::load(cx).await?;
    let money = |refund: bool| -> ApiResult<Money> {
        Ok(Money {
            refund,
            boss: is_boss,
            cents: cents("amount", s.amount)?,
            method: s.method.clone(),
            reference: s.reference.clone(),
            note: s.note.clone(),
            online: false,
        })
    };
    match step {
        "cancel" => {
            let back = s.refund.map(|n| cents("refund", n)).transpose()?;
            if back.is_some() {
                boss(is_boss, "choose another refund")?;
            }
            let off = Off {
                by: By::Team,
                reason: &s.reason,
                note: &s.note,
                back,
            };
            bookings::cancel(cx, &setup, id, off).await
        }
        "move" => {
            let start = ms_of(&s.start);
            if s.event.is_empty() && start.is_none() {
                return Err(bad("start", "Choose a time."));
            }
            let to = To {
                start: start.unwrap_or(0),
                with: s.with.clone(),
                event: s.event.clone(),
                ticket: s.ticket_type.clone(),
                overlap: false,
            };
            bookings::move_to(cx, &setup, id, &to, By::Team).await
        }
        "confirm" => bookings::confirm(cx, &setup, id).await,
        "decline" => bookings::decline(cx, &setup, id, &s.note).await,
        "upi-confirm" => upi::confirm(cx, &setup, id, cents("amount", s.amount)?).await,
        "upi-reject" => upi::reject(cx, &setup, id, &s.note).await,
        "pay" => bookings::money(cx, &setup, id, &money(false)?).await,
        "refund" => bookings::money(cx, &setup, id, &money(true)?).await,
        "ask-refund" => asks::ask(cx, &setup, id, cents("amount", s.amount)?, &s.note).await,
        "unask" => asks::take_back(cx, id).await,
        "decide" => outcome::decide(cx, &setup, is_boss, id, &s.reason, &s.note).await,
        "say" => {
            door::say(cx, &setup, id, By::Team, &cx.who.email, &s.text).await?;
            Booking::of(cx, id).await
        }
        "came" => door::attend(cx, id, s.guest, s.came.unwrap_or(true)).await,
        "finish" => {
            if Booking::of(cx, id).await?.rec.v.at("startsAt") > now() {
                return Err(bad("came", "It has not started yet."));
            }
            bookings::finish(cx, id, s.came).await
        }
        "resend" => {
            bookings::resend(cx, &setup, id).await?;
            Booking::of(cx, id).await
        }
        _ => Err(ApiError::not_found("No such step.")),
    }
}

async fn step(
    State(st): State<AppState>,
    Path((org, id, step)): Path<(String, String, String)>,
    h: HeaderMap,
    Json(s): Json<Step>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let b = act(cx, d.boss, &id, &step, &s).await?;
    full(cx, &Setup::load(cx).await?, &b).await.map(Json)
}

/// Everything the team sees of an event.
pub async fn event_full(cx: Cx<'_>, setup: &Setup, e: &Rec) -> ApiResult<Value> {
    let of = || doc! { "values.event": &e.id };
    let detail: events::Detail = e.detail()?;
    let people = cx.find(MODULE, of(), doc! { "createdAt": 1 }).await?;
    let mut list = Vec::new();
    for b in people {
        let b = Booking::new(b)?;
        let mut shown = row(setup, &b.rec);
        shown["email"] = json!(b.rec.v.s("email"));
        shown["phone"] = json!(b.rec.v.s("phone"));
        shown["price"] = json!(amount(b.rec.v.cents("price")));
        shown["waitTeam"] = json!(b.detail.wait_team);
        shown["people"] = b
            .detail
            .guests
            .iter()
            .map(|g| json!({ "name": g.name, "came": g.came }))
            .collect();
        list.push(shown);
    }
    let waiting = cx.find("waitlist", of(), doc! { "createdAt": 1 }).await?;
    let money: i64 = list
        .iter()
        .map(|b| {
            b["price"].as_f64().map_or(0, |n| cents("", n).unwrap_or(0))
                * i64::from(b["status"] != "cancelled")
        })
        .sum();
    Ok(json!({
        "record": e.view(), "plan": detail.plan, "sold": detail.sold, "place": setup.place(e.v.s("place")).map(|p| p.v.s("name")),
        "leader": setup.resources.get(e.v.s("leader")).map(|r| r.v.s("name")), "room": setup.resources.get(e.v.s("room")).map(|r| r.v.s("name")),
        "said": detail.said, "bookings": list, "worth": amount(money),
        "waitlist": waiting.iter().map(|w| json!({ "id": w.id, "name": w.v.s("name"), "email": w.v.s("email"), "guests": w.v.n("guests"), "ticketType": w.v.s("ticketType"), "status": w.v.s("status"), "offeredUntil": w.v.s("offeredUntil") })).collect::<Vec<_>>(),
        "page": crate::notices::page(cx.org, &format!("/e/{}", events::address(e))), "rating": ratings::average(cx, of()).await?,
    }))
}

async fn event_page(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    event_full(
        cx,
        &Setup::load(cx).await?,
        &cx.get(events::MODULE, &id).await?,
    )
    .await
    .map(Json)
}

async fn new_event(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(p): Json<Plan>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let setup = Setup::load(cx).await?;
    let e = events::create(cx, &setup, &p, "").await?;
    event_full(cx, &setup, &e).await.map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventEdit {
    version: i64,
    plan: Plan,
}

async fn edit_event(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(b): Json<EventEdit>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let setup = Setup::load(cx).await?;
    let e = events::update(cx, &setup, &id, b.version, &b.plan).await?;
    event_full(cx, &setup, &e).await.map(Json)
}

/// One step of an event: `publish`, `close-booking`, `open-booking`, `cancel`, `complete`, `copy` or `say`.
pub async fn event_act(
    cx: Cx<'_>,
    is_boss: bool,
    id: &str,
    step: &str,
    s: &Step,
) -> ApiResult<Rec> {
    let setup = Setup::load(cx).await?;
    match step {
        "publish" => events::publish(cx, &setup, id).await,
        "close-booking" => events::close(cx, &setup, id, true).await,
        "open-booking" => events::close(cx, &setup, id, false).await,
        "cancel" => {
            boss(is_boss, "call an event off")?;
            events::cancel(cx, &setup, id, By::Team, &s.reason, &s.note).await
        }
        "complete" => events::complete(cx, id).await,
        "copy" => events::copy(cx, &setup, id, &s.start).await,
        "say" => events::say(cx, &setup, id, &s.text).await,
        _ => Err(ApiError::not_found("No such step.")),
    }
}

async fn event_step(
    State(st): State<AppState>,
    Path((org, id, step)): Path<(String, String, String)>,
    h: HeaderMap,
    Json(s): Json<Step>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let e = event_act(cx, d.boss, &id, &step, &s).await?;
    event_full(cx, &Setup::load(cx).await?, &e).await.map(Json)
}

/// An event that repeats.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewSeries {
    /// The event; its start is the first date.
    pub plan: Plan,
    pub rule: Rule,
    /// Open each event for booking as it is added.
    #[serde(default)]
    pub publish: bool,
}

async fn new_series(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(b): Json<NewSeries>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let s = series::create(cx, &Setup::load(cx).await?, &b.plan, &b.rule, b.publish).await?;
    series_json(&s).map(Json)
}

pub fn series_json(s: &Rec) -> ApiResult<Value> {
    let detail: series::Detail = s.detail()?;
    Ok(json!({ "record": s.view(), "skipped": detail.skipped }))
}

/// A repeating event with its plan, its rule and the events still to come.
pub async fn series_full(cx: Cx<'_>, id: &str) -> ApiResult<Value> {
    let s = cx.get(series::MODULE, id).await?;
    let detail: series::Detail = s.detail()?;
    let ahead = cx
        .find(
            events::MODULE,
            doc! { "values.series": id, "values.startsAt": { "$gt": iso(now()) } },
            doc! { "values.startsAt": 1 },
        )
        .await?;
    let ahead: Vec<Value> = ahead
        .iter()
        .map(|e| {
            let v = &e.v;
            json!({ "id": e.id, "startsAt": v.s("startsAt"), "timeZone": v.s("timeZone"), "booked": v.n("booked"), "seats": v.n("seats"), "status": v.s("status") })
        })
        .collect();
    Ok(
        json!({ "record": s.view(), "plan": detail.plan, "rule": detail.rule, "skipped": detail.skipped, "ahead": ahead }),
    )
}

async fn series_page(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    series_full(d.cx(&st, &org), &id).await.map(Json)
}

async fn edit_series(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(p): Json<Plan>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let n = series::update(cx, &Setup::load(cx).await?, &id, &p).await?;
    Ok(Json(json!({ "changed": n })))
}

async fn stop_series(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    series_json(&series::stop(d.cx(&st, &org), &id).await?).map(Json)
}

async fn unwait(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    events::unwait(cx, &Setup::load(cx).await?, &id).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct Ticket {
    code: String,
    #[serde(default)]
    event: String,
}

async fn check_in(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(t): Json<Ticket>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    door::check_in(cx, &Setup::load(cx).await?, &t.code, &t.event)
        .await
        .map(Json)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AtDoor {
    q: String,
    event: String,
}

async fn look_up(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(a): Query<AtDoor>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let found = door::look_up(cx, &Setup::load(cx).await?, &a.q, &a.event).await?;
    Ok(Json(json!({ "bookings": found })))
}

#[derive(Deserialize)]
struct Whose {
    booking: String,
}

async fn send_code(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(b): Json<Whose>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let sent = door::send_code(cx, &Setup::load(cx).await?, &b.booking).await;
    sent.map(Json)
}

async fn code_in(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(t): Json<door::Told>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let done = door::code_in(cx, &Setup::load(cx).await?, &t).await;
    done.map(Json)
}

async fn meeting_list(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let d = desk(&st, &h, &org).await?;
    meetings::list(d.cx(&st, &org), None).await.map(Json)
}

async fn meeting(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    meetings::page(d.cx(&st, &org), &id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tick {
    /// What the action item says.
    text: String,
    done: bool,
}

async fn meeting_tick(
    State(st): State<AppState>,
    Path((org, id, index)): Path<(String, String, usize)>,
    h: HeaderMap,
    Json(t): Json<Tick>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    meetings::tick(d.cx(&st, &org), &id, index, &t.text, t.done)
        .await
        .map(Json)
}

async fn booking_meetings(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let b = Booking::of(cx, &id).await?;
    meetings::list(cx, Some(&b)).await.map(Json)
}

async fn send_note_taker(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(how): Json<meetings::Send>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let b = Booking::of(cx, &id).await?;
    meetings::send(cx, &b, &how).await?;
    meetings::list(cx, Some(&b)).await.map(Json)
}
