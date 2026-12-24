//! Jobs that other portals ask for with their events: an accepted delivery of Dine, and `delivery.requested` or
//! `delivery.cancelled` sent to the Developers API by an app outside.

use crate::dispatch::system;
use crate::jobs::{self, NewJob, NewStop, Source};
use crate::kit::{Get, Values, next_in, patch, vals};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Value, json};

pub const HEARD: [&str; 5] = [
    "dine.branches.created",
    "dine.branches.updated",
    "dine.orders.created",
    "dine.orders.updated",
    "developers.incoming-events.created",
];
/// Where the restaurants of Dine are.
const PLACES: &str = "_fleet_places";

pub async fn hear(records: &Records, ev: &Envelope) -> Result<(), String> {
    let v = vals(ev.data["values"].clone());
    let id = ev.data["id"].as_str().unwrap_or_default();
    match (ev.source.as_str(), ev.kind.as_str()) {
        ("dine", "dine.branches.created" | "dine.branches.updated") => {
            place(records, &ev.org_id, id, &v).await
        }
        ("dine", _) => food(records, &ev.org_id, id, &v).await,
        ("developers", _) => outside(records, &ev.org_id, id, &v).await,
        _ => Ok(()),
    }
    .map_err(|e| e.message)
}

async fn place(records: &Records, org: &str, id: &str, v: &Values) -> ApiResult<()> {
    let stop = json!({ "kind": "pickup", "name": v.s("name"), "phone": v.s("phone"), "address": v.s("address"), "lat": v.get("lat"), "lng": v.get("lng") });
    let row = doc! { "$set": { "orgId": org, "stop": stop.to_string() } };
    let places = records.db.collection::<Document>(PLACES);
    places
        .update_one(doc! { "_id": format!("{org}:{id}") }, row)
        .upsert(true)
        .await?;
    Ok(())
}

/// The restaurant an order is picked up at.
async fn pickup(records: &Records, org: &str, branch: &str) -> ApiResult<NewStop> {
    let places = records.db.collection::<Document>(PLACES);
    let row = places
        .find_one(doc! { "_id": format!("{org}:{branch}") })
        .await?;
    let kept = row.and_then(|r| serde_json::from_str::<NewStop>(r.get_str("stop").ok()?).ok());
    let mut stop = kept.unwrap_or_default();
    "pickup".clone_into(&mut stop.kind);
    if stop.name.is_empty() {
        "The restaurant".clone_into(&mut stop.name);
    }
    if stop.address.is_empty() {
        stop.address.clone_from(&stop.name);
    }
    if stop.lat.is_none() || stop.lng.is_none() {
        (stop.lat, stop.lng) = (None, None);
    }
    Ok(stop)
}

async fn food(records: &Records, org: &str, id: &str, o: &Values) -> ApiResult<()> {
    if o.s("kind") != "delivery" || id.is_empty() {
        return Ok(());
    }
    let who = system();
    let ready = o.s("status") == "ready";
    let from = Source {
        portal: "dine",
        record: id,
        ready,
    };
    let number = |key: &str| o.get(key).and_then(Value::as_f64);
    let cod = if o.yes("cashOnDelivery") {
        o.f("due")
    } else {
        0.0
    };
    match (o.s("status"), jobs::of(records, org, from).await?) {
        ("accepted" | "preparing" | "ready", None) => {
            let (lat, lng) = match (number("lat"), number("lng")) {
                (Some(lat), Some(lng)) => (Some(lat), Some(lng)),
                _ => (None, None),
            };
            let name = if o.s("guestName").is_empty() {
                "The guest"
            } else {
                o.s("guestName")
            };
            let drop = NewStop {
                kind: "drop".into(),
                name: name.into(),
                phone: o.s("guestPhone").into(),
                address: o.s("address").into(),
                lat,
                lng,
                cod,
                ..NewStop::default()
            };
            let job = NewJob {
                reference: o.s("number").into(),
                email: o.s("guestEmail").into(),
                note: o.s("items").chars().take(500).collect(),
                stops: vec![pickup(records, org, o.s("branch")).await?, drop],
                ..NewJob::default()
            };
            jobs::create(records, org, &job, from, &who).await?;
        }
        ("cancelled", Some(j)) if jobs::LIVE.contains(&j.s("status")) => {
            jobs::cancel(records, org, &j.id, "The order was cancelled", true, &who).await?;
        }
        ("ready", Some(j)) if !j.yes("ready") => {
            patch(
                records,
                org,
                "jobs",
                &j.id,
                &vals(json!({ "ready": true })),
                &who,
            )
            .await?;
        }
        _ => {}
    }
    // Paid online meanwhile, or more was ordered: the rider collects what is due now.
    if let Some(j) = jobs::of(records, org, from).await?
        && ["new", "offered", "assigned"].contains(&j.s("status"))
        && (j.f("cod") - cod).abs() > 0.005
    {
        for s in jobs::stops(records, org, &j.id)
            .await?
            .iter()
            .filter(|s| s.s("kind") == "drop")
        {
            patch(
                records,
                org,
                "stops",
                &s.id,
                &vals(json!({ "cod": cod })),
                &who,
            )
            .await?;
        }
        patch(
            records,
            org,
            "jobs",
            &j.id,
            &vals(json!({ "cod": cod })),
            &who,
        )
        .await?;
    }
    Ok(())
}

/// An app outside asks with an event it sends to the Developers API. What is wrong with it comes back as a job that failed,
/// so that its webhook (`fleet.jobs.created`) hears of it.
async fn outside(records: &Records, org: &str, id: &str, e: &Values) -> ApiResult<()> {
    let who = system();
    let reference = if e.s("reference").is_empty() {
        id
    } else {
        e.s("reference")
    };
    let record = format!("{}:{reference}", e.s("client"));
    let from = Source {
        portal: "api",
        record: &record,
        ready: true,
    };
    match e.s("type") {
        "delivery.requested" => {
            let asked = serde_json::from_str::<NewJob>(e.s("data")).map_err(|e| e.to_string());
            let made = match asked {
                Ok(mut job) => {
                    job.reference = reference.chars().take(200).collect();
                    jobs::create(records, org, &job, from, &who)
                        .await
                        .map_err(|e| {
                            let first = e.extra.as_ref().and_then(|(_, f)| {
                                f.as_object()?.values().next()?.as_str().map(str::to_owned)
                            });
                            first.unwrap_or(e.message)
                        })
                }
                Err(why) => Err(why),
            };
            if let Err(why) = made {
                let number = format!("J{}", 1000 + next_in(records, org, "jobs").await?);
                let v = json!({ "number": number, "status": "failed", "portal": "api", "record": format!("{record}:{id}"), "reference": reference, "stops": 0, "why": why.chars().take(500).collect::<String>() });
                records.create(org, "jobs", &vals(v), None, &who).await?;
            }
            Ok(())
        }
        "delivery.cancelled" => match jobs::of(records, org, from).await? {
            Some(j) if ["new", "offered", "assigned"].contains(&j.s("status")) => {
                jobs::cancel(records, org, &j.id, "The sender cancelled it", false, &who)
                    .await
                    .map(|_| ())
            }
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}
