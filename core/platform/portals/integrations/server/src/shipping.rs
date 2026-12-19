//! Parcels. A portal asks with a `<portal>.shipping-requests.created` event: what would carriers charge, book a
//! parcel or the return of one, its label, where is it, call it back, take parcels at this address. The answer goes back as `integrations.shipping-answers.created`, and
//! each booked parcel is a record of the `shipments` module, so later news of it is heard as
//! `integrations.shipments.updated` with the booking request as its `source`.
//!
//! A parcel is booked once for each order of a portal, however often it is asked for: the claim of an order keeps how
//! far its booking came, and a booking that broke off goes on from there. The customer's name, phone and address go to
//! the courier and are not kept here.

use crate::calls::logged;
use crate::dispatch::{self, now_iso, pick, pick_named};
use crate::oauth::value_str;
use crate::providers::Category;
use crate::routes::{Ext, manager, opened};
use crate::shiprocket::{Api, CURRENCY};
use crate::store::{self, Conn, Status};
use crate::webhooks::expiry;
use crate::{Integrations, health};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use mongodb::{Database, IndexModel};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

pub const MODULE: &str = "shipments";
pub const REQUESTS: &str = "*.shipping-requests.created";
pub const ANSWER: &str = "integrations.shipping-answers.created";
/// How far the booking of an order came, one document per order of a portal.
const CLAIMS: &str = "_shipment_claims";
/// The provider's session, sealed like a key.
const SESSIONS: &str = "_shipping_sessions";
/// The request for a return, and the one for an address the courier shall take parcels at.
const RETURN: &str = "book-return";
const PICKUP: &str = "pickup";
/// Nobody waits longer for an answer.
const STALE_MS: i64 = 15 * 60_000;
/// A token lives ten days.
const SESSION: Duration = Duration::from_secs(9 * 86_400);
const BUSY: Duration = Duration::from_secs(180);
const ASK_AGAIN: Duration = Duration::from_secs(3 * 3600);
/// Parcels looked up in one run of the schedule.
const BATCH: i64 = 40;
/// A parcel without an end is given up after this.
const FOLLOWED_DAYS: i64 = 45;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/rates", post(rates_route))
        .route("/o/{org}/shipments/{id}/{action}", post(act_route))
        .layer(Extension(ext))
}

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    let due = IndexModel::builder().keys(doc! { "nextAt": 1 }).build();
    db.collection::<Document>(CLAIMS).create_index(due).await?;
    Ok(())
}

/* --------------------------------- a request ------------------------------- */

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parcel {
    /// Kilograms and centimetres.
    pub weight: f64,
    pub length: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Person {
    pub name: String,
    pub phone: String,
    pub email: String,
    pub line1: String,
    pub line2: String,
    pub city: String,
    pub state: String,
    pub postcode: String,
    pub country: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub sku: String,
    pub hsn: String,
    pub quantity: i64,
    pub price: f64,
    pub tax: f64,
}

/// What is sent to whom, or fetched from whom.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Booking {
    /// A return: the courier fetches it from the customer and brings it to the pickup address.
    pub back: bool,
    pub parcel: Parcel,
    /// What the courier collects; 0 when it is paid.
    pub cod: f64,
    /// What the parcel is worth.
    pub value: f64,
    pub customer: Person,
    pub items: Vec<Item>,
    /// "2026-12-19 10:30"
    pub date: String,
    /// The carrier chosen from the rates; empty for the recommended one.
    pub courier: String,
    /// The name of the pickup address; empty for the connection's.
    pub pickup: String,
}

/// What one carrier asks.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rate {
    pub courier: String,
    pub name: String,
    pub price: f64,
    pub days: Option<f64>,
    pub cod: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Step {
    pub at: String,
    pub text: String,
    pub place: String,
}

/// Where a parcel is. `status` is one of [`rank`]'s, or nothing when the provider's word is not known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tracking {
    pub status: Option<&'static str>,
    pub text: String,
    pub eta: String,
    pub steps: Vec<Step>,
}

/// How far along a parcel is. News never takes it back: a late "in transit" does not undo a delivery.
fn rank(status: &str) -> u8 {
    match status {
        "booked" => 1,
        "picked-up" => 2,
        "in-transit" | "out-for-delivery" | "failed-delivery" => 3,
        "returning" => 5,
        "delivered" | "returned" | "lost" | "cancelled" => 9,
        _ => 0,
    }
}

type Values = Map<String, Value>;

fn s(v: &Values, key: &str) -> String {
    v.get(key)
        .map(value_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// A number, or a text that is one; nothing is nothing.
fn number(v: &Values, key: &str, what: &str) -> Result<Option<f64>, String> {
    let text = s(v, key);
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(Some)
        .ok_or_else(|| format!("{what} is a number, 0 or more."))
}

/// An object or a list, given as such or as JSON text (what a portal's text field holds).
fn nested(v: &Values, key: &str) -> Value {
    match v.get(key) {
        Some(Value::String(t)) => serde_json::from_str(t).unwrap_or_default(),
        Some(x) => x.clone(),
        None => Value::Null,
    }
}

fn parcel(v: &Values) -> Result<Parcel, String> {
    let weight = number(v, "weightKg", "The weight")?
        .filter(|w| *w > 0.0 && *w <= 1000.0)
        .ok_or("Give the weight in kilograms, above 0 and up to 1,000.")?;
    let side = |key: &str| -> Result<f64, String> {
        Ok(number(v, key, "A side of the parcel")?
            .filter(|n| *n > 0.0)
            .unwrap_or(10.0))
    };
    Ok(Parcel {
        weight,
        length: side("lengthCm")?,
        width: side("widthCm")?,
        height: side("heightCm")?,
    })
}

fn postcode(text: &str, whose: &str) -> Result<String, String> {
    let t = text.trim();
    let good = (3..=10).contains(&t.len())
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-');
    if good {
        Ok(t.to_owned())
    } else {
        Err(format!("Give the postcode {whose}."))
    }
}

/// The requester's own number of the order.
fn order_of(v: &Values) -> Result<String, String> {
    let order = s(v, "order");
    let good = (1..=40).contains(&order.len())
        && order
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_/#.".contains(c));
    if good {
        Ok(order)
    } else {
        Err("Give the order number: up to 40 letters, digits and -_/#.".into())
    }
}

/// Somebody with an address. `whose` starts what is said about a part that is missing.
fn person(t: impl Fn(&str) -> String, whose: &str) -> Result<Person, String> {
    let need = |key: &str, what: &str| -> Result<String, String> {
        Some(t(key))
            .filter(|x| !x.is_empty())
            .ok_or_else(|| format!("{whose} {what} is missing."))
    };
    let country = t("country");
    let person = Person {
        name: need("name", "name")?,
        phone: need("phone", "phone")?,
        email: t("email"),
        line1: need("line1", "address")?,
        line2: t("line2"),
        city: need("city", "city")?,
        state: need("state", "state")?,
        postcode: postcode(&t("postcode"), "of the address")?,
        country: if country.is_empty() {
            "India".into()
        } else {
            country
        },
    };
    if person.phone.chars().filter(char::is_ascii_digit).count() < 10 {
        return Err(format!("{whose} phone has too few digits."));
    }
    Ok(person)
}

fn booking(v: &Values, back: bool) -> Result<Booking, String> {
    let customer = nested(v, if back { "from" } else { "to" });
    let customer = person(
        |key| value_str(&customer[key]).trim().to_owned(),
        "The customer's",
    )?;
    let items: Vec<Item> = nested(v, "items")
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| Item {
            name: value_str(&i["name"]),
            sku: value_str(&i["sku"]),
            hsn: value_str(&i["hsn"]),
            quantity: i["quantity"].as_i64().unwrap_or(1),
            price: i["price"].as_f64().unwrap_or(0.0),
            tax: i["tax"].as_f64().unwrap_or(0.0),
        })
        .filter(|i| !i.name.is_empty() && i.quantity > 0 && i.price >= 0.0)
        .map(|mut i| {
            if i.sku.is_empty() {
                i.sku.clone_from(&i.name);
            }
            i
        })
        .collect();
    if items.is_empty() {
        return Err("Say what is in the parcel: at least one item with a name.".into());
    }
    #[allow(clippy::cast_precision_loss)]
    let worth: f64 = items.iter().map(|i| i.price * i.quantity as f64).sum();
    let date = s(v, "orderDate");
    let date = if date.len() >= 10 { date } else { now_iso() };
    let cod = number(v, "cod", "What the courier collects")?.unwrap_or(0.0);
    Ok(Booking {
        back,
        parcel: parcel(v)?,
        cod: if back { 0.0 } else { cod },
        value: number(v, "value", "The value")?.unwrap_or(worth),
        customer,
        items,
        date: date.chars().take(16).collect::<String>().replace('T', " "),
        courier: s(v, "courier"),
        pickup: s(v, "pickup"),
    })
}

/* --------------------------------- session -------------------------------- */

/// What a session was made with: another password needs another one.
fn made_with(conn: &Conn) -> String {
    let all = format!(
        "{}|{}|{}",
        conn.cfg("email"),
        conn.secret("password"),
        conn.cfg("environment")
    );
    hex::encode(Sha256::digest(all))
}

fn aad(conn: &Conn) -> String {
    format!(
        "{}|shipping-session",
        Conn::aad(&conn.org, &conn.id, &conn.provider.id)
    )
}

async fn session(ext: &Integrations, db: &Database, conn: &Conn) -> Option<String> {
    let d = db
        .collection::<Document>(SESSIONS)
        .find_one(doc! { "_id": &conn.id, "until": { "$gt": DateTime::now() } })
        .await
        .ok()??;
    let open = ext
        .vault
        .open(&store::sealed_bytes(&d, "sealed")?, &aad(conn))
        .ok()?;
    (s(&open, "with") == made_with(conn)).then(|| s(&open, "token"))
}

/// Keeps a new session. A refused sign-in stops the connection until a test passes: the provider blocks a user who
/// keeps trying.
async fn finish<T>(
    ext: &Integrations,
    db: &Database,
    conn: &Conn,
    api: &Api<'_>,
    out: &Result<T, String>,
) -> Result<(), String> {
    if api.renewed {
        let mut open = Map::new();
        open.insert("token".into(), json!(api.token));
        open.insert("with".into(), json!(made_with(conn)));
        let sealed = ext.vault.seal(&open, &aad(conn))?;
        db.collection::<Document>(SESSIONS)
            .update_one(
                doc! { "_id": &conn.id },
                doc! { "$set": { "org": &conn.org, "sealed": store::binary(sealed), "until": expiry(SESSION) } },
            )
            .upsert(true)
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Err(e) = out
        && e.starts_with("The sign-in was refused")
    {
        store::coll(db)
            .update_one(
                doc! { "_id": &conn.id, "org": &conn.org },
                doc! { "$set": { "status": Status::Error.as_str(), "statusMessage": crate::http::truncate(e, 400) } },
            )
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn api<'a>(ext: &'a Integrations, records: &Records, conn: &'a Conn) -> Api<'a> {
    let token = session(ext, &records.db, conn).await.unwrap_or_default();
    Api::new(&ext.ctx, conn, token)
}

/* ---------------------------------- rates --------------------------------- */

pub async fn rates(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    v: &Values,
) -> Result<Value, String> {
    let back = v.get("back") == Some(&Value::Bool(true));
    let b = Booking {
        back,
        parcel: parcel(v)?,
        cod: number(v, "cod", "What the courier collects")?.unwrap_or(0.0),
        value: number(v, "value", "The value")?.unwrap_or(0.0),
        ..Booking::default()
    };
    let (from, to) = (
        ("fromPostcode", "it starts from"),
        ("toPostcode", "it goes to"),
    );
    // The customer's end has to be said; the other one is the pickup address when it is not.
    let (theirs, ours) = if back { (from, to) } else { (to, from) };
    let theirs = postcode(&s(v, theirs.0), theirs.1)?;
    let mut api = api(ext, records, conn).await;
    let out = logged(records, conn, "rates", async {
        let given = s(v, ours.0);
        let ours = if given.is_empty() {
            api.pickup(&s(v, "pickup")).await?.at.postcode
        } else {
            postcode(&given, ours.1)?
        };
        let (from, to) = if back { (theirs, ours) } else { (ours, theirs) };
        Ok::<_, String>((api.rates(&b, &from, &to).await?, from, to))
    })
    .await;
    finish(ext, &records.db, conn, &api, &out).await?;
    let (all, from, to) = out?;
    Ok(json!({ "currency": CURRENCY, "fromPostcode": from, "toPostcode": to, "rates": all }))
}

/// What is left in the courier's wallet.
pub async fn wallet(ext: &Integrations, records: &Records, conn: &Conn) -> Result<f64, String> {
    let mut api = api(ext, records, conn).await;
    let out = api.wallet().await;
    finish(ext, &records.db, conn, &api, &out).await?;
    out
}

/* ------------------------------- pickup address ---------------------------- */

/// Has the courier take parcels at an address. Asked again it says how that stands now.
async fn register(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    v: &Values,
) -> Result<Value, String> {
    let name = s(v, "pickup");
    if !(1..=60).contains(&name.chars().count()) {
        return Err("Name the pickup address, in at most 60 letters.".into());
    }
    let at = person(|key| s(v, key), "The pickup")?;
    let mut api = api(ext, records, conn).await;
    let out = logged(records, conn, "pickup address", api.add_place(&name, &at)).await;
    finish(ext, &records.db, conn, &api, &out).await?;
    Ok(if out?.verified {
        json!({ "status": "ready", "note": "" })
    } else {
        let note = "The courier checks the address first. Confirm its phone number in your Shiprocket account, then ask again.";
        json!({ "status": "waiting", "note": note })
    })
}

/* ----------------------------------- book ---------------------------------- */

/// Whose order it is.
#[derive(Debug, Clone, Copy)]
pub struct Whose<'a> {
    pub org: &'a str,
    /// The portal's id and name.
    pub portal: &'a str,
    pub name: &'a str,
}

fn key_of(org: &str, portal: &str, order: &str) -> String {
    hex::encode(&Sha256::digest(format!("{org}|{portal}|{order}"))[..16])
}

fn is_return(claim: &Document) -> bool {
    claim.get_bool("back").unwrap_or(false)
}

fn claims(db: &Database) -> mongodb::Collection<Document> {
    db.collection(CLAIMS)
}

/// Takes the order for this call alone, for a while.
async fn claim(db: &Database, w: &Whose<'_>, order: &str, make: bool) -> Result<Document, String> {
    let id = key_of(w.org, w.portal, order);
    if make {
        let fresh = doc! { "org": w.org, "portal": w.portal, "order": order, "round": 1_i32, "createdAt": store::now() };
        let res = claims(db)
            .update_one(doc! { "_id": &id }, doc! { "$setOnInsert": fresh })
            .upsert(true)
            .await;
        // Two at once: the other one made it.
        if let Err(e) = res
            && !store::duplicate(&e)
        {
            return Err(e.to_string());
        }
    }
    let free = doc! { "_id": &id, "$or": [{ "busyUntil": { "$exists": false } }, { "busyUntil": { "$lte": DateTime::now() } }] };
    let got = claims(db)
        .find_one_and_update(free, doc! { "$set": { "busyUntil": expiry(BUSY) } })
        .return_document(ReturnDocument::After)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(d) = got {
        return Ok(d);
    }
    let there = claims(db)
        .count_documents(doc! { "_id": &id })
        .await
        .map_err(|e| e.to_string())?;
    Err(if there > 0 {
        "Somebody else is working on this parcel right now. Try again in a minute.".into()
    } else {
        "This order has no parcel yet.".into()
    })
}

async fn note(db: &Database, id: &str, set: Document) -> Result<(), String> {
    claims(db)
        .update_one(doc! { "_id": id }, doc! { "$set": set })
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

async fn release(db: &Database, id: &str) {
    let free = doc! { "$unset": { "busyUntil": "" } };
    if let Err(e) = claims(db).update_one(doc! { "_id": id }, free).await {
        tracing::warn!(error = %e, "releasing the claim of a parcel failed");
    }
}

fn actor() -> Actor {
    Actor::person("integrations@events")
}

/// Writes what is known of the parcel, as a new record or over the old one.
async fn keep(
    records: &Records,
    claim: &Document,
    source: Option<&str>,
    change: &[(&str, Value)],
) -> Result<RecordView, String> {
    let org = claim.get_str("org").unwrap_or_default();
    let old = match claim.get_str("record") {
        Ok(id) => records
            .get(org, MODULE, id)
            .await
            .map_err(|e| e.message)?
            .filter(|r| r.deleted_at.is_none()),
        Err(_) => None,
    };
    let mut v = old.as_ref().map(|r| r.values.clone()).unwrap_or_default();
    for (k, x) in change {
        v.insert((*k).to_owned(), x.clone());
    }
    let wrong = |e: ApiError| format!("{}: {:?}", e.message, e.extra);
    if let Some(r) = old {
        if crate::templates::differs(&r.values, &v) {
            records
                .update(org, MODULE, &r.id, &v, r.version, &actor())
                .await
                .map_err(wrong)?;
        }
        return records
            .get(org, MODULE, &r.id)
            .await
            .map_err(wrong)?
            .ok_or_else(|| "The parcel's record is gone.".into());
    }
    let r = records
        .create(org, MODULE, &v, source.map(str::to_owned), &actor())
        .await
        .map_err(wrong)?;
    let id = claim.get_str("_id").unwrap_or_default();
    note(&records.db, id, doc! { "record": &r.id }).await?;
    Ok(r)
}

/// A parcel as the asking portal sees it.
fn parcel_json(r: &RecordView) -> Value {
    let mut out = json!({ "shipment": r.id });
    for k in [
        "order",
        "status",
        "statusText",
        "courier",
        "awb",
        "trackingUrl",
        "labelUrl",
        "pickupAt",
        "eta",
        "price",
        "currency",
        "deliveredAt",
        "error",
    ] {
        out[k] = r.values.get(k).cloned().unwrap_or_default();
    }
    out
}

/// Books a parcel, or goes on with a booking that broke off. Asked again for the same order it answers with the parcel
/// there is.
pub async fn book(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    w: &Whose<'_>,
    v: &Values,
    source: Option<&str>,
) -> Result<Value, String> {
    let order = order_of(v)?;
    let b = booking(v, s(v, "kind") == RETURN)?;
    let c = claim(&records.db, w, &order, true).await?;
    let id = c.get_str("_id").unwrap_or_default().to_owned();
    let out = async {
        if c.get_bool("tried").unwrap_or(false) && is_return(&c) != b.back {
            return Err(
                "Another parcel has this number. Give a return a number of its own.".into(),
            );
        }
        if c.get_str("awb").is_ok_and(|a| !a.is_empty()) {
            let record = c.get_str("record").unwrap_or_default();
            if let Some(r) = records
                .get(w.org, MODULE, record)
                .await
                .map_err(|e| e.message)?
            {
                return Ok(parcel_json(&r));
            }
        }
        let mut api = api(ext, records, conn).await;
        let out = logged(
            records,
            conn,
            "book",
            go_on(&mut api, records, conn, w, &c, (&order, &b, source)),
        )
        .await;
        finish(ext, &records.db, conn, &api, &out).await?;
        out
    }
    .await;
    release(&records.db, &id).await;
    out
}

async fn go_on(
    api: &mut Api<'_>,
    records: &Records,
    conn: &Conn,
    w: &Whose<'_>,
    c: &Document,
    (order, b, source): (&str, &Booking, Option<&str>),
) -> Result<Value, String> {
    let db = &records.db;
    let id = c.get_str("_id").unwrap_or_default();
    let text = |k: &str| c.get_str(k).unwrap_or_default().to_owned();
    let mut made = crate::shiprocket::Order {
        order: text("orderId"),
        shipment: text("shipmentId"),
    };
    if made.order.is_empty() {
        let round = c.get_i32("round").unwrap_or(1);
        // After a cancelled parcel the same order gets a number of its own: the provider knows the old one.
        let number = if round > 1 {
            format!("{order}-{round}")
        } else {
            order.to_owned()
        };
        let mut found = None;
        if c.get_bool("tried").unwrap_or(false) {
            // The last try may have got through without us hearing of it.
            found = api.find(&number, b.back).await?;
            if let Some(f) = &found {
                let others = doc! { "_id": { "$ne": id }, "org": w.org, "orderId": &f.order };
                if claims(db)
                    .count_documents(others)
                    .await
                    .map_err(|e| e.to_string())?
                    > 0
                {
                    found = None;
                }
            }
        }
        made = if let Some(f) = found {
            f
        } else {
            let place = api.pickup(&b.pickup).await?;
            note(db, id, doc! { "tried": true, "back": b.back }).await?;
            if b.back {
                api.create_return(&number, &place, b).await?
            } else {
                api.create(&number, &place.name, b).await?
            }
        };
        note(
            db,
            id,
            doc! { "orderId": &made.order, "shipmentId": &made.shipment, "connection": &conn.id },
        )
        .await?;
    }
    let mut known = vec![
        ("order", json!(order)),
        ("direction", json!(if b.back { "return" } else { "out" })),
        ("portal", json!(w.portal)),
        ("requestedBy", json!(w.name)),
        ("provider", json!(conn.provider.name)),
        ("connection", json!(conn.id)),
        ("connectionName", json!(conn.name)),
        ("reference", json!(made.shipment)),
        ("weightKg", json!(b.parcel.weight)),
        ("cod", json!(b.cod)),
        ("currency", json!(CURRENCY)),
    ];
    let courier = match api.assign(&made.shipment, &b.courier, b.back).await {
        Ok(courier) => courier,
        Err(e) => {
            known.push(("status", json!("created")));
            known.push(("error", json!(crate::http::truncate(&e, 400))));
            keep(records, c, source, &known).await?;
            return Err(e);
        }
    };
    note(
        db,
        id,
        doc! { "awb": &courier.awb, "nextAt": expiry(ASK_AGAIN), "bookedAt": store::now() },
    )
    .await?;
    // The parcel is booked; without a pickup or a label it still is, and both can be asked for again.
    // A return is fetched without asking, and its courier may bring the label along.
    let (pickup, label) = if b.back {
        let label = api.label(&made.shipment).await;
        (Ok(String::new()), Ok(label.unwrap_or_default()))
    } else {
        (
            api.fetch(&made.shipment).await,
            api.label(&made.shipment).await,
        )
    };
    let missing: Vec<String> = [pickup.as_ref().err(), label.as_ref().err()]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    known.extend([
        ("status", json!("booked")),
        ("statusText", json!("Booked")),
        ("courier", json!(courier.name)),
        ("awb", json!(courier.awb)),
        (
            "trackingUrl",
            json!(format!(
                "https://shiprocket.co/tracking/{}",
                crate::storage::encode(&courier.awb)
            )),
        ),
        ("pickupAt", json!(pickup.unwrap_or_default())),
        ("labelUrl", json!(label.ok().filter(|l| !l.is_empty()))),
        ("bookedAt", json!(now_iso())),
        ("deliveredAt", Value::Null),
        ("eta", Value::Null),
        (
            "error",
            json!(crate::http::truncate(&missing.join(" "), 400)),
        ),
    ]);
    Ok(parcel_json(&keep(records, c, source, &known).await?))
}

/* ---------------------------- label, track, cancel ------------------------- */

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Label,
    Track,
    Cancel,
    /// Another try for a parcel that could not be delivered, with words for the courier.
    Retry(String),
    /// Such a parcel comes back to the shop.
    Return(String),
}

impl Act {
    pub fn read(text: &str) -> Option<Self> {
        match text {
            "label" => Some(Self::Label),
            "track" => Some(Self::Track),
            "cancel" => Some(Self::Cancel),
            "retry" => Some(Self::Retry("Please try again.".into())),
            "return" => Some(Self::Return("Please bring it back.".into())),
            _ => None,
        }
    }

    /// The same with what the portal wrote for the courier: a note, and the day it would like.
    fn saying(self, v: &Values) -> Self {
        let mut words = s(v, "note");
        let date = s(v, "date");
        if !date.is_empty() {
            words = format!("{words} Preferred day: {date}.");
        }
        let words = crate::http::truncate(words.trim(), 250);
        match self {
            Self::Retry(_) if !words.is_empty() => Self::Retry(words),
            Self::Return(_) if !words.is_empty() => Self::Return(words),
            other => other,
        }
    }
}

/// Does one thing with a booked parcel, at the connection it was booked through.
pub async fn act(
    ext: &Integrations,
    records: &Records,
    w: &Whose<'_>,
    order: &str,
    act: Act,
) -> Result<Value, String> {
    let c = claim(&records.db, w, order, false).await?;
    let id = c.get_str("_id").unwrap_or_default().to_owned();
    let out = async {
        let booked = c.get_str("orderId").is_ok_and(|o| !o.is_empty());
        let record = c.get_str("record").unwrap_or_default();
        let old = records
            .get(w.org, MODULE, record)
            .await
            .map_err(|e| e.message)?
            .filter(|_| booked)
            .ok_or("This order has no parcel that is on its way.")?;
        let at = c.get_str("connection").unwrap_or_default();
        let slot = Category::Shipping.id();
        let d = pick_named(records, w.org, w.portal, w.name, slot, at).await?;
        let conn = store::open(&ext.vault, &d)?;
        let mut api = api(ext, records, &conn).await;
        let purpose = match act {
            Act::Label => "label",
            Act::Track => "track",
            Act::Cancel => "cancel",
            Act::Retry(_) => "retry",
            Act::Return(_) => "return",
        };
        let todo = do_it(&mut api, records, &c, &old, act);
        let out = logged(records, &conn, purpose, todo).await;
        finish(ext, &records.db, &conn, &api, &out).await?;
        out
    }
    .await;
    release(&records.db, &id).await;
    out
}

async fn do_it(
    api: &mut Api<'_>,
    records: &Records,
    c: &Document,
    old: &RecordView,
    act: Act,
) -> Result<Value, String> {
    let db = &records.db;
    let id = c.get_str("_id").unwrap_or_default();
    let text = |k: &str| c.get_str(k).unwrap_or_default().to_owned();
    let was = s(&old.values, "status");
    match act {
        Act::Label => {
            let url = api.label(&text("shipmentId")).await?;
            let r = keep(
                records,
                c,
                None,
                &[("labelUrl", json!(url)), ("error", json!(""))],
            )
            .await?;
            Ok(parcel_json(&r))
        }
        Act::Retry(ref words) | Act::Return(ref words) => {
            let back = matches!(act, Act::Return(_));
            if back && is_return(c) {
                return Err("This parcel is a return: it is on its way to the shop.".into());
            }
            if was != "failed-delivery" {
                return Err(
                    "Only a parcel that could not be delivered is tried again or sent back.".into(),
                );
            }
            api.undelivered(&text("awb"), back, words).await?;
            let (status, said) = if back {
                ("returning", "Coming back to the shop")
            } else {
                ("in-transit", "The courier tries again")
            };
            let news = [
                ("status", json!(status)),
                ("statusText", json!(said)),
                ("error", json!("")),
            ];
            Ok(parcel_json(&keep(records, c, None, &news).await?))
        }
        Act::Cancel => {
            if rank(&was) >= 2 {
                return Err(
                    "The courier already has the parcel: it cannot be called back here.".into(),
                );
            }
            api.cancel(&text("orderId")).await?;
            let round = c.get_i32("round").unwrap_or(1) + 1;
            claims(db)
                .update_one(
                    doc! { "_id": id },
                    doc! { "$set": { "orderId": "", "shipmentId": "", "awb": "", "tried": false, "round": round },
                        "$unset": { "nextAt": "" } },
                )
                .await
                .map_err(|e| e.to_string())?;
            let done = [
                ("status", json!("cancelled")),
                ("statusText", json!("Cancelled")),
                ("error", json!("")),
            ];
            Ok(parcel_json(&keep(records, c, None, &done).await?))
        }
        Act::Track => {
            let t = api.track(&text("awb"), &text("shipmentId")).await?;
            let status = t
                .status
                .filter(|now| rank(&was) < 9 && rank(now) >= rank(&was))
                .unwrap_or(&was)
                .to_owned();
            let mut news = vec![("status", json!(status))];
            if !t.text.is_empty() {
                news.push(("statusText", json!(t.text)));
            }
            if !t.eta.is_empty() {
                news.push(("eta", json!(t.eta)));
            }
            if status == "delivered" && was != "delivered" {
                let at = t
                    .steps
                    .first()
                    .map(|s| s.at.clone())
                    .filter(|a| !a.is_empty());
                news.push(("deliveredAt", json!(at.unwrap_or_else(now_iso))));
            }
            let r = keep(records, c, None, &news).await?;
            if rank(&status) == 9 {
                let end = doc! { "$unset": { "nextAt": "" } };
                claims(db)
                    .update_one(doc! { "_id": id }, end)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let mut out = parcel_json(&r);
            out["steps"] = json!(t.steps);
            Ok(out)
        }
    }
}

/// The schedule: asks where the parcels on their way are.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let now = DateTime::now();
    let due: Vec<Document> = claims(&records.db)
        .find(doc! { "nextAt": { "$lte": now } })
        .sort(doc! { "nextAt": 1 })
        .limit(BATCH)
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    for c in &due {
        let text = |k: &str| c.get_str(k).unwrap_or_default();
        let id = text("_id");
        let long_ago = c.get_datetime("bookedAt").is_ok_and(|at| {
            now.timestamp_millis() - at.timestamp_millis() > FOLLOWED_DAYS * 86_400_000
        });
        if long_ago {
            let end = doc! { "$unset": { "nextAt": "" } };
            claims(&records.db)
                .update_one(doc! { "_id": id }, end)
                .await
                .map_err(|e| e.to_string())?;
            continue;
        }
        note(&records.db, id, doc! { "nextAt": expiry(ASK_AGAIN) }).await?;
        let w = Whose {
            org: text("org"),
            portal: text("portal"),
            name: text("portal"),
        };
        if let Err(e) = act(ext, records, &w, text("order"), Act::Track).await {
            tracing::debug!(org = w.org, error = %e, "asking where a parcel is failed");
        }
    }
    Ok(())
}

/* ---------------------------------- events --------------------------------- */

pub fn is_request(ev: &Envelope) -> bool {
    ev.kind == format!("{}.shipping-requests.created", ev.source)
}

/// Answers one request. The delivery log keeps who asked and how it ended, never whom the parcel goes to.
pub async fn on_request(
    ext: &Integrations,
    records: &Records,
    ev: &Envelope,
) -> Result<(), String> {
    let Some(values) = dispatch::queued(ev) else {
        return Ok(());
    };
    let source = source_ref(ev).ok_or("the event has no record id")?;
    let org = ev.org_id.as_str();
    let _turn = ext.asking.clone().acquire_owned().await;
    if records
        .find_by_source(org, dispatch::MODULE, &source)
        .await
        .map_err(|e| e.message)?
        .is_some()
    {
        return Ok(());
    }
    let name = catalog()
        .apps
        .iter()
        .find(|a| a.id == ev.source)
        .map_or(ev.source.as_str(), |a| a.name.as_str());
    let w = Whose {
        org,
        portal: &ev.source,
        name,
    };
    let kind = s(&values, "kind");
    let started = std::time::Instant::now();
    let mut via = (String::new(), String::new(), String::new());
    let outcome: Result<Value, String> = async {
        if dispatch::age_ms(ev) > STALE_MS {
            return Err("the request waited too long and was not done. Ask again.".into());
        }
        if let Some(todo) = Act::read(&kind) {
            return act(ext, records, &w, &order_of(&values)?, todo.saying(&values)).await;
        }
        if !["rates", "book", RETURN, PICKUP].contains(&kind.as_str()) {
            return Err(format!("Unknown kind of request \"{kind}\"."));
        }
        let d = pick(records, org, &ev.source, name, Category::Shipping.id()).await?;
        let conn = store::open(&ext.vault, &d)?;
        via = (
            conn.provider.name.clone(),
            conn.name.clone(),
            conn.id.clone(),
        );
        match kind.as_str() {
            "rates" => rates(ext, records, &conn, &values).await,
            PICKUP => register(ext, records, &conn, &values).await,
            _ => book(ext, records, &conn, &w, &values, Some(&source)).await,
        }
    }
    .await;
    let took = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let order = s(&values, if kind == PICKUP { "pickup" } else { "order" });
    let done = if outcome.is_ok() {
        "completed"
    } else {
        "failed"
    };
    let why = outcome
        .as_ref()
        .err()
        .map(|e| crate::http::truncate(e, 400));
    let mut delivery = Map::new();
    for (k, v) in [
        ("summary", json!(format!("Courier: {kind} {order}").trim())),
        ("channel", json!("shipping")),
        ("recipient", json!(order)),
        ("requestedBy", json!(name)),
        ("provider", json!(via.0)),
        ("connection", json!(via.1)),
        ("connectionId", json!(via.2)),
        ("durationMs", json!(took)),
        ("sentAt", json!(now_iso())),
        ("status", json!(done)),
        ("error", json!(why)),
    ] {
        delivery.insert(k.into(), v);
    }
    let back =
        json!({ "kind": kind, "status": done, "order": order, "data": outcome.ok(), "error": why });
    dispatch::reply(records, ev, ANSWER, &source, &kind, back).await?;
    let by = Actor {
        email: "integrations@events".into(),
        hops: ev.hops + 1,
    };
    records
        .create(org, dispatch::MODULE, &delivery, Some(source), &by)
        .await
        .map_err(|e| format!("{}: {:?}", e.message, e.extra))?;
    Ok(())
}

/* ----------------------------------- API ----------------------------------- */

/// An open connection to a courier.
pub async fn courier(ext: &Integrations, state: &AppState, org: &str, id: &str) -> ApiResult<Conn> {
    let (_, conn) = opened(ext, state, org, id).await?;
    if conn.provider.category != Category::Shipping {
        return Err(ApiError::bad_request("This is not a courier connection."));
    }
    Ok(conn)
}

async fn rates_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    health::testing(&state, &headers, &org, health::TESTING)?;
    let conn = courier(&ext, &state, &org, &id).await?;
    let out = rates(&ext, &state.records, &conn, &b).await;
    Ok(Json(out.map_err(ApiError::bad_request)?))
}

/// The same for a person or an agent, by the record of the parcel.
pub async fn act_on(
    ext: &Integrations,
    records: &Records,
    org: &str,
    id: &str,
    todo: Act,
) -> ApiResult<Value> {
    let r = records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such parcel."))?;
    let (portal, name) = (s(&r.values, "portal"), s(&r.values, "requestedBy"));
    let w = Whose {
        org,
        portal: &portal,
        name: &name,
    };
    act(ext, records, &w, &s(&r.values, "order"), todo)
        .await
        .map_err(ApiError::bad_request)
}

async fn act_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    health::testing(&state, &headers, &org, health::TESTING)?;
    let todo = Act::read(&action).ok_or_else(|| ApiError::not_found("No such action."))?;
    Ok(Json(act_on(&ext, &state.records, &org, &id, todo).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(v: Value) -> Values {
        v.as_object().unwrap().clone()
    }

    pub fn order() -> Value {
        json!({ "order": "A-1", "weightKg": "0.5", "orderDate": "2026-12-19T10:30:00Z",
            "to": { "name": "Asha Rao", "phone": "+91 98765 43210", "line1": "1 Main Road", "city": "Pune",
                "state": "Maharashtra", "postcode": "411001" },
            "items": "[{\"name\":\"Mug\",\"quantity\":2,\"price\":150.5}]" })
    }

    #[test]
    fn a_booking_is_read_or_says_what_is_missing() {
        let b = booking(&values(order()), false).unwrap();
        assert_eq!((b.value, b.cod, b.parcel.length), (301.0, 0.0, 10.0));
        assert_eq!(
            (b.date.as_str(), b.customer.country.as_str()),
            ("2026-12-19 10:30", "India")
        );
        assert_eq!(b.items[0].sku, "Mug");
        let e = booking(&values(order()), true).unwrap_err();
        assert_eq!(e, "The customer's name is missing.", "a return says `from`");
        for (path, bad, why) in [
            ("/weightKg", json!(0), "weight"),
            ("/weightKg", json!("heavy"), "weight"),
            ("/cod", json!(-1), "collects"),
            ("/to/name", json!(""), "name"),
            ("/to/phone", json!("12345"), "too few digits"),
            ("/to/line1", json!(" "), "address"),
            ("/to/postcode", json!("1"), "postcode"),
            ("/items", json!([]), "at least one item"),
        ] {
            let mut v = order();
            if path == "/cod" {
                v["cod"] = json!(0);
            }
            *v.pointer_mut(path).unwrap() = bad;
            let e = booking(&values(v), false).unwrap_err();
            assert!(e.contains(why), "{path}: {e}");
        }
        for bad in ["", "a b", "x".repeat(41).as_str()] {
            assert!(order_of(&values(json!({ "order": bad }))).is_err(), "{bad}");
        }
    }

    #[test]
    fn news_never_goes_back() {
        let steps = [
            "created",
            "booked",
            "picked-up",
            "in-transit",
            "returning",
            "delivered",
        ];
        assert!(steps.windows(2).all(|w| rank(w[0]) < rank(w[1])));
        assert_eq!(rank("failed-delivery"), rank("out-for-delivery"));
    }
}
