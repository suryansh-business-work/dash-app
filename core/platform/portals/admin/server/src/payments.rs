//! What a person paid. Finance keeps the payments; Admin hears them (`finance.payments.*`) and keeps a small copy in
//! `_member_payments`, apart from the records: who, how much, how it stands and how much went back. Each event carries the
//! whole payment, so the same one again changes nothing, and one that comes late never replaces a newer one. A deleted
//! payment stays as an empty line, so that late news does not bring it back.
//!
//! Only the person themselves and owners and admins see it (an admin limited to places: of the people of their places).

use crate::contact::is_duplicate;
use crate::people::Caller;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use mongodb::bson::{Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

const ROWS: &str = "_member_payments";
const PAYMENTS: &str = "finance.payments.";
/// The payments whose money came in, whatever went back later, as Finance counts them.
const RECEIVED: [&str; 3] = ["success", "partially-refunded", "refunded"];
const SIZES: [i64; 4] = [10, 25, 50, 100];

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/o/{org}/admin/members/{email}/payments",
        get(payments_route),
    )
}

pub fn binding() -> String {
    format!("{PAYMENTS}*")
}

fn rows(records: &Records) -> Collection<Document> {
    records.db.collection(ROWS)
}

pub async fn ensure(records: &Records) -> ApiResult<()> {
    let person = IndexModel::builder()
        .keys(doc! { "orgId": 1, "email": 1, "on": -1 })
        .build();
    rows(records).create_index(person).await?;
    Ok(())
}

fn cents(amount: f64) -> f64 {
    (amount * 100.0).round() / 100.0
}

/// The line kept of a payment; `email` is the address Finance has.
fn line(v: &Value, happened: &str) -> Document {
    let text = |k: &str| v[k].as_str().unwrap_or_default().trim();
    let amount = |k: &str| cents(v[k].as_f64().unwrap_or_default().max(0.0));
    let (total, status) = (amount("total"), text("status"));
    let refunded = match (amount("refundedAmount"), status) {
        (none, "refunded") if none <= 0.0 => total,
        (back, _) => back,
    };
    let on = Some(text("paidAt")).filter(|t| !t.is_empty());
    doc! {
        "told": text("customerEmail").to_lowercase(), "reference": text("reference"), "about": text("description"),
        "method": text("method"), "status": status, "total": total, "refunded": refunded, "on": on.unwrap_or(happened),
    }
}

/// Finance made, changed, deleted or brought back a payment. False when the event is about something else.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    if ev.source != "finance" || !ev.kind.starts_with(PAYMENTS) {
        return Ok(false);
    }
    let id = ev.data["id"].as_str().unwrap_or_default();
    if id.is_empty() || ev.org_id.is_empty() {
        return Ok(true);
    }
    let key = format!("{}|{id}", ev.org_id);
    let now = rows(records)
        .find_one(doc! { "_id": &key })
        .await?
        .unwrap_or_default();
    let change = if ev.kind.ends_with(".deleted") {
        let gone = doc! { "email": "", "told": "", "reference": "", "about": "", "method": "", "status": "", "on": "" };
        doc! { "$set": { "orgId": &ev.org_id, "at": &ev.occurred_at }, "$unset": gone }
    } else {
        let mut set = line(&ev.data["values"], &ev.occurred_at);
        let told = set.get_str("told").unwrap_or_default().to_owned();
        // Somebody whose address changed keeps the payments Finance still has under the old one.
        let same = now.get_str("told").is_ok_and(|t| t == told);
        let email = now.get_str("email").ok().filter(|_| same).unwrap_or(&told);
        set.insert("email", email);
        set.insert("orgId", &ev.org_id);
        set.insert("at", &ev.occurred_at);
        doc! { "$set": set }
    };
    // Written only over older news: with a newer line there, the upsert finds nothing and hits the id that is taken.
    let older = doc! { "_id": &key, "at": { "$lte": &ev.occurred_at } };
    match rows(records).update_one(older, change).upsert(true).await {
        Err(e) if !is_duplicate(&e) => Err(e.into()),
        _ => Ok(true),
    }
}

/// The payments of `from` belong to `to` now.
pub async fn rename(records: &Records, org: &str, from: &str, to: &str) -> ApiResult<()> {
    rows(records)
        .update_many(
            doc! { "orgId": org, "email": from },
            doc! { "$set": { "email": to } },
        )
        .await?;
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Page {
    pub page: i64,
    /// 10, 25, 50 or 100; left out, 25.
    pub page_size: i64,
}

/// The totals of a person and a page of their payments, the newest first.
pub async fn read(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    look: &Page,
) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    if email.is_empty() || (email != who.email && !who.rank.manages()) {
        return Err(ApiError::not_found(
            "This person is not in the organization.",
        ));
    }
    who.must_see(records, org, &email).await?;
    let theirs = doc! { "orgId": org, "email": &email };
    let mut received = theirs.clone();
    received.insert("status", doc! { "$in": RECEIVED.to_vec() });
    let back = doc! { "$cond": [{ "$gt": ["$refunded", 0] }, 1_i64, 0_i64] };
    let sums = doc! { "_id": null, "count": { "$sum": 1_i64 }, "total": { "$sum": "$total" },
    "refunds": { "$sum": back }, "refunded": { "$sum": "$refunded" } };
    let mut found = rows(records)
        .aggregate([doc! { "$match": received }, doc! { "$group": sums }])
        .await?;
    let sum = if found.advance().await? {
        found.deserialize_current()?
    } else {
        Document::new()
    };
    let count = |k: &str| sum.get_i64(k).unwrap_or_default();
    let amount = |k: &str| cents(sum.get_f64(k).unwrap_or_default());
    let size = if SIZES.contains(&look.page_size) {
        look.page_size
    } else {
        25
    };
    let skip = (look.page.clamp(1, 10_000) - 1) * size;
    let mut found = rows(records)
        .find(theirs.clone())
        .sort(doc! { "on": -1, "_id": -1 })
        .skip(skip.unsigned_abs())
        .limit(size)
        .await?;
    let mut items = Vec::new();
    while found.advance().await? {
        items.push(view(&found.deserialize_current()?));
    }
    let total = rows(records).count_documents(theirs).await?;
    Ok(json!({
        "email": email, "currency": records.currency(org),
        "paid": { "count": count("count"), "total": amount("total") },
        "refunded": { "count": count("refunds"), "total": amount("refunded") },
        "kept": cents(amount("total") - amount("refunded")),
        "items": items, "total": total,
    }))
}

fn view(d: &Document) -> Value {
    let text = |k: &str| d.get_str(k).unwrap_or_default();
    let amount = |k: &str| d.get_f64(k).unwrap_or_default();
    let id = text("_id").rsplit('|').next().unwrap_or_default();
    json!({ "id": id, "reference": text("reference"), "about": text("about"), "method": text("method"), "status": text("status"),
        "on": text("on"), "total": amount("total"), "refunded": amount("refunded") })
}

/// All of them for "Download my data".
pub async fn all(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Value>> {
    let mut found = rows(records)
        .find(doc! { "orgId": org, "email": email })
        .sort(doc! { "on": -1, "_id": -1 })
        .await?;
    let mut items = Vec::new();
    while found.advance().await? {
        items.push(view(&found.deserialize_current()?));
    }
    Ok(items)
}

async fn payments_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Query(look): Query<Page>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(read(&state.records, &org, &who, &email, &look).await?))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn keeps_what_a_page_needs_of_a_payment() {
        let at = "2026-12-10T10:00:00.000Z";
        let paid = json!({ "customerEmail": " Asha@Acme.com ", "total": 100.129, "status": "partially-refunded", "refundedAmount": 40,
            "paidAt": "2026-12-09T08:00:00Z", "gatewayPaymentId": "pay_1", "notes": "Private" });
        let d = line(&paid, at);
        assert_eq!(d.get_str("told"), Ok("asha@acme.com"));
        assert_eq!(d.get_str("on"), Ok("2026-12-09T08:00:00Z"));
        assert_eq!(
            (d.get_f64("total"), d.get_f64("refunded")),
            (Ok(100.13), Ok(40.0))
        );
        assert!(!d.to_string().contains("Private") && !d.to_string().contains("pay_1"));
        // Refunded without an amount is refunded in full; no day of payment: the day it was told.
        let back = line(&json!({ "total": 50, "status": "refunded" }), at);
        assert_eq!(
            (back.get_f64("refunded"), back.get_str("on")),
            (Ok(50.0), Ok(at))
        );
        let odd = line(&json!({ "total": -5, "status": "failed" }), at);
        assert_eq!(
            (odd.get_f64("total"), odd.get_f64("refunded")),
            (Ok(0.0), Ok(0.0))
        );
    }
}
