//! The booking page: what anyone can see and do without an account once an organization opened it. No staff session
//! counts here. Whoever books shows that an email address is theirs by a code ([`crate::proof`]); a booking is opened
//! with the private key from a message and nothing else. Nobody learns who else booked, only how many places are left;
//! in a group chat that the team switched on, people who booked see first names.

use crate::bookings::{self, Ask, Booking, By, MODULE, Off, To};
use crate::cx::{Cx, DAY, Read, Rec, VISITOR, amount, bad, iso, ms_of, now};
use crate::setup::{Policy, Setup};
use crate::slots::{Crew, Plan};
use crate::{
    door, events, group, invites, lengths, notices, online, price, proof, questions, ratings,
    ticket, types, upi, visits,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::AsyncReadExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Actor;
use portal_engine::tenancy::{self, ORGS};
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Value, json};

pub type Answer = ApiResult<Json<Value>>;

pub const LOOK: (&str, Limit) = ("bookings.look", Limit::per_minute(120, 6000));
const PICTURE: (&str, Limit) = ("bookings.picture", Limit::per_minute(600, 30_000));
/// Whatever writes or asks who somebody is.
pub const WRITE: (&str, Limit) = ("bookings.write", Limit::per_minute(20, 600));
/// Tries with a private key or a code.
pub const KEY: (&str, Limit) = ("bookings.key", Limit::per_minute(60, 3000));
/// How many days of times one request may ask for.
const DAYS: i64 = 42;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/bookings/{{org}}{path}");
    Router::new()
        .route(&at(""), get(facts))
        .route(&at("/logo"), get(logo))
        .route(&at("/pictures/{id}"), get(picture))
        .route(&at("/slots"), get(slots))
        .route(&at("/events"), get(event_list))
        .route(&at("/events/{id}"), get(event_one))
        .route(&at("/events.ics"), get(event_feed))
        .route(&at("/code"), post(send_code))
        .route(&at("/verify"), post(verify))
        .route(&at("/quote"), post(quote))
        .route(&at("/book"), post(book))
        .route(&at("/wait"), post(wait))
        .route(&at("/follow"), post(follow))
        .route(&at("/unfollow"), post(unfollow))
        .route(&at("/offer"), get(offer))
        .route(&at("/my"), get(mine))
        .route(&at("/my/cancel"), post(cancel))
        .route(&at("/my/move"), post(move_mine))
        .route(&at("/my/pay"), post(pay))
        .route(&at("/my/say"), post(say))
        .route(&at("/my/names"), post(names))
        .route(&at("/my/invites"), post(invite))
        .route(&at("/my/upi"), post(paid_by_upi))
        .route(&at("/my/rate"), post(rate))
        .route(&at("/my/join"), post(join))
        .route(&at("/invite/join"), post(invited_joins))
        .route(&at("/invite"), get(invited))
        .route(&at("/invite/calendar"), get(invited_calendar))
        .route(&at("/view"), post(view))
        .route(&at("/my/tickets"), get(tickets))
        .route(&at("/my/calendar"), get(calendar))
        .merge(group::visitors())
        .merge(crate::me::router())
        .merge(crate::screens::router())
}

/// The organization's page, if it is open.
pub async fn enter<'a>(
    st: &'a AppState,
    h: &HeaderMap,
    org: &'a str,
    who: &'a Actor,
    limit: (&str, Limit),
) -> ApiResult<(Cx<'a>, Setup)> {
    st.limiter
        .check(limit.0, client_ip(h).as_deref(), org, limit.1)?;
    let closed = || ApiError::not_found("This booking page is not open.");
    let active = doc! { "_id": org, "status": { "$nin": ["suspended", "deleted", "disabled"] } };
    let orgs = st.records.db.collection::<Document>(ORGS);
    if orgs.find_one(active).await?.is_none() {
        return Err(closed());
    }
    let cx = Cx {
        r: &st.records,
        org,
        who,
    };
    let setup = Setup::load(cx).await?;
    if setup.settings.page {
        Ok((cx, setup))
    } else {
        Err(closed())
    }
}

pub fn visitor() -> Actor {
    Actor::person(VISITOR)
}

/// What a robot fills in and nobody else sees.
fn human(trap: &str) -> ApiResult<()> {
    if trap.is_empty() {
        return Ok(());
    }
    Err(ApiError::bad_request(
        "This could not be sent. Reload the page and try again.",
    ))
}

pub fn policy_json(p: &Policy) -> Value {
    json!({ "name": p.name, "lines": p.lines(), "text": p.text })
}

fn service_json(setup: &Setup, s: &Rec, crew: Crew) -> ApiResult<Value> {
    let v = &s.v;
    let plan = Plan::new(setup, s, crew);
    let choice = lengths::all(v);
    let people: Vec<Value> = plan
        .people()
        .iter()
        .map(|r| {
            let photo = r.v.get("photo").map_or(&Value::Null, |p| &p["id"]);
            json!({ "id": r.id, "name": r.v.s("name"), "title": r.v.s("title"), "bio": r.v.s("bio"), "photo": photo })
        })
        .collect();
    Ok(json!({
        "id": s.id, "name": v.s("name"), "category": v.s("category"), "description": v.s("description"),
        "image": v.get("image").map_or(&Value::Null, |i| &i["id"]), "duration": v.n("duration"), "lengths": choice, "seats": v.n("seats"),
        "maxGuests": v.n("maxGuests").max(1), "price": amount(v.cents("price")), "fee": amount(v.cents("fee")), "perPerson": v.on("perPerson"),
        "payment": v.s("payment"), "approval": v.on("approval"), "place": v.s("place"), "online": v.on("online"),
        "timeZone": plan.zone.name, "people": people, "questions": questions::json(s)?, "policy": policy_json(&setup.policy(v.s("policy"))),
        "until": plan.zone.day(plan.window().1 - DAY), "invites": invites::alone(v),
    }))
}

/// The services on the page.
pub async fn services(cx: Cx<'_>, setup: &Setup) -> ApiResult<Vec<Value>> {
    let shown = doc! { "values.active": true, "values.public": true };
    let order = doc! { "values.position": 1, "values.name": 1 };
    let all = cx.find("services", shown, order).await?;
    let mut crews = Crew::all(cx).await?;
    all.iter()
        .map(|x| service_json(setup, x, crews.remove(&x.id).unwrap_or_default()))
        .collect()
}

async fn facts(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    let s = &setup.settings;
    let services = services(cx, &setup).await?;
    let options = |module: &str| -> Vec<Value> {
        let all = cx.r.offered(&org, module, "category");
        all.iter()
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect()
    };
    // A facility the organization took off its list still shows where a place has it.
    let known = cx.r.choices(&org, "places", "facilities");
    let facilities = |p: &Rec| -> Vec<&str> {
        let has = p.v.get("facilities").and_then(Value::as_array);
        let has = |value: &str| has.is_some_and(|all| all.iter().any(|f| f == value));
        known
            .iter()
            .filter(|(value, _)| has(value))
            .map(|(_, label)| label.as_str())
            .collect()
    };
    let places: Vec<Value> = setup
        .places
        .values()
        .filter(|p| p.v.on("active"))
        .map(|p| {
            let t = |k: &str| p.v.s(k).to_owned();
            json!({ "id": p.id, "name": t("name"), "address": t("address"), "city": t("city"), "phone": t("phone"), "map": t("map"), "directions": t("directions"), "facilities": facilities(p) })
        })
        .collect();
    let logo = tenancy::logo(&cx.r.db, &org).await?.is_some();
    Ok(Json(json!({
        "name": setup.name, "logo": logo, "headline": s.headline, "about": s.about, "colour": s.colour, "look": s.look,
        "shape": s.shape, "email": s.email, "phone": s.phone, "website": s.website, "terms": s.terms,
        "privacyUrl": s.privacy_url, "timeZone": setup.zone.name, "currency": setup.currency, "taxExtra": s.tax.extra(&setup.currency), "services": services, "places": places,
        "serviceCategories": options("services"), "eventCategories": options(events::MODULE),
        "cancelReasons": cx.r.offered(&org, MODULE, "cancelReason").iter().map(|(value, label)| json!({ "value": value, "label": label })).collect::<Vec<_>>(),
    })))
}

fn still(mime: &str, seconds: u32, bytes: Vec<u8>) -> Response {
    let mut res = bytes.into_response();
    let text = |t: &str| HeaderValue::from_str(t).unwrap_or(HeaderValue::from_static("image/png"));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, text(mime));
    h.insert(
        header::CACHE_CONTROL,
        text(&format!("public, max-age={seconds}")),
    );
    h.insert(header::X_CONTENT_TYPE_OPTIONS, text("nosniff"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        text("default-src 'none'; sandbox"),
    );
    res
}

async fn logo(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let who = visitor();
    enter(&st, &h, &org, &who, PICTURE).await?;
    let logo = tenancy::logo(&st.records.db, &org).await?;
    let (mime, bytes) = logo.ok_or_else(|| ApiError::not_found("No logo."))?;
    Ok(still(&mime, 3600, bytes))
}

/// A picture of something that is on the page.
async fn picture(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, PICTURE).await?;
    let mut shown = false;
    for (module, field, on) in [
        (
            "services",
            "image",
            doc! { "values.public": true, "values.active": true },
        ),
        (
            "events",
            "image",
            doc! { "values.public": true, "values.status": { "$ne": "draft" } },
        ),
        (
            "resources",
            "photo",
            doc! { "values.public": true, "values.active": true },
        ),
    ] {
        let mut of = on;
        of.insert(format!("values.{field}.id"), &id);
        shown = shown || !cx.find(module, of, doc! {}).await?.is_empty();
    }
    let found = files::lookup(&cx.r.db, &org, std::slice::from_ref(&id))
        .await?
        .remove(&id);
    let Some(meta) = found.filter(|m| shown && m.mime.starts_with("image/")) else {
        return Err(ApiError::not_found("No such picture."));
    };
    let mut bytes = Vec::new();
    let mut file = files::bucket(&cx.r.db)
        .open_download_stream(Bson::String(id))
        .await?;
    file.read_to_end(&mut bytes)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    // Another picture has another id.
    Ok(still(&meta.mime, 604_800, bytes))
}

/// Which free times somebody asks for.
#[derive(Deserialize)]
#[serde(default)]
pub struct Days {
    pub service: String,
    /// The first day; empty for today.
    pub from: String,
    pub days: i64,
    pub guests: i64,
    /// Id of the person they want.
    pub with: String,
    /// How long, for a service whose visitors choose.
    pub minutes: i64,
}

impl Default for Days {
    fn default() -> Self {
        let none = String::new;
        Self {
            service: none(),
            from: none(),
            days: 7,
            guests: 1,
            with: none(),
            minutes: 0,
        }
    }
}

pub async fn on_page(cx: Cx<'_>, module: &str, id: &str) -> ApiResult<Rec> {
    let rec = cx.get(module, id).await?;
    let on = rec.v.on("public")
        && (module != "services" || rec.v.on("active"))
        && rec.v.s("status") != "draft";
    if on {
        Ok(rec)
    } else {
        Err(ApiError::not_found(
            "This is not on the booking page any more.",
        ))
    }
}

async fn slots(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Days>,
    h: HeaderMap,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    slots_of(cx, &setup, &q.service, &q).await.map(Json)
}

/// The free times of a service that is on the page.
pub async fn slots_of(cx: Cx<'_>, setup: &Setup, id: &str, q: &Days) -> ApiResult<Value> {
    let service = on_page(cx, "services", id).await?;
    let plan = Plan::new(setup, &service, Crew::of(cx, &service.id).await?).lasting(q.minutes);
    times(cx, &plan, q).await
}

/// The free times of some days, each with its price.
async fn times(cx: Cx<'_>, plan: &Plan<'_>, q: &Days) -> ApiResult<Value> {
    let from = if q.from.is_empty() {
        plan.zone.day(now())
    } else {
        q.from.clone()
    };
    if !is_date(&from) {
        return Err(bad("from", "Use a date like 2026-12-31."));
    }
    let until = add_days(&from, q.days.clamp(1, DAYS) - 1);
    let offers = plan
        .offers(cx, &from, &until, q.guests.max(1), &q.with)
        .await?;
    let all: Vec<Value> = offers
        .iter()
        .map(|o| {
            let (price, rule) = crate::price::of_start(plan.setup, plan.service, &plan.zone, o.start, plan.minutes());
            let local = plan.zone.local(o.start);
            json!({ "start": iso(o.start), "end": iso(o.end), "day": local[..10], "time": local[11..], "left": o.left, "price": amount(price), "rule": rule })
        })
        .collect();
    Ok(json!({ "from": from, "until": until, "timeZone": plan.zone.name, "slots": all }))
}

/// Free times for the team and its tools: the same as on the page, also of services that are not on it.
pub async fn free(cx: Cx<'_>, setup: &Setup, q: &Days) -> ApiResult<Value> {
    let rec = cx.get("services", &q.service).await?;
    let plan = Plan::new(setup, &rec, Crew::of(cx, &rec.id).await?).lasting(q.minutes);
    times(cx, &plan, q).await
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Search {
    q: String,
    category: String,
    place: String,
    from: String,
    until: String,
    page: usize,
}

/// The events that lists show.
fn listed() -> Document {
    doc! { "values.public": true, "values.unlisted": { "$ne": true }, "values.status": "published" }
}

async fn event_list(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Search>,
    h: HeaderMap,
) -> Answer {
    const PAGE: usize = 24;
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    let mut open = listed();
    open.insert("values.startsAt", doc! { "$gt": iso(now()) });
    let all = cx
        .find(events::MODULE, open, doc! { "values.startsAt": 1 })
        .await?;
    let words = q.q.trim().to_lowercase();
    let fits = |e: &&Rec| {
        let v = &e.v;
        let day = setup.zone_of(v.s("place")).day(v.at("startsAt"));
        let said = format!("{} {}", v.s("title"), v.s("description")).to_lowercase();
        (q.category.is_empty() || v.s("category") == q.category)
            && (q.place.is_empty() || v.s("place") == q.place)
            && (q.from.is_empty() || day >= q.from)
            && (q.until.is_empty() || day <= q.until)
            && said.contains(&words)
    };
    let kept = events::kept(cx).await?;
    let found: Vec<&Rec> = all.iter().filter(fits).collect();
    let shown = found
        .iter()
        .skip(q.page.saturating_sub(1) * PAGE)
        .take(PAGE);
    let shown = shown.map(|e| Ok(events::card(&setup, e, &events::room(e, &kept)?)));
    let shown: Vec<Value> = shown.collect::<ApiResult<_>>()?;
    Ok(Json(
        json!({ "total": found.len(), "pageSize": PAGE, "events": shown }),
    ))
}

/// The coming events everybody may see, as a calendar to subscribe to. Unlisted ones and drafts are not in it.
async fn event_feed(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    let mut open = listed();
    open.insert("values.endsAt", doc! { "$gt": iso(now()) });
    let all = cx
        .find(events::MODULE, open, doc! { "values.startsAt": 1 })
        .await?;
    let page = |e: &Rec| notices::page(&org, &format!("/e/{}", events::address(e)));
    let file = ticket::feed(&setup, &all, page);
    Ok(still(
        "text/calendar; charset=utf-8",
        900,
        file.into_bytes(),
    ))
}

async fn event_one(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    let e = on_page(cx, events::MODULE, &events::named(cx, &id).await?).await?;
    let room = events::room(&e, &events::kept(cx).await?)?;
    let mut out = events::card(&setup, &e, &room);
    out["status"] = json!(e.v.s("status"));
    out["questions"] = questions::json(&e)?;
    out["approval"] = json!(e.v.on("approval"));
    out["policy"] = policy_json(&setup.policy(e.v.s("policy")));
    out["prepare"] = json!(e.v.s("prepare"));
    out["imageCredit"] = json!(e.v.s("imageCredit"));
    out["colour"] = json!(e.v.s("colour"));
    out["look"] = json!(e.v.s("look"));
    if !e.v.s("series").is_empty() {
        let mut more = listed();
        more.extend(doc! {
            "values.series": e.v.s("series"), "_id": { "$ne": &e.id }, "values.startsAt": { "$gt": iso(now()) },
        });
        let more = cx
            .find(events::MODULE, more, doc! { "values.startsAt": 1 })
            .await?;
        out["otherDates"] = more
            .iter()
            .take(12)
            .map(|m| json!({ "id": m.id, "startsAt": m.v.s("startsAt") }))
            .collect();
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CodeAsk {
    email: String,
    #[serde(default)]
    website2: String,
}

async fn send_code(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(b): Json<CodeAsk>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, WRITE).await?;
    human(&b.website2)?;
    let ticket = proof::ask(cx, &setup, &b.email).await?;
    Ok(Json(json!({ "ticket": ticket })))
}

#[derive(Deserialize)]
struct CodeTry {
    ticket: String,
    code: String,
}

async fn verify(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(b): Json<CodeTry>,
) -> Answer {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, KEY).await?;
    let proof = proof::verify(cx, &b.ticket, &b.code).await?;
    Ok(Json(json!({ "proof": proof })))
}

/// What the page sends to book.
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Wish {
    service: String,
    start: String,
    /// How long, for a service whose visitors choose.
    minutes: i64,
    event: String,
    /// Id of the ticket type, for an event that has some.
    ticket_type: String,
    guests: i64,
    names: Vec<String>,
    name: String,
    phone: String,
    note: String,
    answers: Vec<String>,
    /// Addresses of others who get the invite.
    invites: Vec<String>,
    coupon: String,
    with: String,
    /// Shows whose address it is: a proof, or the key of an offer from the waiting list.
    proof: String,
    offer: String,
    accepted: bool,
    overlap_ok: bool,
    /// They also want to hear about new events.
    news: bool,
    /// One attempt to book has one of these, however often it is sent.
    attempt: String,
}

impl Wish {
    fn ask(self, email: String) -> Ask {
        Ask {
            start: ms_of(&self.start).unwrap_or(0),
            minutes: self.minutes,
            service: self.service,
            event: self.event,
            ticket: self.ticket_type,
            guests: self.guests.max(1),
            names: self.names,
            name: self.name,
            email,
            phone: self.phone,
            note: self.note,
            answers: self.answers,
            invites: self.invites,
            coupon: self.coupon,
            with: self.with,
            channel: "online",
            idem: self.attempt,
            overlap: self.overlap_ok,
            ..Ask::default()
        }
    }
}

/// The service or event of a wish, as long as it is on the page.
async fn wanted(cx: Cx<'_>, w: &Wish) -> ApiResult<Rec> {
    match (w.service.as_str(), w.event.as_str()) {
        ("", "") => Err(ApiError::bad_request("Choose what you want to book.")),
        ("", event) => on_page(cx, events::MODULE, event).await,
        (service, _) => on_page(cx, "services", service).await,
    }
}

async fn quote(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(w): Json<Wish>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, KEY).await?;
    wanted(cx, &w).await?;
    let q = bookings::quote(cx, &setup, &w.ask(String::new())).await?;
    Ok(Json(q.json()))
}

async fn book(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(w): Json<Wish>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, WRITE).await?;
    if !w.accepted {
        return Err(bad("accepted", "Please accept the rules to book."));
    }
    let offer = match w.offer.as_str() {
        "" => None,
        key => Some(events::offer_of(cx, key).await?),
    };
    let (email, of) = match &offer {
        Some(o) if o.v.s("event") == w.event => (o.v.s("email").to_owned(), o.id.clone()),
        _ => (proof::email(cx, &w.proof).await?, String::new()),
    };
    wanted(cx, &w).await?;
    let news = w.news;
    let ask = Ask {
        offer: of,
        ..w.ask(email)
    };
    let (b, key) = bookings::make(cx, &setup, &ask).await?;
    if news && let Err(e) = events::follow(cx, &ask.name, &ask.email, "", "").await {
        // The booking stands: they can still ask for news on the page.
        tracing::warn!(error = %e.message, event = %ask.event, "news was not kept");
    }
    let mut out = my_json(cx, &setup, &b).await?;
    out["key"] = json!(key);
    Ok(Json(out))
}

async fn wait(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(w): Json<Wish>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, WRITE).await?;
    wanted(cx, &w).await?;
    let email = proof::email(cx, &w.proof).await?;
    let (_, place) = events::wait(cx, &setup, &w.ask(email)).await?;
    Ok(Json(json!({ "place": place })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Fan {
    proof: String,
    name: String,
    event: String,
    category: String,
}

async fn follow(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(f): Json<Fan>,
) -> Answer {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, WRITE).await?;
    let email = proof::email(cx, &f.proof).await?;
    events::follow(cx, &f.name, &email, &f.event, &f.category).await?;
    Ok(Json(json!({ "ok": true })))
}

/// The private key of a request: in a header, so it is in no address and no log.
pub fn key_of(h: &HeaderMap) -> &str {
    h.get("x-booking-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

async fn unfollow(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, KEY).await?;
    events::unfollow(cx, key_of(&h)).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn offer(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, KEY).await?;
    let w = events::offer_of(cx, key_of(&h)).await?;
    let v = &w.v;
    Ok(Json(
        json!({ "event": v.s("event"), "name": v.s("name"), "phone": v.s("phone"), "guests": v.n("guests"), "ticketType": types::wanted(&w), "until": v.s("offeredUntil") }),
    ))
}

/// A booking as its visitor sees it.
pub async fn my_json(cx: Cx<'_>, setup: &Setup, b: &Booking) -> ApiResult<Value> {
    let v = &b.rec.v;
    let d = &b.detail;
    let sure = matches!(v.s("status"), "confirmed" | "completed");
    let open = b.live() && d.policy.open(v.at("startsAt"), now());
    let back = if d.free {
        b.kept()
    } else {
        d.policy.back(b.kept(), v.at("startsAt"), now())
    };
    let guests: Vec<Value> = d
        .guests
        .iter()
        .map(|g| json!({ "name": g.name, "code": if sure { &g.code } else { "" }, "qr": sure.then(|| qr_rows(&g.code)), "came": !g.came.is_empty() }))
        .collect();
    let with = setup.resources.get(v.s("resource")).map(|r| r.v.s("name"));
    let rating = ratings::of(cx, &b.rec.id).await?;
    let mut out = json!({
        "tax": amount(v.cents("tax")), "taxName": price::word(&setup.currency), "taxRate": v.get("taxRate"),
        "upi": upi::json(setup, b), "canRate": ratings::open(b), "rating": ratings::json(rating.as_ref()),
        "invites": d.invites.iter().map(|i| &i.email).collect::<Vec<_>>(),
        "invitesMost": if b.live() { invites::most(b) } else { 0 },
    });
    let facts = json!({
        "number": v.s("number"), "kind": v.s("kind"), "what": v.s("what"), "service": v.s("service"), "event": v.s("event"), "ticketType": v.s("ticketType"),
        "startsAt": v.s("startsAt"), "endsAt": v.s("endsAt"), "timeZone": v.s("timeZone"), "place": v.s("place"), "with": with,
        "name": v.s("name"), "email": v.s("email"), "phone": v.s("phone"), "guests": guests, "status": v.s("status"),
        "price": amount(v.cents("price")), "discount": amount(v.cents("discount")), "fee": amount(d.fee), "paid": amount(v.cents("paid")),
        "refunded": amount(v.cents("refunded")), "refundDue": amount(v.cents("refundDue")), "payment": v.s("payment"),
        "owed": amount(b.owed()), "holdUntil": v.s("holdUntil"), "payNote": setup.settings.pay_note, "payLink": notices::pay_link(setup, b), "payPage": online::state(cx, setup, b).await?,
        "waitTeam": d.wait_team, "canCancel": open, "back": amount(back), "canMove": open && v.n("moves") < d.policy.moves,
        "policy": policy_json(&d.policy), "prepare": d.prepare, "link": if sure { b.link() } else { "" },
        "cancelNote": v.s("cancelNote"), "chat": group::of(cx, b).await?.is_some(), "talk": door::talk(cx, &b.rec.id).await?,
    });
    if let (Some(all), Value::Object(facts)) = (out.as_object_mut(), facts) {
        all.extend(facts);
    }
    Ok(out)
}

/// A code's QR picture as rows of 0 and 1, which the page draws.
pub fn qr_rows(code: &str) -> Vec<String> {
    let rows = ticket::qr(code);
    rows.iter()
        .map(|r| r.iter().map(|dark| if *dark { '1' } else { '0' }).collect())
        .collect()
}

/// They open the link to join from their private page: near the time that counts as being there.
async fn join(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, KEY).await?;
    let b = bookings::by_key(cx, key_of(&h)).await?;
    let here = door::joined(cx, &b.rec.id, 0).await?;
    Ok(Json(json!({ "here": here })))
}

/// The same for somebody who was invited.
async fn invited_joins(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> Answer {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, KEY).await?;
    let (b, i) = invites::by_key(cx, key_of(&h)).await?;
    let here = door::joined(cx, &b.rec.id, i + 1).await?;
    Ok(Json(json!({ "here": here })))
}

async fn mine(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, KEY).await?;
    let b = bookings::by_key(cx, key_of(&h)).await?;
    my_json(cx, &setup, &b).await.map(Json)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Change {
    reason: String,
    note: String,
    start: String,
    with: String,
    event: String,
    #[serde(rename = "ticketType")]
    ticket_type: String,
    text: String,
    names: Vec<String>,
    invites: Vec<String>,
    reference: String,
    stars: i64,
    comment: String,
}

/// Runs a change of the visitor's own booking and answers the booking after it.
macro_rules! own {
    ($name:ident, |$cx:ident, $setup:ident, $b:ident, $c:ident| $change:expr) => {
        async fn $name(
            State(st): State<AppState>,
            Path(org): Path<String>,
            h: HeaderMap,
            Json($c): Json<Change>,
        ) -> Answer {
            let who = visitor();
            let ($cx, $setup) = enter(&st, &h, &org, &who, WRITE).await?;
            let $b = bookings::by_key($cx, key_of(&h)).await?;
            $change?;
            let after = Booking::of($cx, &$b.rec.id).await?;
            my_json($cx, &$setup, &after).await.map(Json)
        }
    };
}

own!(cancel, |cx, setup, b, c| {
    let off = Off {
        by: By::Visitor,
        reason: &c.reason,
        note: &c.note,
        back: None,
    };
    bookings::cancel(cx, &setup, &b.rec.id, off).await
});
own!(move_mine, |cx, setup, b, c| {
    let to = To {
        start: ms_of(&c.start).unwrap_or(0),
        with: c.with,
        event: c.event,
        ticket: c.ticket_type,
        overlap: false,
    };
    if !to.event.is_empty() {
        on_page(cx, events::MODULE, &to.event).await?;
    }
    bookings::move_to(cx, &setup, &b.rec.id, &to, By::Visitor).await
});
/// Asks for a page to pay on. The answer is the booking with how that page stands.
async fn pay(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, WRITE).await?;
    let b = bookings::by_key(cx, key_of(&h)).await?;
    let page = online::pay(cx, &setup, &b).await?;
    let mut out = my_json(cx, &setup, &Booking::of(cx, &b.rec.id).await?).await?;
    out["payPage"] = page;
    Ok(Json(out))
}

own!(say, |cx, setup, b, c| door::say(
    cx,
    &setup,
    &b.rec.id,
    By::Visitor,
    b.rec.v.s("name"),
    &c.text
)
.await);
own!(names, |cx, setup, b, c| {
    let e = bookings::Edit {
        names: Some(c.names),
        ..bookings::Edit::default()
    };
    bookings::edit(cx, &setup, &b.rec.id, &e).await
});

own!(invite, |cx, setup, b, c| {
    if !b.live() {
        return Err(crate::cx::taken("This booking is over or cancelled."));
    }
    let e = bookings::Edit {
        invites: Some(c.invites),
        ..bookings::Edit::default()
    };
    bookings::edit(cx, &setup, &b.rec.id, &e).await
});
own!(paid_by_upi, |cx, setup, b, c| upi::claim(
    cx,
    &setup,
    &b.rec.id,
    &c.reference
)
.await);
own!(rate, |cx, setup, b, c| ratings::rate(
    cx, &b, c.stars, &c.comment
)
.await);

/// What somebody sees who was invited: the visit and their own ticket, and nothing about money or the others.
async fn invited(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, KEY).await?;
    let (b, i) = invites::by_key(cx, key_of(&h)).await?;
    let v = &b.rec.v;
    let sure = matches!(v.s("status"), "confirmed" | "completed");
    let place = setup.place(v.s("place"));
    let place = place.map(|p| json!({ "name": p.v.s("name"), "address": p.v.s("address"), "city": p.v.s("city"), "map": p.v.s("map"), "directions": p.v.s("directions") }));
    let guest = b.detail.guests.get(i + 1).filter(|_| sure);
    Ok(Json(json!({
        "what": v.s("what"), "by": v.s("name"), "startsAt": v.s("startsAt"), "endsAt": v.s("endsAt"), "timeZone": v.s("timeZone"),
        "status": v.s("status"), "place": place, "with": setup.resources.get(v.s("resource")).map(|r| r.v.s("name")),
        "prepare": b.detail.prepare, "link": if sure { b.link() } else { "" },
        "ticket": guest.map(|g| json!({ "name": g.name, "code": g.code, "qr": qr_rows(&g.code) })),
    })))
}

async fn invited_calendar(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, KEY).await?;
    let (b, _) = invites::by_key(cx, key_of(&h)).await?;
    Ok(calendar_file(&setup, &b))
}

/// The page of an event or a service was opened.
#[derive(Deserialize)]
struct Seen {
    kind: String,
    id: String,
}

async fn view(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(s): Json<Seen>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    let (module, id) = if s.kind == "event" {
        (events::MODULE, events::named(cx, &s.id).await?)
    } else {
        ("services", s.id)
    };
    on_page(cx, module, &id).await?;
    visits::seen(cx, &setup, module, &id).await?;
    Ok(Json(json!({ "ok": true })))
}

/// The tickets of a booking that is sure.
pub fn tickets_pdf(setup: &Setup, b: &Booking) -> ApiResult<Response> {
    if !matches!(b.rec.v.s("status"), "confirmed" | "completed") {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "There are tickets once the booking is confirmed.",
        ));
    }
    let bytes = ticket::pdf(setup, b)?;
    Ok(files::made(
        &format!("{}.pdf", b.rec.v.s("number")),
        "application/pdf",
        bytes,
    ))
}

async fn tickets(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, KEY).await?;
    tickets_pdf(&setup, &bookings::by_key(cx, key_of(&h)).await?)
}

async fn calendar(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, KEY).await?;
    Ok(calendar_file(
        &setup,
        &bookings::by_key(cx, key_of(&h)).await?,
    ))
}

/// The visit as a file that a calendar program opens.
pub fn calendar_file(setup: &Setup, b: &Booking) -> Response {
    files::made(
        "booking.ics",
        "text/calendar",
        ticket::ics(setup, b).into_bytes(),
    )
}
