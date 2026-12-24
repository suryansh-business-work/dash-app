//! What guests use without a DashApp account. `/api/public/dine/{org}/…`: the restaurants of an organization and their
//! menus, ordering from the QR code of a table, and, signed in to the food app (the Customers portal signs them in),
//! takeaway, delivery and reservations. `/api/public/dine-market` lists the restaurants of every organization that chose
//! to be found in the DashApp food app.

use crate::kit::{Get, conflict, find, missing, must, vals};
use crate::menu::{self, Menu, open_at};
use crate::orders::{self, From, NewOrder, Stars};
use crate::reserve::{self, NewReservation};
use crate::{floor, settings};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::checkout::{self, Ask};
use portal_engine::config::portal_url;
use portal_engine::customer::{Customer, open, signed_in};
use portal_engine::error::ApiResult;
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::ORGS;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const LOOK: (&str, Limit) = ("dine.look", Limit::per_minute(120, 6000));
pub const WRITE: (&str, Limit) = ("dine.write", Limit::per_minute(30, 1200));
/// A menu asks for the photo of each of its dishes at once, for every guest on the same Wi-Fi.
const PHOTO: (&str, Limit) = ("dine.photo", Limit::per_minute(900, 30000));
const MARKET: Limit = Limit::per_minute(120, 6000);

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;
type Two = Path<(String, String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/dine/{{org}}{path}");
    Router::new()
        .route("/public/dine-market", get(market))
        .route(&at(""), get(restaurants))
        .route(&at("/menu/{branch}"), get(menu_of))
        .route(&at("/photo/{id}"), get(photo))
        .route(&at("/quote"), post(quote))
        .route(&at("/table/{code}"), get(table))
        .route(&at("/table/{code}/orders"), post(order_at_table))
        .route(&at("/table/{code}/pay/{id}"), post(pay_at_table))
        .route(&at("/table/{code}/call"), post(call))
        .route(&at("/paid"), get(paid))
        .route(&at("/orders"), get(my_orders).post(order))
        .route(&at("/orders/{id}"), get(my_order))
        .route(&at("/orders/{id}/{work}"), post(work))
        .route(&at("/free/{branch}"), get(free))
        .route(&at("/reservations"), get(my_reservations).post(reserve))
        .route(&at("/reservations/{id}/cancel"), post(cancel))
}

pub fn app() -> Actor {
    Actor::person("guest@dine")
}

/// A restaurant as guests see it.
fn restaurant(b: &RecordView, now: &str) -> Value {
    json!({
        "id": b.id, "name": b.s("name"), "address": b.s("address"), "city": b.s("city"), "phone": b.s("phone"), "opens": b.s("opens"),
        "closes": b.s("closes"), "open": open_at(b, now), "takes": b.list("takes"), "minOrder": b.f("minOrder"), "deliveryFee": b.f("deliveryFee"),
        "packing": b.f("packing"), "minutes": b.f("minutes"), "lat": b.values.get("lat"), "lng": b.values.get("lng"), "cuisines": b.list("cuisines"),
        "forTwo": b.f("forTwo"), "photo": menu::photo(b),
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Search {
    city: String,
    q: String,
    kind: String,
    day: String,
    guests: f64,
}

async fn market(State(st): St, h: HeaderMap, Query(q): Query<Search>) -> Answer {
    let ip = client_ip(&h);
    st.limiter
        .check("dine.market", ip.as_deref(), "market", MARKET)?;
    let db = &st.records.db;
    let mut f =
        doc! { "deletedAt": null, "values.listed": true, "values.active": { "$ne": false } };
    for (field, text) in [("values.city", &q.city), ("values.name", &q.q)] {
        let text = text.trim();
        if !text.is_empty() {
            let like = portal_engine::records::escape(text);
            f.insert(field, doc! { "$regex": like, "$options": "i" });
        }
    }
    let mut rows = db
        .collection::<Document>("branches")
        .find(f)
        .sort(doc! { "values.name": 1 })
        .limit(200)
        .await?;
    // The names of the organizations that are open, read once each.
    let mut orgs: HashMap<String, Option<String>> = HashMap::new();
    let mut out = vec![];
    while rows.advance().await? {
        let row: Document = rows.deserialize_current()?;
        let org = row.get_str("orgId").unwrap_or_default().to_owned();
        if !orgs.contains_key(&org) {
            let active =
                doc! { "_id": &org, "status": { "$nin": ["suspended", "deleted", "disabled"] } };
            let found = db.collection::<Document>(ORGS).find_one(active).await?;
            let name = found.map(|o| o.get_str("name").unwrap_or_default().to_owned());
            orgs.insert(org.clone(), name);
        }
        if let Some(Some(name)) = orgs.get(&org) {
            let now = menu::now(&st.records, &org).await;
            let mut one = restaurant(&RecordView::from_doc(&row), &now);
            one["org"] = json!(org);
            one["business"] = json!(name);
            out.push(one);
        }
    }
    Ok(Json(json!({ "restaurants": out })))
}

async fn restaurants(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    let now = menu::now(&st.records, &org).await;
    let rules = settings::load(&st.records, &org).await?;
    let all = json!({ "active": { "$ne": false } });
    let all = find(&st.records, &org, "branches", all).await?;
    let all: Vec<Value> = all.iter().map(|b| restaurant(b, &now)).collect();
    Ok(Json(json!({
        "restaurants": all, "currency": st.records.currency(&org), "payOnline": rules.pay_online, "cashOnDelivery": rules.cash_on_delivery, "mostGuests": rules.most_guests,
    })))
}

async fn menu_for(
    records: &Records,
    org: &str,
    branch: &RecordView,
    kind: &str,
) -> ApiResult<Value> {
    let now = menu::now(records, org).await;
    let menu = Menu::load(records, org).await?;
    Ok(
        json!({ "restaurant": restaurant(branch, &now), "categories": menu.shown(records, org, branch, kind, &now[11..16]) }),
    )
}

async fn menu_of(
    State(st): St,
    h: HeaderMap,
    Path((org, branch)): One,
    Query(q): Query<Search>,
) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    let branch = must(&st.records, &org, "branches", &branch).await?;
    Ok(Json(menu_for(&st.records, &org, &branch, &q.kind).await?))
}

/// The photo of a dish or a restaurant; no other file of the organization is given out.
async fn photo(State(st): St, h: HeaderMap, Path((org, id)): One) -> ApiResult<Response> {
    open(&st, &h, &org, PHOTO).await?;
    let shown = json!({ "photo.id": id });
    let dish = find(&st.records, &org, "dishes", shown.clone()).await?;
    if dish.is_empty() && find(&st.records, &org, "branches", shown).await?.is_empty() {
        return Err(missing("This photo"));
    }
    let Some((meta, bytes)) = files::bytes(&st.records.db, &org, &id).await? else {
        return Err(missing("This photo"));
    };
    let kind = HeaderValue::from_str(&meta.mime);
    let kind = kind.unwrap_or(HeaderValue::from_static("application/octet-stream"));
    let keep = HeaderValue::from_static("public, max-age=86400");
    let safe = HeaderValue::from_static("nosniff");
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, keep),
        (header::X_CONTENT_TYPE_OPTIONS, safe),
    ];
    Ok((headers, bytes).into_response())
}

async fn quote(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewOrder>,
) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    Ok(Json(orders::quote(&st.records, &org, &n, true).await?))
}

/// An order as its guest sees it.
fn mine(o: &RecordView) -> Value {
    json!({
        "id": o.id, "number": o.s("number"), "kind": o.s("kind"), "branch": o.s("branch"), "status": o.s("status"), "items": o.s("items"), "address": o.s("address"),
        "subtotal": o.f("subtotal"), "discount": o.f("discount"), "tax": o.f("tax"), "fee": o.f("fee"), "total": o.f("total"), "paid": o.f("paid"), "due": o.f("due"),
        "payment": o.s("payment"), "cashOnDelivery": o.yes("cashOnDelivery"), "cancelReason": o.s("cancelReason"), "rating": o.f("rating"),
        "rider": o.s("rider"), "riderPhone": o.s("riderPhone"), "trackUrl": o.s("trackUrl"), "createdAt": o.created_at, "readyAt": o.s("readyAt"), "closedAt": o.s("closedAt"),
    })
}

/// An order with what a repeat of it takes, and its payment page.
async fn full(records: &Records, org: &str, o: &RecordView) -> ApiResult<Value> {
    let mut out = mine(o);
    let lines = orders::lines(records, org, &o.id).await?;
    let lines: Vec<Value> = lines
        .iter()
        .map(|l| json!({ "dish": l.s("dish"), "what": l.s("what"), "options": l.s("options"), "choices": l.list("picked"), "quantity": l.f("quantity"), "price": l.f("price"), "total": l.f("total"), "note": l.s("note") }))
        .collect();
    out["lines"] = json!(lines);
    out["page"] = json!(checkout::page(records, org, &o.id).await?);
    Ok(out)
}

/// A page to pay what is still due of an order; `back`: the guest's own page, when they pay on one.
pub async fn pay(
    records: &Records,
    org: &str,
    o: &RecordView,
    back: &str,
) -> ApiResult<Json<Value>> {
    if !settings::load(records, org).await?.pay_online {
        return Err(conflict("Pay at the restaurant."));
    }
    if !orders::LIVE.contains(&o.s("status")) || o.f("due") <= 0.0 {
        return Err(conflict("Nothing is to be paid for this order."));
    }
    let ask = Ask {
        about: &o.id,
        reference: o.s("number"),
        title: &format!("Order {}", o.s("number")),
        name: o.s("guestName"),
        phone: o.s("guestPhone"),
        email: o.s("guestEmail"),
        back: &way_back(org, back),
        amount: o.f("due"),
    };
    checkout::ask(records, org, "guest@dine", ask)
        .await
        .map(Json)
}

/* ------------------------------ at the table ------------------------------ */

async fn table(State(st): St, h: HeaderMap, Path((org, code)): One) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    let t = floor::by_code(&st.records, &org, &code).await?;
    let branch = floor::branch(&st.records, &org, &t).await?;
    let mut out = menu_for(&st.records, &org, &branch, "dine-in").await?;
    let live = json!({ "table": t.id, "status": { "$in": orders::LIVE } });
    let mut now = vec![];
    for o in find(&st.records, &org, "orders", live).await? {
        let page = checkout::page(&st.records, &org, &o.id).await?;
        now.push(json!({ "id": o.id, "number": o.s("number"), "status": o.s("status"), "items": o.s("items"), "total": o.f("total"), "due": o.f("due"), "page": page }));
    }
    let rules = settings::load(&st.records, &org).await?;
    out["table"] = json!({ "name": t.s("name"), "call": t.s("call") });
    out["orders"] = json!(now);
    out["payOnline"] = json!(rules.pay_online);
    out["currency"] = json!(st.records.currency(&org));
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AtTable {
    #[serde(default)]
    guest_name: String,
    #[serde(default)]
    guest_phone: String,
    #[serde(default)]
    note: String,
    lines: Vec<menu::Pick>,
}

async fn order_at_table(
    State(st): St,
    h: HeaderMap,
    Path((org, code)): One,
    Json(a): Json<AtTable>,
) -> Answer {
    open(&st, &h, &org, WRITE).await?;
    let t = floor::by_code(&st.records, &org, &code).await?;
    let n = NewOrder {
        kind: "dine-in".into(),
        table: t.id,
        guest_name: a.guest_name,
        guest_phone: a.guest_phone,
        note: a.note,
        lines: a.lines,
        ..NewOrder::default()
    };
    let made = orders::open(&st.records, &org, &n, From::Qr, &app()).await?;
    Ok(Json(mine(&made)))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Back {
    /// The page the guest returns to.
    back: String,
}

/// Where the payment page leads back to. The gateway needs a page of this platform: the guest's own when they pay on
/// this portal's pages, else the one that sends them back to the app.
fn way_back(org: &str, page: &str) -> String {
    let ours = portal_url("dine");
    let known = page.strip_prefix(&ours).is_some_and(|p| p.starts_with('/'));
    if known && page.len() < 500 {
        page.to_owned()
    } else {
        format!("{ours}/api/public/dine/{org}/paid")
    }
}

/// The page after paying in the app. It knows nothing of the payment: the app shows how that went.
async fn paid() -> Html<&'static str> {
    Html(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>Back to the app</title><body style=\"color-scheme:light dark;font-family:system-ui,sans-serif;text-align:center;padding:20vh 24px\">\
         <h1>You can go back to the app</h1><p>Your order there shows the payment in a moment.</p></body></html>",
    )
}

async fn pay_at_table(
    State(st): St,
    h: HeaderMap,
    Path((org, code, id)): Two,
    Json(b): Json<Back>,
) -> Answer {
    open(&st, &h, &org, WRITE).await?;
    let t = floor::by_code(&st.records, &org, &code).await?;
    let o = must(&st.records, &org, "orders", &id).await?;
    if o.s("table") != t.id {
        return Err(missing("This order"));
    }
    pay(&st.records, &org, &o, &b.back).await
}

#[derive(Deserialize)]
struct Call {
    what: String,
}

async fn call(State(st): St, h: HeaderMap, Path((org, code)): One, Json(c): Json<Call>) -> Answer {
    open(&st, &h, &org, WRITE).await?;
    let t = floor::by_code(&st.records, &org, &code).await?;
    if c.what.is_empty() {
        return Err(crate::kit::invalid("what", "Choose waiter, bill or water."));
    }
    let after = floor::call(&st.records, &org, &t.id, &c.what, &app()).await?;
    Ok(Json(json!({ "call": after.s("call") })))
}

/* ------------------------------ in the food app ------------------------------ */

pub async fn guest(
    st: &AppState,
    h: &HeaderMap,
    org: &str,
    limit: (&str, Limit),
) -> ApiResult<Customer> {
    open(st, h, org, limit).await?;
    signed_in(st, h, org).await
}

async fn order(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewOrder>,
) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    let made = orders::open(&st.records, &org, &n, From::App(&c), &app()).await?;
    Ok(Json(full(&st.records, &org, &made).await?))
}

async fn my_orders(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let c = guest(&st, &h, &org, LOOK).await?;
    let mut all = find(&st.records, &org, "orders", json!({ "customer": c.id })).await?;
    all.reverse();
    let all: Vec<Value> = all.iter().take(100).map(mine).collect();
    Ok(Json(json!({ "orders": all })))
}

pub async fn theirs(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    c: &Customer,
) -> ApiResult<RecordView> {
    let r = must(records, org, module, id).await?;
    if r.s("customer") == c.id {
        Ok(r)
    } else {
        Err(missing("It"))
    }
}

async fn my_order(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let c = guest(&st, &h, &org, LOOK).await?;
    let o = theirs(&st.records, &org, "orders", &id, &c).await?;
    Ok(Json(full(&st.records, &org, &o).await?))
}

/// The guest pays, takes back or rates their order.
async fn work(
    State(st): St,
    h: HeaderMap,
    Path((org, id, what)): Two,
    Json(body): Json<Value>,
) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    let o = theirs(&st.records, &org, "orders", &id, &c).await?;
    let after = match what.as_str() {
        "pay" => {
            let b: Back = crate::desk::read(body)?;
            return pay(&st.records, &org, &o, &b.back).await;
        }
        "cancel" => orders::take_back(&st.records, &org, &id, &app()).await?,
        "rate" => {
            let stars: Stars = crate::desk::read(body)?;
            orders::rate(&st.records, &org, &id, &stars, &app()).await?
        }
        _ => return Err(missing("This work")),
    };
    Ok(Json(full(&st.records, &org, &after).await?))
}

async fn free(
    State(st): St,
    h: HeaderMap,
    Path((org, branch)): One,
    Query(q): Query<Search>,
) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    Ok(Json(
        reserve::free(&st.records, &org, &branch, &q.day, q.guests).await?,
    ))
}

fn kept(r: &RecordView) -> Value {
    json!({ "id": r.id, "branch": r.s("branch"), "startsAt": r.s("startsAt"), "guests": r.f("guests"), "status": r.s("status"), "note": r.s("note") })
}

pub async fn reserve(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewReservation>,
) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    // Which table it is stays with the team.
    let n = NewReservation {
        table: String::new(),
        ..n
    };
    let made = reserve::book(&st.records, &org, &n, Some(&c), &app()).await?;
    Ok(Json(kept(&made)))
}

async fn my_reservations(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let c = guest(&st, &h, &org, LOOK).await?;
    let mut all = find(
        &st.records,
        &org,
        "reservations",
        json!({ "customer": c.id }),
    )
    .await?;
    all.sort_by(|a, b| b.s("startsAt").cmp(a.s("startsAt")));
    let all: Vec<Value> = all.iter().take(50).map(kept).collect();
    Ok(Json(json!({ "reservations": all })))
}

async fn cancel(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    theirs(&st.records, &org, "reservations", &id, &c).await?;
    let after = reserve::step(&st.records, &org, &id, "cancelled", &app()).await?;
    Ok(Json(kept(&after)))
}

/// What Integrations says about a payment page of an order.
pub async fn money(records: &Records, ev: &portal_engine::events::Envelope) -> Result<(), String> {
    if let Some(p) = checkout::heard(records, ev).await? {
        orders::paid_online(
            records,
            &ev.org_id,
            &p.about,
            p.amount,
            &Actor::person("gateway@dine"),
        )
        .await
        .map_err(|e| e.message)?;
    }
    Ok(())
}

/// What Fleet says about a delivery of ours.
pub async fn rider(records: &Records, ev: &portal_engine::events::Envelope) -> Result<(), String> {
    let job = vals(ev.data["values"].clone());
    if ev.source != "fleet" || job.s("portal") != "dine" {
        return Ok(());
    }
    orders::delivery(
        records,
        &ev.org_id,
        job.s("record"),
        &job,
        &Actor::person("fleet@dine"),
    )
    .await
    .map_err(|e| e.message)
}
