//! What the Bookings portal tells this one. People book online there; a confirmed booking of a service with the same name
//! as one of the salon's becomes an appointment here, with the team member whose email the booked person has. Moving and
//! cancelling follow. Bookings hears `salon.visits.*` in return and keeps those hours free of online bookings.

use crate::diary::{self, From, LOCK, NewClient, OPEN, Placed};
use crate::kit::{Get, Values, find, locked, ms, patch, stamp, vals};
use crate::shop::{Shop, on};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::json;

pub const HEARD: [&str; 4] = [
    "bookings.bookings.created",
    "bookings.bookings.updated",
    "bookings.resources.created",
    "bookings.resources.updated",
];
/// The email of each person of the Bookings portal.
const PEOPLE: &str = "_salon_online_people";

pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    let v = vals(ev.data["values"].clone());
    let id = ev.data["id"].as_str().unwrap_or_default();
    let done = match ev.kind.as_str() {
        "bookings.resources.created" | "bookings.resources.updated" => {
            person(records, &ev.org_id, id, v.s("email")).await
        }
        "bookings.bookings.created" | "bookings.bookings.updated" if v.s("kind") == "service" => {
            let who = Actor {
                email: "system@salon".into(),
                hops: ev.hops + 1,
            };
            booking(records, &ev.org_id, id, &v, &who).await
        }
        _ => Ok(()),
    };
    done.map_err(|e| e.message)
}

async fn person(records: &Records, org: &str, id: &str, email: &str) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(PEOPLE)
        .update_one(
            doc! { "_id": format!("{org}/{id}") },
            doc! { "$set": { "email": email.to_lowercase() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

async fn booking(records: &Records, org: &str, id: &str, v: &Values, who: &Actor) -> ApiResult<()> {
    locked(records, org, LOCK, async {
        let known = find(records, org, "appointments", json!({ "bookingId": id })).await?;
        match (known.first(), v.s("status")) {
            (Some(a), "cancelled" | "no-show") if OPEN.contains(&a.s("status")) => {
                for l in diary::lines(records, org, &a.id).await? {
                    let gone = vals(json!({ "status": "cancelled" }));
                    patch(records, org, "visits", &l.id, &gone, who).await?;
                }
                let gone =
                    json!({ "status": v.s("status"), "due": 0, "cancelReason": "Changed online" });
                patch(records, org, "appointments", &a.id, &vals(gone), who).await?;
            }
            (Some(a), "confirmed") if OPEN.contains(&a.s("status")) => {
                follow(records, org, a, v, who).await?;
            }
            (None, "confirmed") => make(records, org, id, v, who).await?,
            _ => {}
        }
        Ok(())
    })
    .await
}

/// A booking moved online: the appointment moves by the same time.
async fn follow(
    records: &Records,
    org: &str,
    a: &RecordView,
    v: &Values,
    who: &Actor,
) -> ApiResult<()> {
    let (Some(was), Some(now)) = (ms(a.s("startsAt")), ms(v.s("startsAt"))) else {
        return Ok(());
    };
    if was == now {
        return Ok(());
    }
    let later = |r: &RecordView, keys: &[&str]| -> Values {
        keys.iter()
            .filter_map(|k| Some(((*k).to_owned(), json!(stamp(ms(r.s(k))? + now - was)))))
            .collect()
    };
    for l in diary::lines(records, org, &a.id).await? {
        let moved = later(&l, &["startsAt", "endsAt", "busyUntil"]);
        patch(records, org, "visits", &l.id, &moved, who).await?;
    }
    let mut moved = later(a, &["startsAt", "endsAt"]);
    moved.insert("reminded".into(), json!(false));
    patch(records, org, "appointments", &a.id, &moved, who).await?;
    Ok(())
}

/// Bookings already gave the time away, so it is taken here whatever the diary says.
async fn make(records: &Records, org: &str, id: &str, v: &Values, who: &Actor) -> ApiResult<()> {
    let shop = Shop::load(records, org).await?;
    let name = v.s("what").trim().to_lowercase();
    let mut services = shop.services.values().filter(|s| on(s));
    let Some(service) = services.find(|s| s.s("name").trim().to_lowercase() == name) else {
        return Ok(());
    };
    let key = format!("{org}/{}", v.s("resource"));
    let known = records
        .db
        .collection::<Document>(PEOPLE)
        .find_one(doc! { "_id": key })
        .await?;
    let email = known
        .as_ref()
        .and_then(|d| d.get_str("email").ok())
        .unwrap_or_default();
    let able = |p: &&RecordView| shop.does(p, service, p.s("branch"));
    let chosen = shop
        .staff
        .iter()
        .filter(able)
        .find(|p| !email.is_empty() && p.s("email").eq_ignore_ascii_case(email));
    let (Some(p), Some(from)) = (
        chosen.or_else(|| shop.staff.iter().find(able)),
        ms(v.s("startsAt")),
    ) else {
        return Ok(());
    };
    let (price, minutes) = shop.price(service, p);
    let until = ms(v.s("endsAt")).unwrap_or(from + minutes * 60_000);
    let placed = Placed {
        service: service.id.clone(),
        staff: p.id.clone(),
        from,
        until,
        busy_until: until,
        price,
    };
    let new = NewClient {
        name: v.s("name").to_owned(),
        phone: v.s("phone").to_owned(),
        email: v.s("email").to_owned(),
    };
    // Without a phone there is nobody to keep as a client; the booking stays in Bookings.
    if new.phone.is_empty() {
        return Ok(());
    }
    let client = diary::client_of(records, org, "", Some(&new), who).await?;
    let from = From {
        booked_by: "online",
        booking: id,
    };
    let branch = p.s("branch").to_owned();
    diary::write(
        records,
        org,
        &shop,
        &client,
        &branch,
        &[placed],
        v.s("note"),
        &from,
        who,
    )
    .await?;
    Ok(())
}
