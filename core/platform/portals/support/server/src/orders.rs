//! What a customer bought in the shop, beside what they asked: a small copy of each order the Ecommerce portal tells
//! about, found again by the customer's email or phone number. Orders from before Support heard of them come in when
//! they change. Test orders are left out.

use crate::rules::{number, text};
use mongodb::bson::{Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

pub const DELETED: &str = "ecomm.orders.deleted";
const ORDERS: &str = "support_orders";
/// The orders one customer's page shows, latest first.
const MOST: i64 = 20;

fn orders(records: &Records) -> Collection<Document> {
    records.db.collection(ORDERS)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let by = |key: &str| {
        IndexModel::builder()
            .keys(doc! { "orgId": 1, key: 1, "at": -1 })
            .build()
    };
    let coll = orders(records);
    let made = coll.create_indexes([by("email"), by("tail")]).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// The last ten digits of a number, as its orders are found by; empty under six digits.
fn tail(phone: &str) -> String {
    let digits: Vec<char> = phone.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 6 {
        return String::new();
    }
    digits[digits.len().saturating_sub(10)..].iter().collect()
}

/// Keeps the copy of the order `ev` is about. An event that comes late never undoes a newer one.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let Some(id) = ev.data["id"].as_str().filter(|i| !i.is_empty()) else {
        return Ok(());
    };
    let key = doc! { "_id": format!("{}:{id}", ev.org_id) };
    if ev.kind == DELETED || v.get("test") == Some(&json!(true)) {
        orders(records).delete_one(key).await?;
        return Ok(());
    }
    let is = |k: &str| text(v, k).unwrap_or_default();
    let what: String = is("items").chars().take(300).collect();
    let told = &ev.occurred_at;
    let set = doc! {
        "email": is("email").to_lowercase(), "tail": tail(&is("phone")), "number": is("number"),
        "status": is("status"), "payment": is("paymentStatus"), "total": number(v, "total"), "items": what, "told": told,
    };
    // An order is told as soon as it is made, so the first word of it gives its time.
    let first = doc! { "orgId": &ev.org_id, "at": told };
    let made = orders(records)
        .update_one(key.clone(), doc! { "$setOnInsert": first })
        .upsert(true)
        .await;
    if let Err(e) = made
        && !crate::inbox::duplicate(&e)
    {
        return Err(e.into());
    }
    let mut older = key;
    older.insert("told", doc! { "$not": { "$gt": told } });
    orders(records)
        .update_one(older, doc! { "$set": set })
        .await?;
    Ok(())
}

/// The latest orders of whoever has `email` or `phone`.
pub async fn of(records: &Records, org: &str, email: &str, phone: &str) -> ApiResult<Vec<Value>> {
    let mut or = Vec::new();
    if !email.is_empty() {
        or.push(doc! { "email": email.to_lowercase() });
    }
    let tail = tail(phone);
    if !tail.is_empty() {
        or.push(doc! { "tail": tail });
    }
    let mut rows = orders(records)
        .find(doc! { "orgId": org, "$or": or })
        .sort(doc! { "at": -1, "_id": -1 })
        .limit(MOST)
        .await?;
    let mut found = Vec::new();
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let is = |k: &str| d.get_str(k).unwrap_or_default();
        found.push(json!({
            "number": is("number"), "status": is("status"), "payment": is("payment"), "total": d.get_f64("total").ok(),
            "items": is("items"), "at": is("at"),
        }));
    }
    Ok(found)
}
