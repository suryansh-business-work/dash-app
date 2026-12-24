//! Delivery jobs: one pickup or more, then the drops. They come from the team, from other portals (an accepted delivery of
//! Dine) and from outside through the Developers API ([`crate::hear`]); all of them live by the same rules.

use crate::kit::{
    Get, conflict, find, invalid, locked, ms, must, next_in, now_ms, patch, random_code, stamp,
    vals,
};
use crate::price::{self, Fare};
use crate::{dispatch, notify, settings};
use mongodb::bson::{Document, doc};
use portal_engine::config::portal_url;
use portal_engine::customer::six_digits;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// The statuses of a job that is not over.
pub const LIVE: [&str; 4] = ["new", "offered", "assigned", "picked-up"];
/// The code of each drop. It is kept apart from the stop, so that no rider reads it in a list.
pub const CODES: &str = "_fleet_codes";

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewStop {
    /// pickup or drop. The first stop is a pickup.
    pub kind: String,
    /// The person or shop there.
    pub name: String,
    pub phone: String,
    pub address: String,
    pub pincode: String,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    /// For the rider: the blue gate.
    pub note: String,
    /// Cash to collect there.
    pub cod: f64,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewJob {
    /// The sender's own id or number.
    pub reference: String,
    /// The customer; empty for who is at the last drop.
    pub customer_name: String,
    pub phone: String,
    pub email: String,
    /// bike, cycle, car, van or walk; empty for any.
    pub vehicle: String,
    pub note: String,
    /// When it should be there, RFC 3339.
    pub due_at: String,
    pub stops: Vec<NewStop>,
}

/// Which portal a job comes from, and its record there; empty for the team.
#[derive(Debug, Clone, Copy, Default)]
pub struct Source<'a> {
    pub portal: &'a str,
    pub record: &'a str,
    /// Its goods are packed.
    pub ready: bool,
}

fn check(j: &NewJob) -> ApiResult<()> {
    let wrong = |why: String| Err(invalid("stops", why));
    if !(2..=30).contains(&j.stops.len()) {
        return wrong("Use 2 to 30 stops: a pickup, then the drops.".into());
    }
    if j.stops[0].kind != "pickup" || !j.stops.iter().any(|s| s.kind == "drop") {
        return wrong("Start with a pickup and add a drop.".into());
    }
    for (i, s) in j.stops.iter().enumerate() {
        let n = i + 1;
        if !["pickup", "drop"].contains(&s.kind.as_str()) {
            return wrong(format!("Stop {n}: choose pickup or drop."));
        }
        if s.name.trim().is_empty() || s.name.chars().count() > 200 {
            return wrong(format!("Stop {n}: write who is there."));
        }
        if s.address.trim().is_empty() || s.address.chars().count() > 500 {
            return wrong(format!("Stop {n}: write the address."));
        }
        let placed = match (s.lat, s.lng) {
            (None, None) => true,
            (Some(lat), Some(lng)) => lat.abs() <= 90.0 && lng.abs() <= 180.0,
            _ => false,
        };
        if !placed {
            return wrong(format!("Stop {n}: give both latitude and longitude."));
        }
        if !(0.0..=1e7).contains(&s.cod) || (s.cod > 0.0 && s.kind == "pickup") {
            return wrong(format!("Stop {n}: cash is collected at a drop."));
        }
        if s.note.chars().count() > 500 {
            return wrong(format!("Stop {n}: a note has up to 500 letters."));
        }
    }
    if !j.email.is_empty() && !is_email(&j.email) {
        return Err(invalid("email", "Enter an email address."));
    }
    if !j.due_at.is_empty() && ms(&j.due_at).is_none() {
        return Err(invalid("dueAt", "Use a time such as 2026-12-24T18:30:00Z."));
    }
    for (field, text, most) in [("note", &j.note, 500), ("reference", &j.reference, 200)] {
        if text.chars().count() > most {
            return Err(invalid(field, format!("Use up to {most} letters.")));
        }
    }
    Ok(())
}

/// What a delivery would cost and how long it takes.
pub async fn quote(records: &Records, org: &str, j: &NewJob) -> ApiResult<Value> {
    let f = priced(records, org, j).await?;
    Ok(
        json!({ "zone": f.zone_name, "outside": f.outside, "km": f.km, "price": f.price, "minutes": price::minutes(f.km, j.stops.len()) }),
    )
}

async fn priced(records: &Records, org: &str, j: &NewJob) -> ApiResult<Fare> {
    check(j)?;
    let vehicles = records.offered(org, "riders", "vehicle");
    if !j.vehicle.is_empty() && !vehicles.iter().any(|(v, _)| *v == j.vehicle) {
        return Err(invalid("vehicle", "Choose a vehicle of the list."));
    }
    price::fare(records, org, &j.stops, &j.vehicle).await
}

/// The job of another portal's record, if there is one.
pub async fn of(records: &Records, org: &str, s: Source<'_>) -> ApiResult<Option<RecordView>> {
    let mine = json!({ "portal": s.portal, "record": s.record });
    Ok(find(records, org, "jobs", mine).await?.into_iter().next())
}

/// A new job. Another portal's record gets one job only, however often it asks.
pub async fn create(
    records: &Records,
    org: &str,
    j: &NewJob,
    from: Source<'_>,
    who: &Actor,
) -> ApiResult<RecordView> {
    let f = priced(records, org, j).await?;
    // Another portal already took the order: the team sees that it lies outside.
    if f.outside && from.portal != "dine" {
        return Err(invalid("stops", "This place lies outside your zones."));
    }
    let key = format!("from:{}:{}", from.portal, from.record);
    let work = async {
        if !from.record.is_empty()
            && let Some(old) = of(records, org, from).await?
        {
            return Ok((old, false));
        }
        write(records, org, j, &f, from, who)
            .await
            .map(|r| (r, true))
    };
    let (job, fresh) = if from.record.is_empty() {
        work.await?
    } else {
        locked(records, org, &key, work).await?
    };
    if fresh && settings::load(records, org).await?.auto_offer {
        dispatch::offer(records, org, &job.id).await?;
    }
    must(records, org, "jobs", &job.id).await
}

async fn write(
    records: &Records,
    org: &str,
    j: &NewJob,
    f: &Fare,
    from: Source<'_>,
    who: &Actor,
) -> ApiResult<RecordView> {
    let last = &j.stops[j.stops.len() - 1];
    let or = |own: &str, theirs: &str| {
        if own.trim().is_empty() {
            theirs.trim().to_owned()
        } else {
            own.trim().to_owned()
        }
    };
    let cod: f64 = j.stops.iter().map(|s| s.cod).sum();
    let number = format!("J{}", 1000 + next_in(records, org, "jobs").await?);
    let track = format!("{}/t/{org}/{}", portal_url("fleet"), random_code(16));
    let v = vals(json!({
        "number": number, "status": "new", "portal": from.portal, "record": from.record, "reference": j.reference.trim(),
        "customerName": or(&j.customer_name, &last.name), "phone": or(&j.phone, &last.phone), "email": j.email.trim(), "vehicle": j.vehicle,
        "zone": Some(&f.zone).filter(|z| !z.is_empty()), "stops": j.stops.len(), "stopsDone": 0, "km": f.km, "price": f.price, "cod": cod,
        "collected": 0, "note": j.note.trim(), "dueAt": ms(&j.due_at).map(stamp), "ready": from.portal != "dine" || from.ready, "late": false, "trackUrl": track,
    }));
    let job = records.create(org, "jobs", &v, None, who).await?;
    for (i, s) in j.stops.iter().enumerate() {
        let v = vals(json!({
            "name": s.name.trim(), "job": job.id, "position": i + 1, "kind": s.kind, "phone": s.phone.trim(), "address": s.address.trim(), "pincode": s.pincode.trim(),
            "lat": s.lat, "lng": s.lng, "note": s.note.trim(), "cod": s.cod, "collected": 0, "status": "waiting",
        }));
        let stop = records.create(org, "stops", &v, None, who).await?;
        if s.kind == "drop" {
            let code =
                doc! { "_id": &stop.id, "orgId": org, "code": &six_digits()[..4], "tries": 0 };
            let codes = records.db.collection::<Document>(CODES);
            codes.insert_one(code).await?;
        }
    }
    Ok(job)
}

pub async fn stops(records: &Records, org: &str, job: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = find(records, org, "stops", json!({ "job": job })).await?;
    all.sort_by(|a, b| a.f("position").total_cmp(&b.f("position")));
    Ok(all)
}

pub async fn code(records: &Records, stop: &str) -> ApiResult<Option<Document>> {
    let codes = records.db.collection::<Document>(CODES);
    Ok(codes.find_one(doc! { "_id": stop }).await?)
}

/// A job with its stops and offers; owners and admins also see the codes of the drops.
pub async fn page(records: &Records, org: &str, id: &str, boss: bool) -> ApiResult<Value> {
    let job = must(records, org, "jobs", id).await?;
    let mut all = vec![];
    for s in stops(records, org, id).await? {
        let mut one = s.json();
        if boss && let Some(c) = code(records, &s.id).await? {
            one["code"] = json!(c.get_str("code").unwrap_or_default());
        }
        all.push(one);
    }
    let offers = find(records, org, "offers", json!({ "job": id })).await?;
    let offers: Vec<Value> = offers.iter().map(RecordView::json).collect();
    Ok(json!({ "job": job.json(), "stops": all, "offers": offers }))
}

/// Jobs under way, those closed in the last twelve hours, and the riders with what they do.
pub async fn board(records: &Records, org: &str) -> ApiResult<Value> {
    let live = find(records, org, "jobs", json!({ "status": { "$in": LIVE } })).await?;
    let since = json!({ "closedAt": { "$gte": stamp(now_ms() - 12 * 3_600_000) } });
    let mut done = find(records, org, "jobs", since).await?;
    done.reverse();
    let riders = find(
        records,
        org,
        "riders",
        json!({ "active": { "$ne": false } }),
    )
    .await?;
    let riders: Vec<Value> = riders
        .iter()
        .map(|r| {
            let mine = live.iter().filter(|j| j.s("rider") == r.id).count();
            json!({ "id": r.id, "name": r.s("name"), "phone": r.s("phone"), "vehicle": r.s("vehicle"), "duty": r.s("duty"), "seenAt": r.s("seenAt"),
                "lat": r.values.get("lat"), "lng": r.values.get("lng"), "cash": r.f("cash"), "rating": r.f("rating"), "jobs": mine })
        })
        .collect();
    let json = |all: &[RecordView]| all.iter().map(RecordView::json).collect::<Vec<_>>();
    Ok(json!({ "live": json(&live), "done": json(&done), "riders": riders }))
}

/// Everything the map shows: riders on duty, and the stops still to come.
pub async fn map(records: &Records, org: &str) -> ApiResult<Value> {
    let board = board(records, org).await?;
    let ids: Vec<&Value> = board["live"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|j| &j["id"])
        .collect();
    let open = json!({ "job": { "$in": ids }, "status": { "$in": ["waiting", "arrived"] }, "lat": { "$ne": null } });
    let stops: Vec<Value> = find(records, org, "stops", open)
        .await?
        .iter()
        .map(|s| json!({ "id": s.id, "job": s.s("job"), "name": s.s("name"), "kind": s.s("kind"), "lat": s.f("lat"), "lng": s.f("lng") }))
        .collect();
    let riders: Vec<&Value> = board["riders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["duty"] == "on" && !r["lat"].is_null())
        .collect();
    Ok(json!({ "riders": riders, "stops": stops }))
}

pub fn key(job: &str) -> String {
    format!("job:{job}")
}

/// Calls a job off. Once the rider has the goods, only owners and admins do.
pub async fn cancel(
    records: &Records,
    org: &str,
    id: &str,
    why: &str,
    boss: bool,
    who: &Actor,
) -> ApiResult<RecordView> {
    if why.chars().count() > 200 {
        return Err(invalid("why", "Use up to 200 letters."));
    }
    locked(records, org, &key(id), async {
        let j = must(records, org, "jobs", id).await?;
        if !LIVE.contains(&j.s("status")) {
            return Err(conflict("This job is over."));
        }
        if j.s("status") == "picked-up" && !boss {
            return Err(crate::kit::refused(
                "The rider has the goods. Ask an owner or admin.",
            ));
        }
        dispatch::withdraw(records, org, id, who).await?;
        let v = json!({ "status": "cancelled", "why": why.trim(), "closedAt": stamp(now_ms()) });
        patch(records, org, "jobs", id, &vals(v), who).await
    })
    .await
}

/// Sends a job that failed out again: what was not delivered is tried once more, from the pickup.
pub async fn again(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let j = must(records, org, "jobs", id).await?;
        if j.s("status") != "failed" || j.f("stops") < 1.0 {
            return Err(conflict("Only a job that failed is sent out again."));
        }
        for s in stops(records, org, id).await? {
            if s.s("kind") == "pickup" || s.s("status") == "failed" {
                let v = json!({ "status": "waiting", "why": null, "arrivedAt": null, "doneAt": null, "proof": null });
                patch(records, org, "stops", &s.id, &vals(v), who).await?;
            }
        }
        let v = json!({
            "status": "new", "why": null, "closedAt": null, "stopsDone": 0, "rider": null, "riderName": "", "riderPhone": "", "assignedAt": null, "pickedUpAt": null,
        });
        patch(records, org, "jobs", id, &vals(v), who).await
    })
    .await?;
    if settings::load(records, org).await?.auto_offer {
        dispatch::offer(records, org, id).await?;
    }
    must(records, org, "jobs", id).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stars {
    /// 1 (bad) to 5 (very good).
    pub rating: u8,
    #[serde(default)]
    pub note: String,
}

/// The customer rates a delivery, once; it counts for its rider.
pub async fn rate(records: &Records, org: &str, id: &str, s: &Stars, who: &Actor) -> ApiResult<()> {
    if !(1..=5).contains(&s.rating) {
        return Err(invalid("rating", "Choose 1 to 5."));
    }
    if s.note.chars().count() > 1000 {
        return Err(invalid("note", "Use up to 1000 letters."));
    }
    let job = locked(records, org, &key(id), async {
        let j = must(records, org, "jobs", id).await?;
        if j.s("status") != "delivered" || j.f("rating") > 0.0 {
            return Err(conflict("This delivery cannot be rated."));
        }
        let v = vals(json!({ "rating": s.rating, "ratingNote": s.note.trim() }));
        patch(records, org, "jobs", id, &v, who).await
    })
    .await?;
    let rider = job.s("rider").to_owned();
    locked(records, org, &format!("rider:{rider}"), async {
        let r = must(records, org, "riders", &rider).await?;
        let n = r.f("ratings");
        let mean = (r.f("rating") * n + f64::from(s.rating)) / (n + 1.0);
        let v = vals(json!({ "rating": (mean * 10.0).round() / 10.0, "ratings": n + 1.0 }));
        patch(records, org, "riders", &rider, &v, who).await
    })
    .await
    .map(|_| ())
}

/// The last thing that happens to a job, told to its customer.
pub async fn over(records: &Records, org: &str, job: &RecordView) -> ApiResult<()> {
    match job.s("status") {
        "delivered" => notify::job(records, org, job, "delivered").await,
        "failed" => notify::job(records, org, job, "failed").await,
        _ => Ok(()),
    }
}
