//! Finding a rider: a job is offered to the nearest one who is on duty, has room and drives what it needs; without an answer
//! in time it goes to the next. The team can also give a job to somebody.

use crate::jobs::{self, LIVE};
use crate::kit::{Get, conflict, find, locked, ms, must, now_ms, patch, rupees, stamp, vals};
use crate::price::{Point, road_km};
use crate::settings::{self, Settings};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};

/// A rider whose app was silent for this long gets no offers.
const SILENT_MS: i64 = 15 * 60_000;

pub fn system() -> Actor {
    Actor::person("system@fleet")
}

/// What a rider earns with so many kilometres.
pub fn pay(rider: &RecordView, rules: &Settings, km: f64) -> f64 {
    let own = |key: &str, all: f64| {
        if rider.values.get(key).is_some_and(Value::is_number) {
            rider.f(key)
        } else {
            all
        }
    };
    rupees(own("payPerJob", rules.pay_per_job) + own("payPerKm", rules.pay_per_km) * km)
}

struct Free {
    rider: RecordView,
    km: f64,
    jobs: usize,
}

/// Riders who can take a job, the best first: near, then with little to do.
async fn riders(
    records: &Records,
    org: &str,
    job: &RecordView,
    rules: &Settings,
) -> ApiResult<Vec<Free>> {
    let on = json!({ "duty": "on", "active": { "$ne": false }, "seenAt": { "$gt": stamp(now_ms() - SILENT_MS) } });
    let all = find(records, org, "riders", on).await?;
    let busy = json!({ "status": { "$in": ["assigned", "picked-up"] } });
    let busy = find(records, org, "jobs", busy).await?;
    // One question at a time, and nobody is asked twice about the same job.
    let mut asked = find(records, org, "offers", json!({ "job": job.id })).await?;
    asked.extend(find(records, org, "offers", json!({ "status": "open" })).await?);
    let start = jobs::stops(records, org, &job.id)
        .await?
        .first()
        .and_then(Get::place);
    let mut out: Vec<Free> = all
        .into_iter()
        .filter_map(|r| {
            let count = busy.iter().filter(|j| j.s("rider") == r.id).count();
            let km = away(start, r.place());
            let fits = (job.s("vehicle").is_empty() || job.s("vehicle") == r.s("vehicle"))
                && (r.s("zone").is_empty()
                    || job.s("zone").is_empty()
                    || r.s("zone") == job.s("zone"))
                && count < rules.most_jobs as usize
                && km <= rules.radius_km
                && !asked.iter().any(|o| o.s("rider") == r.id);
            fits.then_some(Free {
                rider: r,
                km,
                jobs: count,
            })
        })
        .collect();
    out.sort_by(|a, b| a.km.total_cmp(&b.km).then(a.jobs.cmp(&b.jobs)));
    Ok(out)
}

/// Kilometres to the pickup; none when one of the places is not known.
fn away(start: Option<Point>, rider: Option<Point>) -> f64 {
    match (start, rider) {
        (Some(a), Some(b)) => (road_km(a, b) * 10.0).round() / 10.0,
        _ => 0.0,
    }
}

/// Offers a new job to the best rider. Without one it stays new, for the next round or the team.
pub async fn offer(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    // Two jobs are not offered to the same rider at once, and the team does not give this one away in between.
    locked(records, org, "offers", async {
        locked(records, org, &jobs::key(id), to_best(records, org, id)).await
    })
    .await
}

async fn to_best(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let who = system();
    let job = must(records, org, "jobs", id).await?;
    if job.s("status") != "new" {
        return Ok(());
    }
    let rules = settings::load(records, org).await?;
    let Some(best) = riders(records, org, &job, &rules).await?.into_iter().next() else {
        return Ok(());
    };
    let until = stamp(now_ms() + i64::from(rules.offer_seconds) * 1000);
    let v = vals(json!({
        "label": job.s("number"), "job": id, "rider": best.rider.id, "status": "open", "km": best.km, "pay": pay(&best.rider, &rules, job.f("km")), "until": until,
    }));
    records.create(org, "offers", &v, None, &who).await?;
    let offered = vals(json!({ "status": "offered" }));
    patch(records, org, "jobs", id, &offered, &who).await?;
    Ok(())
}

async fn close(
    records: &Records,
    org: &str,
    offer: &str,
    status: &str,
    who: &Actor,
) -> ApiResult<()> {
    let v = vals(json!({ "status": status, "answeredAt": stamp(now_ms()) }));
    patch(records, org, "offers", offer, &v, who)
        .await
        .map(|_| ())
}

/// Takes back the open offers of a job.
pub async fn withdraw(records: &Records, org: &str, job: &str, who: &Actor) -> ApiResult<()> {
    for o in find(
        records,
        org,
        "offers",
        json!({ "job": job, "status": "open" }),
    )
    .await?
    {
        close(records, org, &o.id, "withdrawn", who).await?;
    }
    Ok(())
}

async fn give(
    records: &Records,
    org: &str,
    job: &str,
    rider: &RecordView,
    who: &Actor,
) -> ApiResult<RecordView> {
    let v = json!({ "status": "assigned", "rider": rider.id, "riderName": rider.s("name"), "riderPhone": rider.s("phone"), "assignedAt": stamp(now_ms()) });
    patch(records, org, "jobs", job, &vals(v), who).await
}

/// The rider says yes or no to an offer.
pub async fn answer(
    records: &Records,
    org: &str,
    rider: &RecordView,
    id: &str,
    yes: bool,
    who: &Actor,
) -> ApiResult<()> {
    let o = must(records, org, "offers", id).await?;
    if o.s("rider") != rider.id {
        return Err(crate::kit::missing("The offer"));
    }
    let job = o.s("job").to_owned();
    locked(records, org, &jobs::key(&job), async {
        let o = must(records, org, "offers", id).await?;
        // The app may send its yes twice.
        if yes && o.s("status") == "accepted" {
            return Ok(());
        }
        if o.s("status") != "open" || ms(o.s("until")).unwrap_or(0) < now_ms() {
            return Err(conflict("This job went to somebody else."));
        }
        if yes {
            close(records, org, id, "accepted", who).await?;
            return give(records, org, &job, rider, who).await.map(|_| ());
        }
        close(records, org, id, "declined", who).await?;
        patch(
            records,
            org,
            "jobs",
            &job,
            &vals(json!({ "status": "new" })),
            who,
        )
        .await
        .map(|_| ())
    })
    .await?;
    if !yes && settings::load(records, org).await?.auto_offer {
        offer(records, org, &job).await?;
    }
    Ok(())
}

/// The team gives a job to a rider, or (`rider` empty) takes it back.
pub async fn assign(
    records: &Records,
    org: &str,
    id: &str,
    rider: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &jobs::key(id), async {
        let j = must(records, org, "jobs", id).await?;
        if !LIVE[..3].contains(&j.s("status")) {
            return Err(conflict("The rider has the goods already, or the job is over."));
        }
        withdraw(records, org, id, who).await?;
        if rider.is_empty() {
            let v = json!({ "status": "new", "rider": null, "riderName": "", "riderPhone": "", "assignedAt": null });
            return patch(records, org, "jobs", id, &vals(v), who).await;
        }
        let r = must(records, org, "riders", rider).await?;
        if r.values.get("active") == Some(&json!(false)) {
            return Err(conflict(format!("{} does not work here any more.", r.s("name"))));
        }
        give(records, org, id, &r, who).await
    })
    .await
}

/// Every few seconds: offers without an answer end, waiting jobs are offered, and late ones are marked.
pub async fn round(records: &Records, org: &str) -> ApiResult<()> {
    let who = system();
    let now = stamp(now_ms());
    for o in find(
        records,
        org,
        "offers",
        json!({ "status": "open", "until": { "$lt": now } }),
    )
    .await?
    {
        locked(records, org, &jobs::key(o.s("job")), async {
            let o = must(records, org, "offers", &o.id).await?;
            if o.s("status") == "open" {
                close(records, org, &o.id, "expired", &who).await?;
                patch(
                    records,
                    org,
                    "jobs",
                    o.s("job"),
                    &vals(json!({ "status": "new" })),
                    &who,
                )
                .await?;
            }
            Ok(())
        })
        .await?;
    }
    let late = json!({ "status": { "$in": LIVE }, "late": { "$ne": true }, "dueAt": { "$gt": "", "$lt": now } });
    for j in find(records, org, "jobs", late).await? {
        patch(
            records,
            org,
            "jobs",
            &j.id,
            &vals(json!({ "late": true })),
            &who,
        )
        .await?;
    }
    if settings::load(records, org).await?.auto_offer {
        for j in find(records, org, "jobs", json!({ "status": "new" })).await? {
            offer(records, org, &j.id).await?;
        }
    }
    Ok(())
}
