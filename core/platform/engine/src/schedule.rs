//! Work that repeats on a clock (README "Scheduled work"): a nightly lead re-score, an hourly sweep. Each schedule
//! runs on one replica at a time: a run takes a lease in `_schedules` and the next run is due `every` after the
//! last one started, whichever replica runs it.
//!
//! ```ignore
//! fn schedules(self: Arc<Self>) -> Vec<Schedule> {
//!     vec![Schedule::every("crm.stale-leads", Duration::from_secs(3600), |records| async move {
//!         for org in schedule::orgs(&records).await? { flag_stale_leads(&records, &org).await?; }
//!         Ok(())
//!     })]
//! }
//! ```

use crate::extension::BoxFuture;
use crate::records::Records;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::error::{ErrorKind, WriteFailure};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

pub const SCHEDULES: &str = "_schedules";
/// Names starting with this are the engine's own.
pub const ENGINE_PREFIX: &str = "engine.";
const TICK: Duration = Duration::from_secs(1);
const DEFAULT_LEASE: Duration = Duration::from_secs(300);

type TickFn = Arc<dyn Fn(Records) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;

/// One piece of repeating work (`Extension::schedules`).
#[derive(Clone)]
pub struct Schedule {
    pub(crate) name: String,
    every: Duration,
    lease: Duration,
    run: TickFn,
}

impl std::fmt::Debug for Schedule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Schedule")
            .field("name", &self.name)
            .field("every", &self.every)
            .finish_non_exhaustive()
    }
}

impl Schedule {
    /// Runs `run` every `every` (at least a second), first soon after the portal starts. A run that fails is
    /// logged and the schedule goes on.
    pub fn every<F, Fut>(name: &str, every: Duration, run: F) -> Self
    where
        F: Fn(Records) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        Self {
            name: name.to_owned(),
            every,
            lease: DEFAULT_LEASE,
            run: Arc::new(move |records| -> BoxFuture<'static, _> { Box::pin(run(records)) }),
        }
    }

    /// The longest one run may take (default five minutes); a run still going then is stopped, and another
    /// replica may start the next.
    pub fn lease(mut self, d: Duration) -> Self {
        self.lease = d.max(Duration::from_secs(1));
        self
    }

    pub(crate) fn engine(name: &str, every: Duration, run: TickFn) -> Self {
        Self {
            name: format!("{ENGINE_PREFIX}{name}"),
            every,
            lease: DEFAULT_LEASE,
            run,
        }
    }
}

/// Checks the extension's schedules at startup.
pub(crate) fn check(schedules: &[Schedule]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for s in schedules {
        if !crate::extension::valid_name(&s.name) || s.name.starts_with(ENGINE_PREFIX) {
            return Err(format!(
                "schedule \"{}\": use lowercase words joined by - or . (2 to 64 characters), not starting with {ENGINE_PREFIX}",
                s.name
            ));
        }
        if s.every < Duration::from_secs(1) {
            return Err(format!(
                "schedule \"{}\" must run at most once a second",
                s.name
            ));
        }
        if !seen.insert(s.name.as_str()) {
            return Err(format!("schedule \"{}\" is declared twice", s.name));
        }
    }
    Ok(())
}

/// The active organizations, for a schedule that works per organization.
pub async fn orgs(records: &Records) -> Result<Vec<String>, String> {
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(crate::tenancy::ORGS)
        .find(doc! { "$or": [{ "status": "active" }, { "status": { "$exists": false } }] })
        .projection(doc! { "_id": 1 })
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .filter_map(|r| r.get_str("_id").ok().map(str::to_owned))
        .collect())
}

fn at(offset: Duration) -> DateTime {
    #[allow(clippy::cast_possible_truncation)]
    DateTime::from_millis(DateTime::now().timestamp_millis() + offset.as_millis() as i64)
}

/// Makes sure every schedule has its row (due at once when new).
pub(crate) async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let coll = records.db.collection::<Document>(SCHEDULES);
    for s in &records.hooks.schedules {
        let res = coll
            .update_one(
                doc! { "_id": &s.name },
                doc! { "$setOnInsert": { "nextAt": DateTime::now(), "runs": 0_i64, "leaseUntil": Bson::Null } },
            )
            .upsert(true)
            .await;
        match res {
            Err(e) if matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000) =>
                {}
            other => {
                other?;
            }
        }
    }
    Ok(())
}

/// Takes the schedule's lease when it is due and free.
async fn claim(records: &Records, s: &Schedule) -> Result<bool, mongodb::error::Error> {
    let now = DateTime::now();
    let got = records
        .db
        .collection::<Document>(SCHEDULES)
        .find_one_and_update(
            doc! {
                "_id": &s.name,
                "nextAt": { "$lte": now },
                "$or": [{ "leaseUntil": Bson::Null }, { "leaseUntil": { "$lt": now } }],
            },
            doc! { "$set": { "leaseOwner": crate::instance(), "leaseUntil": at(s.lease), "lastStartedAt": now } },
        )
        .await?;
    Ok(got.is_some())
}

/// Runs a claimed schedule and books the outcome.
async fn run_one(records: &Records, s: &Schedule) {
    let started = std::time::Instant::now();
    let task = tokio::spawn((s.run)(records.clone()));
    let outcome = match tokio::time::timeout(s.lease, task).await {
        Ok(Ok(r)) => r,
        Ok(Err(panic)) => Err(format!("panicked: {panic}")),
        Err(_) => Err(format!("took longer than {} seconds", s.lease.as_secs())),
    };
    if let Err(e) = &outcome {
        tracing::warn!(schedule = %s.name, error = %e, "a scheduled run failed");
        crate::screen_errors::server(records, "ScheduleError", &s.name, e).await;
    }
    let next = at(s.every.saturating_sub(started.elapsed()));
    let booked = records
        .db
        .collection::<Document>(SCHEDULES)
        .update_one(
            doc! { "_id": &s.name, "leaseOwner": crate::instance() },
            doc! {
                "$set": {
                    "nextAt": next, "leaseUntil": Bson::Null, "lastFinishedAt": DateTime::now(),
                    "lastError": outcome.err().map_or(Bson::Null, Bson::String),
                },
                "$inc": { "runs": 1_i64 },
            },
        )
        .await;
    if let Err(e) = booked {
        tracing::warn!(schedule = %s.name, error = %e, "booking a scheduled run failed");
    }
}

/// Runs every due schedule now, one after another, and names the ones it ran (tests).
pub async fn run_due(records: &Records) -> Vec<String> {
    let mut ran = Vec::new();
    for s in records.hooks.schedules.clone() {
        if claim(records, &s).await.unwrap_or(false) {
            run_one(records, &s).await;
            ran.push(s.name.clone());
        }
    }
    ran
}

/// Makes `name` due now (tests, or an admin's "run now").
pub async fn due_now(records: &Records, name: &str) -> Result<(), mongodb::error::Error> {
    records
        .db
        .collection::<Document>(SCHEDULES)
        .update_one(
            doc! { "_id": name },
            doc! { "$set": { "nextAt": DateTime::now() } },
        )
        .await?;
    Ok(())
}

/// Tech asks a portal to run one of its jobs now, because a platform admin pressed the button.
pub const RUN: &str = "tech.job-runs.created";

/// Only the portal it names listens, and only to Tech; a name that is no job of it changes nothing.
pub(crate) async fn on_event(
    records: &Records,
    ev: &crate::events::Envelope,
) -> Result<(), String> {
    let asked = &ev.data["values"];
    if ev.kind != RUN || ev.source != "tech" || asked["portal"] != records.def.id.as_str() {
        return Ok(());
    }
    let job = asked["job"].as_str().unwrap_or_default();
    due_now(records, job).await.map_err(|e| e.to_string())
}

/// The runner of `serve`: every second, starts each due schedule whose lease it gets.
pub async fn run(records: Records) {
    if records.hooks.schedules.is_empty() {
        return;
    }
    let mut every = tokio::time::interval(TICK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        for s in records.hooks.schedules.clone() {
            match claim(&records, &s).await {
                Ok(true) => {
                    let records = records.clone();
                    tokio::spawn(async move { run_one(&records, &s).await });
                }
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!(schedule = %s.name, error = %e, "checking a schedule failed")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop(name: &str, every: Duration) -> Schedule {
        Schedule::every(name, every, |_| async { Ok(()) })
    }

    #[test]
    fn checks_schedules() {
        assert!(check(&[noop("crm.sweep", Duration::from_secs(60))]).is_ok());
        assert!(check(&[noop("engine.x", Duration::from_secs(60))]).is_err());
        assert!(check(&[noop("Bad", Duration::from_secs(60))]).is_err());
        assert!(check(&[noop("fast", Duration::from_millis(10))]).is_err());
        assert!(
            check(&[
                noop("twice", Duration::from_secs(9)),
                noop("twice", Duration::from_secs(9))
            ])
            .is_err()
        );
        assert_eq!(
            Schedule::engine(
                "sending",
                Duration::from_secs(1),
                Arc::new(|_| Box::pin(async { Ok(()) }))
            )
            .name,
            "engine.sending"
        );
    }
}
