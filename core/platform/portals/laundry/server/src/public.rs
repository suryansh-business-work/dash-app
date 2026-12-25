//! What customers use without a DashApp account (`/api/public/laundry/{org}/…`): the tracking page of one order by its
//! code, and the customer app. The app signs in with a code sent to the customer's phone (WhatsApp) or email; the
//! session is a random key the app keeps, stored here only as its SHA-256. With it a customer sees their orders and
//! package, books pickups and keeps their address.

use crate::kit::{Get, Values, by_phone, find, invalid, locked, now_ms, patch, vals};
use crate::orders::{self, NewCustomer, Pickup};
use crate::{buy, flow, notify};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Html;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::config::portal_url;
use portal_engine::customer::{
    HEADER, check_code, contact, fingerprint, new_code, new_key, open, signed_in, use_code,
};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const CODES: &str = "_laundry_codes";
const SESSIONS: &str = "_laundry_sessions";
const LOOK: (&str, Limit) = ("laundry.look", Limit::per_minute(120, 6000));
const SEND: (&str, Limit) = ("laundry.code", Limit::per_minute(5, 300));
const WRITE: (&str, Limit) = ("laundry.write", Limit::per_minute(30, 1200));
const SESSION_MS: i64 = 60 * 86_400_000;
pub const CUSTOMER: &str = "customer@laundry";

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/laundry/{{org}}{path}");
    Router::new()
        .route(&at("/track/{code}"), get(track))
        .route(&at("/branches"), get(branches))
        .route(&at("/code"), post(send_code))
        .route(&at("/verify"), post(verify))
        .route(&at("/paid"), get(paid))
        .route(&at("/me"), get(me).put(edit_me))
        .route(&at("/me/orders/{id}"), get(my_order))
        .route(&at("/me/pickups"), post(book))
        .route(&at("/me/plans/{id}/buy"), post(buy_plan))
        .route(&at("/me/packages/{id}/stop"), post(stop_renewal))
        .route(&at("/me/logout"), post(logout))
        .merge(crate::screens::customer_router())
}

/// Where the payment page sends the customer of the app when they are done.
pub fn paid_page(org: &str) -> String {
    format!("{}/api/public/laundry/{org}/paid", portal_url("laundry"))
}

/// That page. It promises nothing: only Integrations says whether the money came, and the app shows it.
async fn paid() -> Html<&'static str> {
    Html(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <meta name=\"color-scheme\" content=\"light dark\"><title>Back to the app</title>\
         <body style=\"font-family:system-ui;text-align:center;padding:3rem 1rem\"><h1>You can go back to the app</h1>\
         <p>It shows your payment in a moment.</p></body></html>",
    )
}

/// An order as its customer sees it: no tags of other customers, no workers' names.
pub async fn public_order(records: &Records, org: &str, o: &RecordView) -> ApiResult<Value> {
    let items = find(records, org, "items", json!({ "order": o.id })).await?;
    let cat = crate::price::Catalogue::load(records, org).await?;
    let pieces: Vec<Value> = items
        .iter()
        .map(|i| {
            let g = cat.garments.get(i.s("garment")).map_or("", |g| g.name.as_str());
            let s = cat.services.get(i.s("service")).map_or("", |s| s.name.as_str());
            json!({ "tag": i.s("tag"), "garment": g, "service": s, "stage": i.s("stage"), "stageLabel": flow::label(i.s("stage")), "price": i.f("price") })
        })
        .collect();
    let branch = records.get(org, "branches", o.s("branch")).await?;
    let first = o
        .s("customerName")
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned();
    Ok(json!({
        "id": o.id, "number": o.s("number"), "status": o.s("status"), "customer": first, "express": o.yes("express"),
        "pieces": pieces, "count": o.f("pieces"), "dueAt": o.s("dueAt"), "pickupAt": o.s("pickupAt"),
        "deliveryAt": o.s("deliveryAt"), "total": o.f("total"), "paid": o.f("paid"), "due": o.f("due"),
        "payment": o.s("payment"), "createdAt": o.created_at, "steps": steps(o.s("status")),
        "branch": branch.map(|b| json!({ "name": b.s("name"), "phone": b.s("phone"), "address": b.s("address") })),
    }))
}

/// The steps of an order for a progress line: each done or not.
pub fn steps(status: &str) -> Vec<Value> {
    let all = [
        ("booked", "Pickup booked"),
        ("received", "Received"),
        ("processing", "Cleaning"),
        ("ready", "Ready"),
        ("out", "Out for delivery"),
        ("delivered", "Delivered"),
    ];
    let order = [
        "booked",
        "picked-up",
        "received",
        "processing",
        "ready",
        "out",
        "delivered",
    ];
    let at = order.iter().position(|s| *s == status).unwrap_or(0);
    all.iter()
        .map(|(id, label)| {
            let i = order.iter().position(|s| s == id).unwrap_or(0);
            json!({ "id": id, "label": label, "done": status != "cancelled" && i <= at })
        })
        .collect()
}

async fn track(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, code)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    open(&st, &h, &org, LOOK).await?;
    let code = code.trim().to_uppercase();
    if code.len() < 8 || code.len() > 16 {
        return Err(ApiError::not_found("No order has this code."));
    }
    let found = find(&st.records, &org, "orders", json!({ "trackCode": code })).await?;
    let o = found
        .first()
        .ok_or_else(|| ApiError::not_found("No order has this code."))?;
    Ok(Json(public_order(&st.records, &org, o).await?))
}

async fn branches(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    open(&st, &h, &org, LOOK).await?;
    let all = find(&st.records, &org, "branches", json!({})).await?;
    let open_ones: Vec<Value> = all
        .iter()
        .filter(|b| !b.values.contains_key("active") || b.yes("active"))
        .map(|b| json!({ "id": b.id, "name": b.s("name"), "address": b.s("address"), "phone": b.s("phone"), "lat": b.values.get("lat"), "lng": b.values.get("lng") }))
        .collect();
    let name = portal_engine::tenancy::org_name(&st.records.db, &org)
        .await
        .unwrap_or_default();
    Ok(Json(json!({ "name": name, "items": open_ones })))
}

/// The customer with this phone or email.
async fn customer_by(
    records: &Records,
    org: &str,
    kind: &str,
    value: &str,
) -> ApiResult<Option<RecordView>> {
    if kind == "phone" {
        return by_phone(records, org, "customers", value).await;
    }
    let all = find(records, org, "customers", json!({ "email": value })).await?;
    Ok(all.into_iter().next())
}

#[derive(Deserialize)]
struct Ask {
    contact: String,
}

async fn send_code(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Ask>,
) -> ApiResult<Json<Value>> {
    open(&st, &h, &org, SEND).await?;
    let (kind, value) = contact(&a.contact)?;
    let code = new_code(&st.records, CODES, &org, &value).await?;
    let channel = if kind == "email" { "email" } else { "whatsapp" };
    notify::code(&st.records, &org, channel, &value, &code).await?;
    Ok(Json(json!({ "sent": true, "channel": channel })))
}

#[derive(Deserialize)]
struct Verify {
    contact: String,
    code: String,
    /// For a customer seen for the first time.
    #[serde(default)]
    name: String,
}

async fn verify(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(v): Json<Verify>,
) -> ApiResult<Json<Value>> {
    open(&st, &h, &org, WRITE).await?;
    let (kind, value) = contact(&v.contact)?;
    let used = check_code(&st.records, CODES, &org, &value, &v.code).await?;
    let c = match customer_by(&st.records, &org, kind, &value).await? {
        Some(c) => c,
        None => {
            let name = v.name.trim();
            if name.is_empty() {
                return Err(invalid("name", "Tell us your name."));
            }
            if kind == "email" {
                return Err(invalid("contact", "Sign up with your phone number first."));
            }
            let new = NewCustomer {
                name: name.to_owned(),
                phone: value.clone(),
                ..NewCustomer::default()
            };
            orders::customer_of(
                &st.records,
                &org,
                "",
                Some(&new),
                "",
                &Actor::person(CUSTOMER),
            )
            .await?
        }
    };
    // The code is used up only now: asking a new customer's name keeps it good for the answer.
    use_code(&st.records, CODES, used).await?;
    let key = new_key();
    let until = now_ms() + SESSION_MS;
    st.records
        .db
        .collection::<Document>(SESSIONS)
        .insert_one(doc! { "_id": fingerprint(&key), "orgId": &org, "customer": &c.id, "until": until, "expireAt": DateTime::from_millis(until) })
        .await?;
    Ok(Json(
        json!({ "session": key, "until": crate::kit::stamp(until), "customer": mine(&c) }),
    ))
}

/// The laundry's own record of who signed in at the Customers portal, by the phone they proved; made when they are new.
async fn of_app(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<RecordView> {
    let who = signed_in(st, h, org).await?;
    let records = &st.records;
    let known = || by_phone(records, org, "customers", &who.phone);
    if let Some(c) = known().await? {
        return Ok(c);
    }
    let named = [who.name.trim(), "Customer"];
    let new = NewCustomer {
        name: named[usize::from(named[0].is_empty())].to_owned(),
        phone: who.phone.clone(),
        ..NewCustomer::default()
    };
    // Two screens open at once: one of them makes the record.
    let make = async {
        match known().await? {
            Some(c) => Ok(c),
            None => {
                let by = Actor::person(CUSTOMER);
                orders::customer_of(records, org, "", Some(&new), "", &by).await
            }
        }
    };
    locked(records, org, &format!("customer:{}", who.id), make).await
}

/// The signed-in customer of the app: at the Customers portal, or with this portal's own code.
pub async fn session(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<RecordView> {
    open(st, h, org, LOOK).await?;
    if h.contains_key(HEADER) {
        return of_app(st, h, org).await;
    }
    let key = h
        .get("x-laundry-session")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let gone = || ApiError::new(StatusCode::UNAUTHORIZED, "Sign in again.");
    if key.len() < 40 {
        return Err(gone());
    }
    let s = st
        .records
        .db
        .collection::<Document>(SESSIONS)
        .find_one(doc! { "_id": fingerprint(key), "orgId": org, "until": { "$gt": now_ms() } })
        .await?
        .ok_or_else(gone)?;
    let id = s.get_str("customer").unwrap_or_default();
    match st.records.get(org, "customers", id).await? {
        Some(c) if c.deleted_at.is_none() => Ok(c),
        _ => Err(gone()),
    }
}

fn mine(c: &RecordView) -> Value {
    json!({
        "id": c.id, "name": c.s("name"), "phone": c.s("phone"), "email": c.s("email"), "address": c.s("address"),
        "landmark": c.s("landmark"), "lat": c.values.get("lat"), "lng": c.values.get("lng"), "points": c.f("points"),
        "whatsapp": !matches!(c.values.get("whatsapp"), Some(Value::Bool(false))), "preferences": c.list("preferences"),
    })
}

/// The customer, their orders (newest first) and their package.
pub async fn overview(records: &Records, org: &str, c: &RecordView) -> ApiResult<Value> {
    let mut orders = find(records, org, "orders", json!({ "customer": c.id })).await?;
    orders.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let list: Vec<Value> = orders
        .iter()
        .take(30)
        .map(|o| json!({ "id": o.id, "number": o.s("number"), "status": o.s("status"), "pieces": o.f("pieces"), "total": o.f("total"), "due": o.f("due"), "dueAt": o.s("dueAt"), "pickupAt": o.s("pickupAt"), "createdAt": o.created_at }))
        .collect();
    let today = records.today(org).await;
    let subs = find(records, org, "subscriptions", json!({ "customer": c.id })).await?;
    let package = match subs.iter().find(|s| {
        matches!(s.s("status"), "active" | "used-up")
            && s.s("start") <= today.as_str()
            && today.as_str() <= s.s("end")
    }) {
        Some(s) => {
            let plan = records.get(org, "plans", s.s("plan")).await?;
            Some(json!({
                "name": plan.as_ref().map_or("", |p| p.s("name")), "start": s.s("start"), "end": s.s("end"),
                "pieces": plan.as_ref().map_or(0.0, |p| p.f("pieces")), "piecesLeft": s.f("piecesLeft"),
                "kg": plan.as_ref().map_or(0.0, |p| p.f("kg")), "kgLeft": s.f("kgLeft"), "status": s.s("status"),
            }))
        }
        None => None,
    };
    Ok(json!({ "customer": mine(c), "orders": list, "package": package }))
}

async fn me(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let c = session(&st, &h, &org).await?;
    Ok(Json(overview(&st.records, &org, &c).await?))
}

/// What a customer may change about themselves.
pub fn own_changes(body: &Values) -> ApiResult<Values> {
    let mut out = Values::new();
    for (k, v) in body {
        match k.as_str() {
            "name" | "email" | "address" | "landmark" | "lat" | "lng" | "whatsapp"
            | "preferences" => {
                out.insert(k.clone(), v.clone());
            }
            _ => return Err(invalid(k, "This cannot be changed here.")),
        }
    }
    Ok(out)
}

/// The signed-in customer, when they change something.
async fn writer(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<RecordView> {
    let c = session(st, h, org).await?;
    st.limiter
        .check(WRITE.0, client_ip(h).as_deref(), org, WRITE.1)?;
    Ok(c)
}

async fn edit_me(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let c = writer(&st, &h, &org).await?;
    let changes = own_changes(&vals(body))?;
    let after = patch(
        &st.records,
        &org,
        "customers",
        &c.id,
        &changes,
        &Actor::person(CUSTOMER),
    )
    .await?;
    Ok(Json(mine(&after)))
}

async fn my_order(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let c = session(&st, &h, &org).await?;
    let o = st
        .records
        .get(&org, "orders", &id)
        .await?
        .filter(|o| o.s("customer") == c.id);
    let o = o.ok_or_else(|| ApiError::not_found("No such order."))?;
    Ok(Json(public_order(&st.records, &org, &o).await?))
}

async fn book(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Pickup>,
) -> ApiResult<Json<Value>> {
    let c = writer(&st, &h, &org).await?;
    let o = orders::book_pickup(&st.records, &org, &c, &p, &Actor::person(CUSTOMER)).await?;
    Ok(Json(public_order(&st.records, &org, &o).await?))
}

/// Begins to pay a month of a package.
async fn buy_plan(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, plan)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let c = writer(&st, &h, &org).await?;
    let id = buy::begin(&st.records, &org, &c, &plan).await?;
    Ok(Json(
        json!({ "purchase": id, "route": format!("plans/pay/{id}") }),
    ))
}

/// A package does not renew by itself any more; it stays until its month is over.
async fn stop_renewal(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let c = writer(&st, &h, &org).await?;
    buy::stop(&st.records, &org, &c, &id).await?;
    Ok(Json(json!({ "stopped": true })))
}

async fn logout(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = h
        .get("x-laundry-session")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    open(&st, &h, &org, LOOK).await?;
    st.records
        .db
        .collection::<Document>(SESSIONS)
        .delete_one(doc! { "_id": fingerprint(key), "orgId": &org })
        .await?;
    Ok(Json(json!({ "signedOut": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_own_changes() {
        let s = steps("ready");
        assert_eq!(s.len(), 6);
        assert_eq!(s.iter().filter(|x| x["done"] == true).count(), 4);
        assert!(steps("cancelled").iter().all(|x| x["done"] == false));
        assert!(own_changes(&vals(json!({ "name": "A", "lat": 1 }))).is_ok());
        assert!(own_changes(&vals(json!({ "points": 9 }))).is_err());
    }
}
