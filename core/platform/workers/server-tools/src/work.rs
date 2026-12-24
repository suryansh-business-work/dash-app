//! One job at a time: a backup, a restore, a copy or a build of apps. The page asks how it goes; the job itself never waits for anybody.

use crate::docker::Docker;
use crate::settings::Settings;
use crate::store::{Job, Line, Store, line, new_id, now};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct Tools {
    pub settings: Settings,
    pub docker: Docker,
    pub store: Store,
    job: Mutex<Option<Job>>,
    /// Who looked at which log, and when: one line in the audit log for ten minutes of looking.
    looked: Mutex<HashMap<String, i64>>,
}

pub type Shared = Arc<Tools>;

/// Who asks, and why.
#[derive(Debug, Clone)]
pub struct Asker {
    pub by: String,
    pub reason: String,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tools {
    pub fn new(settings: Settings) -> Result<Self, String> {
        Ok(Self {
            docker: Docker {
                program: settings.docker.clone(),
            },
            store: Store::open(&settings.store)?,
            settings,
            job: Mutex::new(None),
            looked: Mutex::new(HashMap::new()),
        })
    }

    pub fn audit(
        &self,
        who: &Asker,
        action: &str,
        target: &str,
        outcome: &str,
        detail: Value,
    ) -> Result<(), String> {
        let l: Line = line(&who.by, action, target, &who.reason, outcome, detail);
        tracing::warn!(by = %l.by, action, target, outcome, "server tools");
        self.store.audit(&l)
    }

    /// Writes down that somebody looks at a log, once in ten minutes.
    pub fn looks(&self, who: &Asker, target: &str) -> Result<(), String> {
        let key = format!("{} {target}", who.by);
        let mut seen = held(&self.looked);
        let at = now();
        seen.retain(|_, t| at - *t < 600_000);
        if seen.contains_key(&key) {
            return Ok(());
        }
        self.audit(who, "read-log", target, "done", Value::Null)?;
        seen.insert(key, at);
        Ok(())
    }

    /// The job at work.
    pub fn current(&self) -> Option<Job> {
        held(&self.job).clone()
    }

    /// Takes the one place for a job; the answer is its id, or why it cannot start.
    pub fn begin(&self, kind: &str, what: &str, who: &Asker) -> Result<Job, String> {
        let mut place = held(&self.job);
        if let Some(j) = place.as_ref() {
            let what = match j.kind.as_str() {
                crate::builds::KIND => "build of apps",
                kind => kind,
            };
            return Err(format!("A {what} is running. Wait until it has ended."));
        }
        self.audit(who, kind, what, "asked", Value::Null)?;
        let job = Job {
            id: new_id(),
            kind: kind.into(),
            what: what.into(),
            status: "running".into(),
            stage: "Starting".into(),
            by: who.by.clone(),
            reason: who.reason.clone(),
            started_at: now(),
            ..Job::default()
        };
        self.store.keep_job(&job)?;
        *place = Some(job.clone());
        Ok(job)
    }

    /// Changes the job at work, in memory.
    pub fn step(&self, change: impl FnOnce(&mut Job)) {
        if let Some(j) = held(&self.job).as_mut() {
            change(j);
        }
    }

    pub fn stage(&self, words: impl Into<String>) {
        let words = words.into();
        self.step(|j| j.stage = words);
    }

    /// Writes the job down now, so that a restart of this program knows what it was doing.
    pub fn save_job(&self) -> Result<(), String> {
        self.current().map_or(Ok(()), |j| self.store.keep_job(&j))
    }

    /// Ends the job and frees the place.
    pub fn end(&self, who: &Asker, result: Result<(), String>) {
        let Some(mut job) = held(&self.job).clone() else {
            return;
        };
        job.finished_at = now();
        match result {
            Ok(()) => {
                job.status = "completed".into();
                job.stage = "Done".into();
            }
            Err(e) => {
                job.status = "failed".into();
                job.error = e;
            }
        }
        let outcome = if job.error.is_empty() {
            "done"
        } else {
            "failed"
        };
        let detail = json!({ "backup": job.backup, "collections": job.done, "documents": job.documents, "error": job.error });
        for kept in [
            self.audit(who, &job.kind, &job.what, outcome, detail),
            self.store.keep_job(&job),
        ] {
            if let Err(e) = kept {
                tracing::error!(error = %e, "the end of a job could not be written down");
            }
        }
        *held(&self.job) = None;
    }

    /// After a restart: a job that was at work is over, and the portals it stopped are started again.
    pub async fn recover(&self) {
        self.store.sweep_parts(0);
        for mut job in self.store.jobs() {
            if job.status != "running" {
                continue;
            }
            if job.kind == crate::builds::KIND {
                crate::builds::remove(self).await;
            }
            for service in &job.stopped {
                if let Err(e) = self.switch(service, "start").await {
                    tracing::error!(service, error = %e, "a portal could not be started again");
                }
            }
            job.status = "failed".into();
            job.error = "The server tools were restarted while this was running.".into();
            job.finished_at = now();
            let who = Asker {
                by: job.by.clone(),
                reason: job.reason.clone(),
            };
            let told = self.audit(&who, &job.kind, &job.what, "failed", json!(job.error));
            if let Err(e) = told.and_then(|()| self.store.keep_job(&job)) {
                tracing::error!(error = %e, "an interrupted job could not be written down");
            }
        }
    }

    /// `start`, `stop` or `restart` a service of the project.
    pub async fn switch(&self, service: &str, action: &str) -> Result<(), String> {
        let id = self
            .docker
            .find(&self.settings.project, service)
            .await?
            .ok_or_else(|| format!("There is no {service} on this server."))?;
        let limit = std::time::Duration::from_secs(120);
        self.docker.both(&[action, &id], limit).await.map(|_| ())
    }
}
