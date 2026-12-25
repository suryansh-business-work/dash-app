//! How the scheduled jobs of DashApp's own portals are doing, for its platform team.
//!
//! Two things are read, and nothing in the engine changed for it. Tech's own jobs have a row each in the engine's
//! `_schedules` (runs, when the last run started and ended, the last error, when the next is due, the lease of a run
//! in progress); once a minute `tech.job-health` remembers from those rows when a job last worked and how many runs
//! failed in a row (`tech_jobs`). The jobs of every portal, Tech's too, tell of a failed run through the error
//! report (`<portal>.server-errors.created`, error `ScheduleError`, the job's name as the component) that
//! [`crate::own_errors`] already counts. A portal does not tell of a run that worked, so for the jobs of other
//! portals only failures are known.

use crate::clock::{DAY_MS, MINUTE_MS, day_of, format, now_ms};
use crate::monitors::whole;
use crate::trail;
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use portal_engine::screen_errors;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What Tech remembers of each of its own jobs.
const JOBS: &str = "tech_jobs";
/// The engine's rows of the jobs.
const SCHEDULES: &str = "_schedules";
const OWN: &str = "tech";
/// The error that a failed run is reported as.
pub const FAILED_RUN: &str = "ScheduleError";
/// A job that is this late and holds no lease is overdue: the runner does not start it.
const LATE: i64 = 5 * MINUTE_MS;
const DAYS: i64 = 30;
const MOST: usize = 300;

fn remembered(records: &Records) -> Collection<Document> {
    records.db.collection(JOBS)
}

async fn rows(records: &Records) -> ApiResult<Vec<Document>> {
    let found = records
        .db
        .collection::<Document>(SCHEDULES)
        .find(doc! {})
        .await?;
    Ok(found.try_collect().await?)
}

/// Remembers, for each of Tech's jobs that ran since the last look, when it last worked and how many runs in a row failed.
pub async fn snapshot(records: &Records) -> Result<(), String> {
    for row in rows(records).await.map_err(|e| e.message)? {
        let Ok(name) = row.get_str("_id") else {
            continue;
        };
        let runs = whole(&row, "runs");
        let before = remembered(records)
            .find_one(doc! { "_id": name })
            .await
            .map_err(|e| e.to_string())?;
        let seen = before.as_ref().map_or(0, |d| whole(d, "seenRuns"));
        if runs == seen {
            continue;
        }
        let failed = matches!(row.get("lastError"), Some(Bson::String(_)));
        let streak = before.as_ref().map_or(0, |d| whole(d, "consecutive"));
        let mut set = doc! { "seenRuns": runs, "seenAt": DateTime::now(), "consecutive": if failed { streak + 1 } else { 0 } };
        if !failed {
            set.insert("lastOkAt", whole(&row, "lastFinishedAt"));
        }
        remembered(records)
            .update_one(doc! { "_id": name }, doc! { "$set": set })
            .upsert(true)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Where a job stands, from what the engine recorded of it.
fn standing(row: &Document, now: i64) -> &'static str {
    let lease = whole(row, "leaseUntil");
    if lease > now {
        "running"
    } else if lease > 0 {
        "stalled"
    } else if whole(row, "nextAt") < now - LATE {
        "overdue"
    } else if matches!(row.get("lastError"), Some(Bson::String(_))) {
        "failing"
    } else if whole(row, "runs") == 0 {
        "waiting"
    } else {
        "ok"
    }
}

fn clipped(text: &str) -> String {
    screen_errors::plain(text).chars().take(300).collect()
}

fn stamp(ms: i64) -> Value {
    if ms > 0 {
        json!(format(ms))
    } else {
        Value::Null
    }
}

/// How worrying a standing is, for the order of the list.
fn weight(status: &str) -> u8 {
    match status {
        "stalled" => 0,
        "overdue" => 1,
        "failing" => 2,
        "running" | "waiting" => 3,
        _ => 4,
    }
}

/// What each of Tech's own jobs does, in one line.
fn about(job: &str) -> Option<&'static str> {
    Some(match job {
        "tech.note-taker" => {
            "Tells the note taker its rules, and to pause while the server is full."
        }
        "tech.monitors" => "Checks every monitor that is due, and moves planned work along.",
        "tech.status-emails" => "Writes to people who follow a status page when there is news.",
        "tech.portal-modes" => "Tells every portal which ones are closed.",
        "tech.it" => "Reminds of licences, warranties and access that end.",
        "tech.limits" => "Counts the requests that were limited, and lifts blocks that ended.",
        "tech.server-tools" => {
            "Starts the backup that is due and removes old backups and installers."
        }
        "tech.container-usage" => "Keeps what each service uses of the processor and the memory.",
        "tech.server" => "Keeps a reading of the server: processor, memory, disk and load.",
        "tech.portal-answers" => "Asks every portal whether it answers, and how fast.",
        "tech.readings" => "Looks at the readings and tells of what is wrong.",
        "tech.upkeep" => "Looks for newer versions of packages and old notes to remove.",
        "tech.domains" => {
            "Asks the internet about every domain: certificate, registration and DNS."
        }
        "tech.deletions" => "Deletes accounts whose waiting time is over.",
        "tech.job-health" => "Remembers how each job of this list did.",
        "tech.sign-ins" => "Removes old sign-in checks.",
        _ => return None,
    })
}

/// Runs a job at once: one of Tech's own, or one that another portal told of (`<portal>:<job>`, as the list says it).
pub async fn run_now(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let gone = || ApiError::not_found("This job is not on the list any more.");
    let (portal, job) = id.split_once(':').ok_or_else(gone)?;
    if portal == OWN {
        let row = rows(records).await?;
        let row = row
            .iter()
            .find(|r| r.get_str("_id") == Ok(job))
            .ok_or_else(gone)?;
        if standing(row, now_ms()) == "running" {
            return Err(crate::routes::clash("It is running now."));
        }
        portal_engine::schedule::due_now(records, job).await?;
    } else {
        let told = doc! { "name": FAILED_RUN, "portal": portal, "component": job };
        let known = records.db.collection::<Document>("tech_own_errors");
        known.find_one(told).await?.ok_or_else(gone)?;
    }
    // The portal hears it; and the event log keeps who asked.
    let values = json!({ "portal": portal, "job": job });
    let data = json!({ "id": portal_engine::seal::token(12), "title": id, "values": values, "changed": [], "source": null });
    let ev = Envelope::new(portal_engine::schedule::RUN, OWN, org, by, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    trail::note(records, org, &format!("job:{id}"), "Ran it now", by).await?;
    Ok(json!({ "asked": true }))
}

/// Every scheduled job, the ones that have problems first, for the last `days` days.
pub async fn overview(records: &Records, days: i64) -> ApiResult<Value> {
    let days = days.clamp(1, DAYS);
    let now = now_ms();
    let from = day_of(now - (days - 1) * DAY_MS);
    let failed: Vec<Document> = records
        .db
        .collection::<Document>("tech_own_errors")
        .find(doc! { "name": FAILED_RUN, "day": { "$gte": &from } })
        .limit(i64::try_from(MOST).unwrap_or(300) * 10)
        .await?
        .try_collect()
        .await?;
    // (portal, job) -> failures, the last one and what it said.
    let mut heard: BTreeMap<(String, String), (i64, i64, String)> = BTreeMap::new();
    for d in &failed {
        let word = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let one = heard
            .entry((word("portal"), word("component")))
            .or_default();
        one.0 += whole(d, "count");
        if whole(d, "last") >= one.1 {
            one.1 = whole(d, "last");
            one.2 = word("message");
        }
    }
    let mut jobs: Vec<Value> = Vec::new();
    for row in rows(records).await? {
        let name = row.get_str("_id").unwrap_or_default().to_owned();
        let kept = remembered(records)
            .find_one(doc! { "_id": &name })
            .await?
            .unwrap_or_default();
        let known = heard.remove(&(OWN.to_owned(), name.clone()));
        let (started, finished) = (whole(&row, "lastStartedAt"), whole(&row, "lastFinishedAt"));
        let seconds = (finished >= started && started > 0).then_some((finished - started) / 1000);
        let ended_badly = matches!(row.get("lastError"), Some(Bson::String(_)));
        let status = standing(&row, now);
        let said = match row.get("lastError") {
            Some(Bson::String(e)) => clipped(e),
            _ => known.as_ref().map(|k| k.2.clone()).unwrap_or_default(),
        };
        jobs.push(json!({
            "id": format!("{OWN}:{name}"), "portal": "Tech", "job": name, "own": true, "about": about(&name), "status": status,
            "runs": whole(&row, "runs"), "failures": known.as_ref().map_or(0, |k| k.0),
            "consecutive": whole(&kept, "consecutive"), "lastOk": stamp(whole(&kept, "lastOkAt")),
            "lastFailure": if ended_badly { stamp(finished) } else { known.as_ref().map_or(Value::Null, |k| stamp(k.1)) },
            "lastError": if said.is_empty() { Value::Null } else { json!(said) },
            "lastSeconds": seconds, "next": stamp(whole(&row, "nextAt")),
        }));
    }
    let title = |id: &str| {
        let app = catalog().apps.iter().find(|a| a.id == id);
        app.map_or_else(|| id.to_owned(), |a| a.name.clone())
    };
    for ((portal, job), (count, last, message)) in heard {
        jobs.push(json!({
            "id": format!("{portal}:{job}"), "portal": title(&portal), "job": job, "own": false, "status": "failing",
            "runs": Value::Null, "failures": count, "consecutive": Value::Null, "lastOk": Value::Null,
            "lastFailure": stamp(last), "lastError": if message.is_empty() { Value::Null } else { json!(clipped(&message)) },
            "lastSeconds": Value::Null, "next": Value::Null,
        }));
    }
    jobs.sort_by_key(|j| {
        (
            weight(j["status"].as_str().unwrap_or_default()),
            std::cmp::Reverse(j["failures"].as_i64().unwrap_or(0)),
            j["portal"].as_str().unwrap_or_default().to_owned(),
            j["job"].as_str().unwrap_or_default().to_owned(),
        )
    });
    jobs.truncate(MOST);
    let problems = jobs
        .iter()
        .filter(|j| weight(j["status"].as_str().unwrap_or_default()) < 3)
        .count();
    Ok(json!({ "days": days, "problems": problems, "jobs": jobs }))
}
