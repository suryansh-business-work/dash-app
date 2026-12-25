//! The phone number of a customer by their email address, for a happening that only says the address (a refund, a
//! payout). The Customers portal says both of each customer; a number is kept here only as long as the customer is
//! there and gets messages on WhatsApp.

use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::Value;

/// One row per customer with an address and a number: `_id` is `<org>|<customer>`.
const PHONES: &str = "_phones";
/// Deleting needs no word of its own beyond the id.
pub const EVENTS: [&str; 3] = [
    "customers.customers.created",
    "customers.customers.updated",
    "customers.customers.deleted",
];

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(PHONES)
}

pub async fn ensure(records: &Records) -> Result<(), String> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "email": 1, "at": -1 })
        .build();
    let made = rows(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// A customer was written: what is known of their number follows.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    if id.is_empty() || ev.source != "customers" {
        return Ok(());
    }
    let key = doc! { "_id": format!("{}|{id}", ev.org_id) };
    let v = &ev.data["values"];
    let word = |k: &str| v[k].as_str().unwrap_or_default().trim().to_owned();
    let (email, phone) = (word("email").to_lowercase(), word("phone"));
    let gone = ev.kind.ends_with(".deleted") || v["whatsapp"] == Value::Bool(false);
    if gone || email.is_empty() || phone.is_empty() {
        rows(records).delete_one(key).await?;
        return Ok(());
    }
    let row = doc! { "orgId": &ev.org_id, "email": email, "phone": phone, "at": DateTime::now() };
    rows(records).replace_one(key, row).upsert(true).await?;
    Ok(())
}

/// The number of the customer with this address, the one written last; empty when nobody is known.
pub async fn of(records: &Records, org: &str, email: &str) -> ApiResult<String> {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return Ok(String::new());
    }
    let row = rows(records)
        .find_one(doc! { "orgId": org, "email": email })
        .sort(doc! { "at": -1 })
        .await?;
    Ok(row
        .and_then(|r| r.get_str("phone").ok().map(str::to_owned))
        .unwrap_or_default())
}
