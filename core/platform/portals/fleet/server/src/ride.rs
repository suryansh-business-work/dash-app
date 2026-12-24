//! What riders do in their app: on and off duty, where they are, offers, and every stop with its proof and its cash. The app
//! keeps what happened while it was offline and sends it later, so doing the same thing twice is fine.

use crate::jobs::{self, CODES, LIVE};
use crate::kit::{
    Get, conflict, find, invalid, locked, must, now_ms, patch, refused, rupees, stamp, vals,
};
use crate::price::{self, Point};
use crate::{dispatch, notify, settings};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// The rider with this sign-in, if there is one.
pub async fn known(records: &Records, org: &str, email: &str) -> ApiResult<Option<RecordView>> {
    let working = json!({ "active": { "$ne": false } });
    let all = find(records, org, "riders", working).await?;
    let mine = |r: &RecordView| r.s("email").eq_ignore_ascii_case(email);
    Ok(all.into_iter().find(mine))
}

/// The rider somebody is, for what only riders do.
pub async fn me(records: &Records, org: &str, email: &str) -> ApiResult<RecordView> {
    let known = known(records, org, email).await?;
    known.ok_or_else(|| refused("You are not on the list of riders."))
}

/// The day of a rider: offers, jobs with their stops, what they earned today and the cash they hold.
pub async fn mine(records: &Records, org: &str, rider: &RecordView) -> ApiResult<Value> {
    let now = stamp(now_ms());
    let open = json!({ "rider": rider.id, "status": "open", "until": { "$gt": now } });
    let mut offers = vec![];
    for o in find(records, org, "offers", open).await? {
        let job = must(records, org, "jobs", o.s("job")).await?;
        let stops = jobs::stops(records, org, &job.id).await?;
        let stops: Vec<Value> = stops
            .iter()
            .map(|s| json!({ "kind": s.s("kind"), "name": s.s("name"), "address": s.s("address") }))
            .collect();
        offers.push(json!({ "id": o.id, "number": job.s("number"), "away": o.f("km"), "km": job.f("km"), "pay": o.f("pay"), "cod": job.f("cod"), "until": o.s("until"), "stops": stops }));
    }
    let active = json!({ "rider": rider.id, "status": { "$in": ["assigned", "picked-up"] } });
    let mut out = vec![];
    for j in find(records, org, "jobs", active).await? {
        let stops = jobs::stops(records, org, &j.id).await?;
        let stops: Vec<Value> = stops.iter().map(RecordView::json).collect();
        out.push(json!({ "id": j.id, "number": j.s("number"), "status": j.s("status"), "note": j.s("note"), "dueAt": j.s("dueAt"), "ready": j.yes("ready"), "km": j.f("km"), "cod": j.f("cod"), "stops": stops }));
    }
    let today = records.today(org).await;
    let earned = find(
        records,
        org,
        "earnings",
        json!({ "rider": rider.id, "status": "open" }),
    )
    .await?;
    let sum = |all: &mut dyn Iterator<Item = &RecordView>| rupees(all.map(|e| e.f("amount")).sum());
    Ok(json!({
        "rider": { "id": rider.id, "name": rider.s("name"), "duty": rider.s("duty"), "vehicle": rider.s("vehicle"), "rating": rider.f("rating"), "cash": rider.f("cash") },
        "offers": offers, "jobs": out, "proof": settings::load(records, org).await?.proof, "today": sum(&mut earned.iter().filter(|e| e.s("day") == today)), "open": sum(&mut earned.iter()),
    }))
}

pub async fn duty(
    records: &Records,
    org: &str,
    rider: &RecordView,
    on: bool,
    at: Option<Point>,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !on {
        let busy = json!({ "rider": rider.id, "status": { "$in": ["assigned", "picked-up"] } });
        if !find(records, org, "jobs", busy).await?.is_empty() {
            return Err(conflict("Finish your jobs first."));
        }
    }
    let mut v = json!({ "duty": if on { "on" } else { "off" }, "seenAt": stamp(now_ms()) });
    if let Some((lat, lng)) = at {
        v["lat"] = json!(lat);
        v["lng"] = json!(lng);
    }
    patch(records, org, "riders", &rider.id, &vals(v), who).await
}

/// Where a rider is. It is written past the record's history: it changes every few seconds.
pub async fn place(
    records: &Records,
    org: &str,
    rider: &RecordView,
    (lat, lng): Point,
) -> ApiResult<()> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
        return Err(invalid("lat", "This is no place on the map."));
    }
    let riders = records.db.collection::<Document>("riders");
    let v =
        doc! { "$set": { "values.lat": lat, "values.lng": lng, "values.seenAt": stamp(now_ms()) } };
    riders
        .update_one(doc! { "orgId": org, "_id": &rider.id }, v)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Proof {
    /// done or failed.
    pub status: String,
    /// The four digits the customer got.
    pub code: String,
    /// An uploaded photo: its id, or its file value.
    pub photo: Value,
    /// An uploaded drawing of the signature.
    pub signature: Value,
    pub received_by: String,
    pub collected: f64,
    /// cash, upi or card.
    pub method: String,
    /// Why it failed: nobody home, refused, wrong address.
    pub why: String,
}

/// Who finishes a stop: its rider, who proves it, or the team in their place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum By<'a> {
    Rider(&'a str),
    Team,
}

/// The job of a stop, when this person may work on it.
async fn open(
    records: &Records,
    org: &str,
    stop: &RecordView,
    by: By<'_>,
) -> ApiResult<RecordView> {
    let job = must(records, org, "jobs", stop.s("job")).await?;
    if let By::Rider(id) = by
        && job.s("rider") != id
    {
        return Err(refused("This is not your job any more."));
    }
    if !["assigned", "picked-up"].contains(&job.s("status")) {
        return Err(conflict("This job is over."));
    }
    Ok(job)
}

pub async fn arrive(
    records: &Records,
    org: &str,
    stop: &str,
    by: By<'_>,
    who: &Actor,
) -> ApiResult<()> {
    let s = must(records, org, "stops", stop).await?;
    locked(records, org, &jobs::key(s.s("job")), async {
        let s = must(records, org, "stops", stop).await?;
        if s.s("status") != "waiting" {
            return Ok(());
        }
        open(records, org, &s, by).await?;
        let v = vals(json!({ "status": "arrived", "arrivedAt": stamp(now_ms()) }));
        patch(records, org, "stops", stop, &v, who)
            .await
            .map(|_| ())
    })
    .await
}

/// Whether the app sent a file: its id, or the file value of an upload.
fn there(file: &Value) -> bool {
    file.is_object() || file.as_str().is_some_and(|id| !id.is_empty())
}

/// The proof a drop needs: code, photo, signature or none.
pub async fn wanted(records: &Records, org: &str, stop: &RecordView) -> ApiResult<String> {
    let wanted = settings::load(records, org).await?.proof;
    // Nobody could be sent a code: a photo stands in for it.
    if wanted == "code" && stop.s("phone").is_empty() {
        return Ok("photo".into());
    }
    Ok(wanted)
}

/// Checks the proof of a drop and says which one it was.
async fn proven(
    records: &Records,
    org: &str,
    stop: &RecordView,
    p: &Proof,
) -> ApiResult<&'static str> {
    match wanted(records, org, stop).await?.as_str() {
        "code" => {
            let codes = records.db.collection::<Document>(CODES);
            // Counted before it is compared, so that two at once are two tries.
            let tried = codes
                .find_one_and_update(doc! { "_id": &stop.id }, doc! { "$inc": { "tries": 1 } })
                .await?
                .unwrap_or_default();
            if tried.get_i32("tries").unwrap_or(0) >= 5 {
                return Err(refused(
                    "Too many wrong codes. Ask the team to finish this stop.",
                ));
            }
            if tried.get_str("code") != Ok(p.code.trim()) {
                return Err(invalid("code", "This is not the customer's code."));
            }
            Ok("code")
        }
        "photo" if there(&p.photo) => Ok("photo"),
        "photo" => Err(invalid("photo", "Take a photo of the delivery.")),
        "signature" if there(&p.signature) => Ok("signature"),
        "signature" => Err(invalid("signature", "Ask the customer to sign.")),
        _ => Ok("none"),
    }
}

/// A stop is done or failed.
pub async fn finish(
    records: &Records,
    org: &str,
    stop: &str,
    p: &Proof,
    by: By<'_>,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !["done", "failed"].contains(&p.status.as_str()) {
        return Err(invalid("status", "Choose done or failed."));
    }
    let why = p.why.trim();
    if p.status == "failed" && (why.is_empty() || why.chars().count() > 200) {
        return Err(invalid("why", "Say why, in up to 200 letters."));
    }
    let s = must(records, org, "stops", stop).await?;
    let id = s.s("job").to_owned();
    let (job, moved) = locked(records, org, &jobs::key(&id), async {
        let s = must(records, org, "stops", stop).await?;
        // Sent again by an app that heard no answer.
        if s.s("status") == p.status {
            return Ok((must(records, org, "jobs", &id).await?, false));
        }
        if s.s("status") == "done" || s.s("status") == "failed" {
            return Err(conflict("This stop is finished already."));
        }
        let job = open(records, org, &s, by).await?;
        let all = jobs::stops(records, org, &id).await?;
        let goods = all.iter().find(|x| x.s("kind") == "pickup" && x.f("position") < s.f("position") && ["waiting", "arrived"].contains(&x.s("status")));
        if let Some(first) = goods {
            return Err(conflict(format!("Pick up at {} first.", first.s("name"))));
        }
        let mut v = json!({ "status": p.status, "doneAt": stamp(now_ms()), "receivedBy": p.received_by.trim().chars().take(200).collect::<String>() });
        if p.status == "failed" {
            v["why"] = json!(why);
        } else if s.s("kind") == "drop" {
            if (p.collected - s.f("cod")).abs() > 0.005 {
                return Err(invalid("collected", format!("Collect {}.", s.f("cod"))));
            }
            if s.f("cod") > 0.0 {
                if !["cash", "upi", "card"].contains(&p.method.as_str()) {
                    return Err(invalid("method", "Choose cash, UPI or card."));
                }
                v["collected"] = json!(rupees(p.collected));
                v["method"] = json!(p.method);
            }
            v["proof"] = json!(if by == By::Team { "none" } else { proven(records, org, &s, p).await? });
        }
        for (key, file) in [("photo", &p.photo), ("signature", &p.signature)] {
            if there(file) {
                v[key] = file.clone();
            }
        }
        patch(records, org, "stops", stop, &vals(v), who).await?;
        if p.status == "done" && p.method == "cash" && s.f("cod") > 0.0 {
            cash(records, org, job.s("rider"), p.collected, who).await?;
        }
        count(records, org, &job, who).await
    })
    .await?;
    if moved {
        if job.s("status") == "picked-up" && s.s("kind") == "pickup" {
            notify::left(records, org, &job).await?;
        }
        jobs::over(records, org, &job).await?;
    }
    Ok(job)
}

async fn cash(
    records: &Records,
    org: &str,
    rider: &str,
    amount: f64,
    who: &Actor,
) -> ApiResult<()> {
    locked(records, org, &format!("rider:{rider}"), async {
        let r = must(records, org, "riders", rider).await?;
        let v = vals(json!({ "cash": rupees(r.f("cash") + amount) }));
        patch(records, org, "riders", rider, &v, who)
            .await
            .map(|_| ())
    })
    .await
}

/// Counts a job again after a stop; the last one closes it and earns the rider their pay.
async fn count(
    records: &Records,
    org: &str,
    job: &RecordView,
    who: &Actor,
) -> ApiResult<(RecordView, bool)> {
    let all = jobs::stops(records, org, &job.id).await?;
    let with = |status: &str, kind: &str| {
        all.iter()
            .filter(|s| s.s("status") == status && (kind.is_empty() || s.s("kind") == kind))
            .count()
    };
    let over = with("done", "") + with("failed", "");
    let collected: f64 = all.iter().map(|s| s.f("collected")).sum();
    let mut v = json!({ "stopsDone": over, "collected": rupees(collected) });
    // Without the goods there is nothing to bring.
    let nothing =
        with("done", "pickup") == 0 && with("waiting", "pickup") + with("arrived", "pickup") == 0;
    if over == all.len() || nothing {
        let good = with("done", "drop") > 0;
        v["status"] = json!(if good { "delivered" } else { "failed" });
        v["closedAt"] = json!(stamp(now_ms()));
        if !good {
            let why = all
                .iter()
                .rev()
                .find(|s| s.s("status") == "failed")
                .map(|s| s.s("why").to_owned());
            v["why"] = json!(why);
        }
    } else if with("done", "pickup") > 0 && job.s("status") != "picked-up" {
        v["status"] = json!("picked-up");
        v["pickedUpAt"] = json!(stamp(now_ms()));
    }
    let after = patch(records, org, "jobs", &job.id, &vals(v), who).await?;
    if !LIVE.contains(&after.s("status")) {
        earn(records, org, &after, who).await?;
    }
    let changed = after.s("status") != job.s("status");
    Ok((after, changed))
}

async fn earn(records: &Records, org: &str, job: &RecordView, who: &Actor) -> ApiResult<()> {
    let rules = settings::load(records, org).await?;
    if job.s("status") == "failed" && !rules.pay_failed {
        return Ok(());
    }
    let rider = must(records, org, "riders", job.s("rider")).await?;
    let amount = dispatch::pay(&rider, &rules, job.f("km"));
    if amount <= 0.0 {
        return Ok(());
    }
    let day = records.today(org).await;
    let v = vals(
        json!({ "label": job.s("number"), "rider": rider.id, "job": job.id, "amount": amount, "km": job.f("km"), "day": day, "status": "open" }),
    );
    records
        .create(org, "earnings", &v, None, who)
        .await
        .map(|_| ())
}

/// Pays a rider what they earned so far, and takes in cash they hold.
pub async fn settle(
    records: &Records,
    org: &str,
    rider: &str,
    cash_in: f64,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &format!("rider:{rider}"), async {
        let r = must(records, org, "riders", rider).await?;
        let held = r.f("cash");
        if !(0.0..=held).contains(&cash_in) {
            return Err(invalid("cashIn", format!("Use 0 to {held}.")));
        }
        let open = find(records, org, "earnings", json!({ "rider": rider, "status": "open" })).await?;
        if open.is_empty() && cash_in == 0.0 {
            return Err(conflict("There is nothing to settle."));
        }
        let today = records.today(org).await;
        let days: Vec<&str> = open.iter().map(|e| e.s("day")).collect();
        let from = days.iter().min().copied().unwrap_or(&today);
        let earned = rupees(open.iter().map(|e| e.f("amount")).sum());
        let lines: Vec<String> = open.iter().map(|e| format!("{} {}: {}", e.s("day"), e.s("label"), e.f("amount"))).collect();
        let v = vals(json!({
            "label": format!("{} {today}", r.s("name")), "rider": rider, "name": r.s("name"), "email": r.s("email"), "jobs": open.len(), "earned": earned,
            "cashDue": held, "cashIn": rupees(cash_in), "from": from, "until": today, "breakdown": lines.join("\n").chars().take(5000).collect::<String>(),
        }));
        let made = records.create(org, "settlements", &v, None, who).await?;
        for e in &open {
            let v = vals(json!({ "status": "settled", "settlement": made.id }));
            patch(records, org, "earnings", &e.id, &v, who).await?;
        }
        let v = vals(json!({ "cash": rupees(held - cash_in) }));
        patch(records, org, "riders", rider, &v, who).await?;
        Ok(made)
    })
    .await
}

/// Minutes until a rider reaches the next drop, when both places are known.
pub fn eta(rider: &RecordView, next: Option<&RecordView>) -> Option<f64> {
    let km = price::road_km(rider.place()?, next?.place()?);
    Some((km / price::KMH * 60.0).ceil().max(1.0))
}
