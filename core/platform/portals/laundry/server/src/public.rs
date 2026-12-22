//! What customers use without a DashApp account (`/api/public/laundry/{org}/…`): the tracking page of one order by its
//! code, and the customer app. The app signs in with a code sent to the customer's phone (WhatsApp) or email; the
//! session is a random key the app keeps, stored here only as its SHA-256. With it a customer sees their orders and
//! package, books pickups and keeps their address.

use crate::kit::{Get, Values, find, invalid, now_ms, patch, random_code, vals};
use crate::orders::{self, NewCustomer, Pickup};
use crate::{flow, notify};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::ORGS;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CODES: &str = "_laundry_codes";
const SESSIONS: &str = "_laundry_sessions";
const LOOK: (&str, Limit) = ("laundry.look", Limit::per_minute(120, 6000));
const SEND: (&str, Limit) = ("laundry.code", Limit::per_minute(5, 300));
const WRITE: (&str, Limit) = ("laundry.write", Limit::per_minute(30, 1200));
const CODE_MS: i64 = 10 * 60_000;
const SESSION_MS: i64 = 60 * 86_400_000;
pub const CUSTOMER: &str = "customer@laundry";

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/laundry/{{org}}{path}");
    Router::new()
        .route(&at("/track/{code}"), get(track))
        .route(&at("/branches"), get(branches))
        .route(&at("/code"), post(send_code))
        .route(&at("/verify"), post(verify))
        .route(&at("/me"), get(me).put(edit_me))
        .route(&at("/me/orders/{id}"), get(my_order))
        .route(&at("/me/pickups"), post(book))
        .route(&at("/me/logout"), post(logout))
        .merge(crate::screens::customer_router())
}

/// The organization, if it is open.
pub async fn open(st: &AppState, h: &HeaderMap, org: &str, limit: (&str, Limit)) -> ApiResult<()> {
    st.limiter
        .check(limit.0, client_ip(h).as_deref(), org, limit.1)?;
    let active = doc! { "_id": org, "status": { "$nin": ["suspended", "deleted", "disabled"] } };
    if st
        .records
        .db
        .collection::<Document>(ORGS)
        .find_one(active)
        .await?
        .is_none()
    {
        return Err(ApiError::not_found("This laundry is not open."));
    }
    Ok(())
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

/// Six random digits.
fn six_digits() -> String {
    let b = uuid::Uuid::new_v4().into_bytes();
    format!(
        "{:06}",
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]) % 1_000_000
    )
}

fn hash(text: &str) -> String {
    let d = Sha256::digest(text.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A phone or email as it is kept: digits with a leading +, or lowercase.
pub fn contact(raw: &str) -> ApiResult<(&'static str, String)> {
    let t = raw.trim();
    if t.contains('@') {
        let e = t.to_lowercase();
        return if portal_engine::values::is_email(&e) {
            Ok(("email", e))
        } else {
            Err(invalid("contact", "Enter your phone number or email."))
        };
    }
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    if !(10..=15).contains(&digits.len()) {
        return Err(invalid("contact", "Enter your phone number or email."));
    }
    Ok((
        "phone",
        if t.starts_with('+') {
            format!("+{digits}")
        } else {
            digits
        },
    ))
}

/// The customer with this phone or email (phones are compared by their last ten digits).
async fn customer_by(
    records: &Records,
    org: &str,
    kind: &str,
    value: &str,
) -> ApiResult<Option<RecordView>> {
    if kind == "email" {
        return Ok(find(records, org, "customers", json!({ "email": value }))
            .await?
            .into_iter()
            .next());
    }
    let tail = |p: &str| {
        p.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .chars()
            .rev()
            .take(10)
            .collect::<String>()
    };
    let want = tail(value);
    let all = find(records, org, "customers", json!({})).await?;
    Ok(all.into_iter().find(|c| tail(c.s("phone")) == want))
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
    let coll = st.records.db.collection::<Document>(CODES);
    let hour = now_ms() - 3_600_000;
    let sent = coll
        .count_documents(doc! { "orgId": &org, "contact": &value, "at": { "$gt": hour } })
        .await?;
    if sent >= 5 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many codes. Try again in an hour.",
        ));
    }
    let code = six_digits();
    let at = now_ms();
    coll.insert_one(doc! { "orgId": &org, "contact": &value, "hash": hash(&format!("{org}:{value}:{code}")), "at": at, "tries": 0, "expireAt": DateTime::from_millis(at + 86_400_000) }).await?;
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
    let coll = st.records.db.collection::<Document>(CODES);
    let fresh = doc! { "orgId": &org, "contact": &value, "at": { "$gt": now_ms() - CODE_MS }, "used": { "$ne": true } };
    let last = coll.find_one(fresh).sort(doc! { "at": -1 }).await?;
    let wrong = || invalid("code", "This code is wrong or too old. Ask for a new one.");
    let last = last.ok_or_else(wrong)?;
    let id = last.get_object_id("_id").map_err(|_| wrong())?;
    if last.get_i32("tries").unwrap_or(0) >= 5 {
        return Err(wrong());
    }
    if last.get_str("hash").unwrap_or_default() != hash(&format!("{org}:{value}:{}", v.code.trim()))
    {
        coll.update_one(doc! { "_id": id }, doc! { "$inc": { "tries": 1 } })
            .await?;
        return Err(wrong());
    }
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
    coll.update_one(doc! { "_id": id }, doc! { "$set": { "used": true } })
        .await?;
    let key = format!("{}{}", random_code(24), random_code(24));
    let until = now_ms() + SESSION_MS;
    st.records
        .db
        .collection::<Document>(SESSIONS)
        .insert_one(doc! { "_id": hash(&key), "orgId": &org, "customer": &c.id, "until": until, "expireAt": DateTime::from_millis(until) })
        .await?;
    Ok(Json(
        json!({ "session": key, "until": crate::kit::stamp(until), "customer": mine(&c) }),
    ))
}

/// The signed-in customer of the app.
pub async fn session(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<RecordView> {
    open(st, h, org, LOOK).await?;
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
        .find_one(doc! { "_id": hash(key), "orgId": org, "until": { "$gt": now_ms() } })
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

async fn edit_me(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let c = session(&st, &h, &org).await?;
    st.limiter
        .check(WRITE.0, client_ip(&h).as_deref(), &org, WRITE.1)?;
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
    let c = session(&st, &h, &org).await?;
    st.limiter
        .check(WRITE.0, client_ip(&h).as_deref(), &org, WRITE.1)?;
    let o = orders::book_pickup(&st.records, &org, &c, &p, &Actor::person(CUSTOMER)).await?;
    Ok(Json(public_order(&st.records, &org, &o).await?))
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
        .delete_one(doc! { "_id": hash(key), "orgId": &org })
        .await?;
    Ok(Json(json!({ "signedOut": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contacts_and_steps() {
        assert_eq!(
            contact("+91 98765-43210").unwrap(),
            ("phone", "+919876543210".to_owned())
        );
        assert_eq!(
            contact("98765 43210").unwrap(),
            ("phone", "9876543210".to_owned())
        );
        assert_eq!(contact(" A@B.CO ").unwrap(), ("email", "a@b.co".to_owned()));
        assert!(contact("12345").is_err());
        assert!(contact("x@").is_err());
        let s = steps("ready");
        assert_eq!(s.len(), 6);
        assert_eq!(s.iter().filter(|x| x["done"] == true).count(), 4);
        assert!(steps("cancelled").iter().all(|x| x["done"] == false));
        assert_eq!(hash("a").len(), 64);
        assert!(six_digits().len() == 6 && six_digits().bytes().all(|b| b.is_ascii_digit()));
        assert!(own_changes(&vals(json!({ "name": "A", "lat": 1 }))).is_ok());
        assert!(own_changes(&vals(json!({ "points": 9 }))).is_err());
    }
}
