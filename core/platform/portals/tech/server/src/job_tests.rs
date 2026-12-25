//! How the scheduled jobs are doing: what Tech remembers of its own jobs and what other portals report of failed runs.

use crate::clock::{HOUR_MS, format, now_ms};
use crate::jobs;
use crate::status_tests::{GET, POST, online};
use crate::tests::{ORG, World};
use axum::http::StatusCode;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const CLOSED: StatusCode = StatusCode::FORBIDDEN;

/// A failed scheduled run, as a portal's engine reports it.
fn failed_run(portal: &str, job: &str, message: &str) -> Envelope {
    let error = json!({ "name": "ScheduleError", "message": message, "component": job, "release": "1.0.0" });
    let data = json!({ "id": "1", "title": "", "values": { "errors": [error], "person": "" } });
    let kind = format!("{portal}.server-errors.created");
    Envelope::new(&kind, portal, "platform", "", 0, data)
}

impl World {
    /// Writes what the engine would have written to the row of a job.
    async fn row(&self, job: &str, set: Document) {
        let rows = self.h.records.db.collection::<Document>("_schedules");
        rows.update_one(doc! { "_id": job }, doc! { "$set": set })
            .await
            .unwrap();
    }

    async fn jobs(&self) -> Value {
        self.ok(&self.root, GET, "/runtime/jobs?days=7", None).await
    }
}

fn job<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == id)
        .unwrap_or_else(|| panic!("no job {id} in {v}"))
}

#[tokio::test]
async fn jobs_of_other_portals_show_their_failed_runs_without_emails() {
    let (w, _) = online().await;
    // The key is written in two parts so that no secret scanner mistakes this sample for a real one.
    let said = format!(
        "could not mail ana@acme.com with key {}{}",
        "sk_li", "ve_abcdefghijklmnopqrstuvwxyz012345"
    );
    let said = said.as_str();
    let again = failed_run("crm", "crm.digest", said);
    for ev in [
        failed_run("crm", "crm.digest", said),
        again.clone(),
        again,
        failed_run("hr", "crm.digest", said),
    ] {
        w.h.send(ev).await;
    }
    let v = w.jobs().await;
    let crm = job(&v, "crm:crm.digest");
    assert_eq!(
        (&crm["failures"], &crm["status"], &crm["own"], &crm["runs"]),
        (&json!(2), &json!("failing"), &json!(false), &Value::Null)
    );
    let text = crm["lastError"].as_str().unwrap();
    assert!(!text.contains("ana@acme.com"), "{text}");
    assert!(!text.contains("sk_live"), "{text}");
    assert_eq!(job(&v, "hr:crm.digest")["failures"], 1);
    assert!(v["problems"].as_u64().unwrap() >= 2);
    w.h.drop().await;
}

#[tokio::test]
async fn tech_knows_its_own_jobs_run_by_run() {
    let (w, _) = online().await;
    let now = now_ms();
    let ended = |ago: i64| DateTime::from_millis(now - ago);
    // A job that worked: 12 runs, the last took 4 seconds.
    w.row("tech.monitors", doc! { "runs": 12_i64, "lastStartedAt": ended(64_000), "lastFinishedAt": ended(60_000), "nextAt": ended(-60_000), "lastError": Bson::Null, "leaseUntil": Bson::Null }).await;
    jobs::snapshot(&w.h.records).await.unwrap();
    let v = w.jobs().await;
    let ok = job(&v, "tech:tech.monitors");
    assert_eq!(
        (
            &ok["status"],
            &ok["runs"],
            &ok["lastSeconds"],
            &ok["consecutive"]
        ),
        (&json!("ok"), &json!(12), &json!(4), &json!(0))
    );
    assert_eq!(ok["lastOk"], format(now - 60_000));
    // It fails twice in a row, then one job is late, one stalled, one is running.
    w.row("tech.monitors", doc! { "runs": 13_i64, "lastFinishedAt": ended(30_000), "lastStartedAt": ended(31_000), "lastError": "mail to ana@acme.com failed" }).await;
    jobs::snapshot(&w.h.records).await.unwrap();
    w.row(
        "tech.monitors",
        doc! { "runs": 14_i64, "lastFinishedAt": ended(20_000), "lastStartedAt": ended(21_000) },
    )
    .await;
    jobs::snapshot(&w.h.records).await.unwrap();
    w.row(
        "tech.domains",
        doc! { "nextAt": ended(HOUR_MS), "leaseUntil": Bson::Null, "runs": 2_i64 },
    )
    .await;
    w.row(
        "tech.upkeep",
        doc! { "leaseUntil": ended(10 * 60_000), "runs": 1_i64 },
    )
    .await;
    w.row(
        "tech.limits",
        doc! { "leaseUntil": ended(-60_000), "runs": 3_i64 },
    )
    .await;
    let v = w.jobs().await;
    let bad = job(&v, "tech:tech.monitors");
    assert_eq!(
        (
            &bad["status"],
            &bad["consecutive"],
            &bad["lastSeconds"],
            &bad["runs"]
        ),
        (&json!("failing"), &json!(2), &json!(1), &json!(14))
    );
    assert_eq!(
        bad["lastOk"],
        format(now - 60_000),
        "the last time it worked"
    );
    let text = bad["lastError"].as_str().unwrap();
    assert!(!text.contains("ana@acme.com"), "{text}");
    assert_eq!(job(&v, "tech:tech.domains")["status"], "overdue");
    assert_eq!(job(&v, "tech:tech.upkeep")["status"], "stalled");
    assert_eq!(job(&v, "tech:tech.limits")["status"], "running");
    // Stalled first, then overdue, then failing, and the ones that are fine last.
    let order: Vec<&str> = v["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["status"].as_str().unwrap())
        .collect();
    assert_eq!(&order[..3], ["stalled", "overdue", "failing"]);
    // It works again: the streak ends.
    w.row("tech.monitors", doc! { "runs": 15_i64, "lastFinishedAt": ended(5_000), "lastStartedAt": ended(6_000), "lastError": Bson::Null }).await;
    jobs::snapshot(&w.h.records).await.unwrap();
    let v = w.jobs().await;
    let fixed = job(&v, "tech:tech.monitors");
    assert_eq!(
        (&fixed["status"], &fixed["consecutive"]),
        (&json!("ok"), &json!(0))
    );
    assert_eq!(fixed["lastOk"], format(now - 5_000));
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_in_the_row_of_a_job_that_never_ran_is_waiting() {
    let (w, _) = online().await;
    w.row("tech.readings", doc! { "runs": 0_i64, "nextAt": DateTime::from_millis(now_ms() + 60_000), "lastError": Bson::Null, "leaseUntil": Bson::Null }).await;
    let v = w.jobs().await;
    assert_eq!(job(&v, "tech:tech.readings")["status"], "waiting");
    // A failure of the job is heard even before a row says so.
    w.h.send(failed_run("tech", "tech.readings", "no answer"))
        .await;
    let v = w.jobs().await;
    let one = job(&v, "tech:tech.readings");
    assert_eq!(
        (&one["failures"], &one["lastError"]),
        (&json!(1), &json!("no answer"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn only_the_platform_team_sees_the_jobs() {
    let (w, _) = online().await;
    assert_eq!(w.status(&w.owner, GET, "/runtime/jobs", None).await, CLOSED);
    let v = w.ok(&w.root, GET, "/runtime/jobs?days=900", None).await;
    assert_eq!(v["days"], 30);
    let v = w.ok(&w.root, GET, "/runtime/jobs?days=0", None).await;
    assert_eq!(v["days"], 1);
    let mut operator = w.h.mcp().await;
    let v = operator
        .call("tech_scheduled_jobs", json!({ "org": ORG, "days": 3 }))
        .await
        .unwrap();
    assert_eq!(v["days"], 3);
    assert!(v["jobs"].as_array().unwrap().len() >= 5);
    let mut member = w.h.mcp_as(ORG, "olga@acme.com", false).await;
    assert!(
        member
            .call("tech_scheduled_jobs", json!({ "org": ORG }))
            .await
            .is_err()
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_platform_team_runs_a_job_at_once() {
    let (w, _) = online().await;
    let run = |id: &str| Some(json!({ "id": id }));
    let path = "/runtime/jobs";
    assert_eq!(
        w.status(&w.owner, POST, path, run("tech:tech.it")).await,
        CLOSED
    );
    w.h.run_schedules().await;
    assert!(!w.h.run_schedules().await.contains(&"tech.it".to_owned()));
    let v = w.jobs().await;
    assert!(job(&v, "tech:tech.it")["about"].is_string());
    w.ok(&w.root, POST, path, run("tech:tech.it")).await;
    assert!(w.h.run_schedules().await.contains(&"tech.it".to_owned()));
    // One that runs, one that nobody knows, and one of another portal that failed before.
    let until = DateTime::from_millis(now_ms() + 60_000);
    w.row("tech.it", doc! { "leaseUntil": until }).await;
    let busy = w.status(&w.root, POST, path, run("tech:tech.it")).await;
    assert_eq!(busy, StatusCode::CONFLICT);
    for gone in ["tech:tech.nothing", "crm:crm.digest", "odd"] {
        let s = w.status(&w.root, POST, path, run(gone)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{gone}");
    }
    w.h.send(failed_run("crm", "crm.digest", "no mail")).await;
    w.ok(&w.root, POST, path, run("crm:crm.digest")).await;
    assert_eq!(w.told(portal_engine::schedule::RUN).await, 2);
    w.h.drop().await;
}
