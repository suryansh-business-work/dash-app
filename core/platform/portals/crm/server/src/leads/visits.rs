//! The meetings and appointments a lead booked in the Bookings portal. The CRM keeps its own copy of the events
//! `bookings.bookings.*` and `bookings.outcomes.*` (no call into Bookings), so what was booked before the copy began is
//! not there. A booking belongs to every lead that has its email address.

use super::inbound::{exactly, leads_with, matching};
use super::{service, social};
use crate::rules::email_key;
use crate::sales::CONTACTS;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

/// One document per booking.
pub const COPIES: &str = "crm_bookings";
/// The results written after a meeting come through `joined::VISITS`.
pub const EVENT: &str = "bookings.bookings.*";
/// What is kept of a booking, as Bookings sends it.
const KEPT: [&str; 6] = ["number", "what", "name", "kind", "startsAt", "status"];
/// The most bookings one answer lists.
const MOST: i64 = 100;
/// Who a contact made from a booking is by.
const BOOKED: &str = "booking";
/// The most of a result's note that is kept.
const NOTE: usize = 300;

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, COPIES)
        .create_index(
            mongodb::IndexModel::builder()
                .keys(doc! { "org": 1, "email": 1, "startsAt": -1 })
                .build(),
        )
        .await?;
    Ok(())
}

/// Keeps the CRM's copy of a booking, and of the result written after it, up to date. Other events are ignored.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let copies = store::coll(&records.db, COPIES);
    let done = if let Some(what) = ev.kind.strip_prefix("bookings.bookings.") {
        let Some(id) = ev.data["id"].as_str() else {
            return Ok(());
        };
        let key = doc! { "_id": format!("{}:{id}", ev.org_id) };
        if what == "deleted" {
            copies.delete_one(key).await.map(|_| ())
        } else {
            let mut set = doc! {
                "org": &ev.org_id, "email": social::vs(v, "email").trim().to_lowercase(),
                "guests": v.get("guests").and_then(Value::as_f64).unwrap_or(0.0), "updatedAt": DateTime::now(),
            };
            for k in KEPT {
                set.insert(k, social::vs(v, k));
            }
            let kept = copies
                .update_one(key, doc! { "$set": set })
                .upsert(true)
                .await
                .map(|_| ());
            if kept.is_ok() && what == "created" {
                newcomer(records, &ev.org_id, id, v)
                    .await
                    .map_err(|e| e.message)?;
            }
            kept
        }
    } else if matches!(
        ev.kind.as_str(),
        "bookings.outcomes.created" | "bookings.outcomes.updated"
    ) {
        let booking = social::vs(v, "booking");
        let key = doc! { "_id": format!("{}:{booking}", ev.org_id) };
        let note: String = social::vs(v, "note").chars().take(NOTE).collect();
        let set = doc! { "result": social::vs(v, "result"), "resultNote": note, "decidedBy": social::vs(v, "decidedBy") };
        copies
            .update_one(key, doc! { "$set": set })
            .await
            .map(|_| ())
    } else {
        return Ok(());
    };
    done.map_err(|e| e.to_string())
}

/// Somebody nobody knew booked an appointment: they become a contact. Who comes to an event is not asked for a talk.
async fn newcomer(
    records: &Records,
    org: &str,
    id: &str,
    v: &Map<String, Value>,
) -> Result<(), ApiError> {
    let of = |k: &str| social::vs(v, k).trim().to_owned();
    let Some(email) = email_key(&of("email")).filter(|_| of("kind") == "service") else {
        return Ok(());
    };
    let by = exactly(&email);
    let by = doc! { "$or": [{ "values.email": by.clone() }, { "values.moreEmails": by }] };
    if !matching(records, org, CONTACTS, by).await?.is_empty()
        || !leads_with(records, org, &email).await?.is_empty()
    {
        return Ok(());
    }
    let name = if of("name").is_empty() {
        email.clone()
    } else {
        of("name")
    };
    let mut values = Map::from_iter([
        ("name".to_owned(), json!(name)),
        ("email".to_owned(), json!(email)),
        ("notes".to_owned(), json!(format!("Booked: {}", of("what")))),
        ("origin".to_owned(), json!("Booking")),
    ]);
    if !of("phone").is_empty() {
        values.insert("phone".into(), json!(of("phone")));
    }
    let from = Some(format!("bookings.bookings:{id}"));
    records
        .create(org, CONTACTS, &values, from, &Actor::person(BOOKED))
        .await?;
    Ok(())
}

fn shown(d: &Document) -> Value {
    let text = |k: &str| d.get_str(k).unwrap_or_default();
    json!({
        "id": d.get_str("_id").unwrap_or_default().split_once(':').map_or("", |(_, id)| id),
        "number": text("number"), "what": text("what"), "kind": text("kind"), "startsAt": text("startsAt"), "status": text("status"),
        "guests": d.get_f64("guests").unwrap_or(0.0), "result": text("result"), "resultNote": text("resultNote"), "decidedBy": text("decidedBy"),
    })
}

/// The bookings made with the email addresses of a lead, the latest start first, with how many are still to come.
pub async fn of_lead(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let lead = service::lead(records, org, id).await?;
    let emails = social::keys_of(&lead.id, &lead.values).emails;
    if emails.is_empty() {
        return Ok(json!({ "items": [], "total": 0, "upcoming": 0 }));
    }
    let found: Vec<Document> = store::coll(&records.db, COPIES)
        .find(doc! { "org": org, "email": { "$in": emails } })
        .sort(doc! { "startsAt": -1 })
        .limit(MOST)
        .await?
        .try_collect()
        .await?;
    let now = store::now_iso();
    let live = |d: &Document| matches!(d.get_str("status"), Ok("pending" | "confirmed"));
    let upcoming = found
        .iter()
        .filter(|d| live(d) && d.get_str("startsAt").unwrap_or_default() > now.as_str())
        .count();
    Ok(
        json!({ "items": found.iter().map(shown).collect::<Vec<_>>(), "total": found.len(), "upcoming": upcoming }),
    )
}
