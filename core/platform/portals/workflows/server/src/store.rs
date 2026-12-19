//! What the runner keeps next to the portal's records: saved versions of a drawing, what is live, runs, their steps,
//! questions to people, schedules and settings. Every row carries its organization and every query filters by it.
//! Values of any shape are kept as JSON text, so a field name can never mean something to MongoDB.

use crate::agent::Turn;
use crate::drawing::Drawing;
use crate::improve::Idea;
use crate::trust::Trust;
use crate::values::text_of;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

pub const REVISIONS: &str = "_wf_revisions";
pub const LIVE: &str = "_wf_live";
pub const RUNS: &str = "_wf_runs";
pub const STEPS: &str = "_wf_steps";
pub const APPROVALS: &str = "_wf_approvals";
pub const SCHEDULES: &str = "_wf_schedules";
pub const SETTINGS: &str = "_wf_settings";
pub const SEEN: &str = "_wf_seen";
pub const TRUST: &str = "_wf_trust";
pub const IDEAS: &str = "_wf_ideas";

/// Any value, kept as JSON text.
pub mod text {
    use serde::de::DeserializeOwned;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(v: &T, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&serde_json::to_string(v).map_err(serde::ser::Error::custom)?)
    }

    pub fn deserialize<'de, T: DeserializeOwned, D: Deserializer<'de>>(
        d: D,
    ) -> Result<T, D::Error> {
        let t = String::deserialize(d)?;
        serde_json::from_str(&t).map_err(serde::de::Error::custom)
    }
}

pub fn now() -> DateTime {
    DateTime::now()
}

pub fn later(seconds: i64) -> DateTime {
    DateTime::from_millis(now().timestamp_millis().saturating_add(seconds * 1000))
}

pub fn iso(t: DateTime) -> String {
    t.try_to_rfc3339_string().unwrap_or_default()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// One saved version of a workflow's drawing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Revision {
    /// `<workflow>|<number>`.
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub workflow: String,
    pub number: i64,
    #[serde(with = "text")]
    pub drawing: Drawing,
    pub note: String,
    pub by: String,
    pub at: DateTime,
}

/// A workflow that is live: which version runs, on which events, and for whom.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    #[serde(rename = "_id")]
    pub workflow: String,
    pub org_id: String,
    pub revision: i64,
    /// The events it starts on.
    pub events: Vec<String>,
    /// Who made it live: runs nobody started by hand act for them.
    pub person: String,
    /// They are a platform admin, who is in no organization's member list.
    #[serde(default)]
    pub platform_admin: bool,
    /// Why the last start was skipped (a limit), and when.
    #[serde(default)]
    pub skipped: Option<String>,
    #[serde(default)]
    pub skipped_at: Option<DateTime>,
    #[serde(default)]
    pub warned_at: Option<DateTime>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Parent {
    pub run: String,
    pub step: String,
}

pub const QUEUED: &str = "queued";
pub const RUNNING: &str = "running";
pub const WAITING: &str = "waiting";
pub const PAUSED: &str = "paused";
pub const SUCCEEDED: &str = "succeeded";
pub const FAILED: &str = "failed";
pub const STOPPED: &str = "stopped";
/// A "For each" that is going through its items.
pub const LOOPING: &str = "looping";
/// A step that has to run (again).
pub const AGAIN: &str = "again";

/// The statuses of a run that has not ended.
pub const OPEN: [&str; 4] = [QUEUED, RUNNING, WAITING, PAUSED];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub workflow: String,
    pub name: String,
    pub revision: i64,
    #[serde(with = "text")]
    pub drawing: Drawing,
    /// A test sends nothing and changes nothing.
    pub test: bool,
    /// `hand`, `schedule`, `event`, `workflow`, `again` or `undo`.
    pub trigger: String,
    /// What started it, in words (a schedule's name, an event).
    pub trigger_label: String,
    /// Who started it by hand, or "".
    pub started_by: String,
    /// Who it acts for.
    pub person: String,
    pub platform_admin: bool,
    pub hops: i32,
    pub status: String,
    #[serde(with = "text")]
    pub inputs: Value,
    #[serde(with = "text")]
    pub event: Value,
    #[serde(with = "text")]
    pub output: Value,
    pub error: String,
    pub error_node: String,
    pub steps: i64,
    pub tokens: i64,
    /// Records it changed in other portals.
    pub changes: i64,
    /// Who works on it: every wake-up takes the next number, so an older worker stops.
    pub turn: i64,
    pub parent: Option<Parent>,
    /// How many workflows started each other to get here.
    pub depth: i32,
    /// The run this one repeats or undoes.
    pub origin: Option<String>,
    pub undone_by: Option<String>,
    /// Paused by "pause everything", so resuming everything wakes it.
    pub held: bool,
    pub rating: i32,
    pub comment: String,
    pub rated_by: String,
    /// The engine job that works on it, and how often it had to be brought back.
    pub job: Option<String>,
    pub revived: i32,
    /// `<workflow>|<event or record>`: the same event never starts it twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedupe: Option<String>,
    pub created_at: Option<DateTime>,
    pub started_at: Option<DateTime>,
    pub touched_at: Option<DateTime>,
    pub finished_at: Option<DateTime>,
}

impl Run {
    pub fn ended(&self) -> bool {
        !OPEN.contains(&self.status.as_str())
    }

    /// One line of the runs list.
    pub fn line(&self) -> Value {
        json!({ "id": self.id, "workflow": self.workflow, "name": self.name, "revision": self.revision,
            "test": self.test, "trigger": self.trigger, "triggerLabel": self.trigger_label,
            "startedBy": self.started_by, "person": self.person, "status": self.status, "error": self.error,
            "errorNode": self.error_node, "steps": self.steps, "tokens": self.tokens, "changes": self.changes,
            "rating": self.rating, "createdAt": self.created_at.map(iso), "startedAt": self.started_at.map(iso),
            "finishedAt": self.finished_at.map(iso), "seconds": self.seconds() })
    }

    fn seconds(&self) -> Option<i64> {
        let end = self.finished_at?.timestamp_millis();
        Some((end - self.started_at?.timestamp_millis()) / 1000)
    }
}

/// One step of a run: what it got, what it gave, and how it went.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub run: String,
    pub workflow: String,
    /// `<path><node>`, unique in the run; the path names the loops and items it is in: `each-lead[2]/`.
    pub key: String,
    pub path: String,
    pub node: String,
    pub kind: String,
    pub title: String,
    pub status: String,
    #[serde(with = "text")]
    pub input: Value,
    #[serde(with = "text")]
    pub output: Value,
    /// The exit it left by; a failed step without one stops the run.
    pub exit: Option<String>,
    pub error: String,
    /// What it waits for: `time`, `retry`, `approval`, `unsure`, `allow`, `message`, `record` or `run`.
    pub wait: Option<String>,
    pub wake_at: Option<DateTime>,
    /// How often it was started, and how many of those failed in a row.
    pub attempt: i32,
    pub failures: i32,
    /// What it waits for was sent out.
    pub sent: bool,
    /// A person allowed the change it asked about.
    pub allowed: bool,
    pub tokens: i64,
    /// The record it changed, `crm.leads:<id>`, and what the record was before.
    pub changed: Option<String>,
    #[serde(with = "text")]
    pub before: Value,
    /// What an agent did, turn by turn, and every record it changed.
    #[serde(default, with = "text")]
    pub log: Vec<Turn>,
    #[serde(default)]
    pub touched: Vec<String>,
    /// The worker that started it.
    pub turn: i64,
    pub seq: i64,
    pub started_at: Option<DateTime>,
    pub finished_at: Option<DateTime>,
}

impl Step {
    /// The exit of a step that is over, well or badly, when the run goes on from it.
    pub fn left(&self) -> Option<&str> {
        (self.status == SUCCEEDED || self.status == FAILED)
            .then_some(self.exit.as_deref())
            .flatten()
    }

    pub fn json(&self) -> Value {
        json!({ "id": self.id, "key": self.key, "path": self.path, "node": self.node, "kind": self.kind,
            "title": self.title, "status": self.status, "input": self.input, "output": self.output,
            "exit": self.exit, "error": self.error, "wait": self.wait, "wakeAt": self.wake_at.map(iso),
            "attempt": self.attempt, "tokens": self.tokens, "changed": self.changed, "seq": self.seq, "log": self.log,
            "startedAt": self.started_at.map(iso), "finishedAt": self.finished_at.map(iso) })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Answer {
    pub key: String,
    pub label: String,
}

/// A question a run asks a person.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub run: String,
    pub step: String,
    pub workflow: String,
    pub workflow_name: String,
    /// `approval`, `unsure` (the AI was not sure) or `allow` (a change settings say to ask about).
    pub kind: String,
    pub title: String,
    pub message: String,
    pub options: Vec<Answer>,
    /// Emails; empty = any owner or admin.
    pub approvers: Vec<String>,
    /// Who started the run by hand: they cannot answer for themselves.
    pub started_by: String,
    /// `open`, `answered`, `expired` or `cancelled`.
    pub status: String,
    pub choice: String,
    pub comment: String,
    pub by: String,
    pub created_at: DateTime,
    pub expires_at: DateTime,
    pub answered_at: Option<DateTime>,
}

impl Approval {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "run": self.run, "workflow": self.workflow, "workflowName": self.workflow_name,
            "kind": self.kind, "title": self.title, "message": self.message, "options": self.options,
            "approvers": self.approvers, "startedBy": self.started_by, "status": self.status,
            "choice": self.choice, "comment": self.comment, "by": self.by, "createdAt": iso(self.created_at),
            "expiresAt": iso(self.expires_at), "answeredAt": self.answered_at.map(iso) })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub workflow: String,
    pub name: String,
    pub cron: String,
    pub zone: String,
    #[serde(with = "text")]
    pub inputs: Value,
    /// Days (`2026-12-18`), or "".
    pub starts_on: String,
    pub ends_on: String,
    /// 0 = no limit.
    pub max_runs: i64,
    pub runs: i64,
    pub enabled: bool,
    pub next_at: Option<DateTime>,
    pub last_at: Option<DateTime>,
    pub last_run: String,
    /// Why it did not run, or stopped.
    pub note: String,
    pub by: String,
    pub version: i64,
    pub updated_at: DateTime,
}

impl Plan {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "workflow": self.workflow, "name": self.name, "cron": self.cron, "zone": self.zone,
            "inputs": self.inputs, "startsOn": self.starts_on, "endsOn": self.ends_on, "maxRuns": self.max_runs,
            "runs": self.runs, "enabled": self.enabled, "nextAt": self.next_at.map(iso),
            "lastAt": self.last_at.map(iso), "lastRun": self.last_run, "note": self.note, "by": self.by,
            "version": self.version })
    }
}

/// The organization's rules for every workflow.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub paused: bool,
    pub paused_by: String,
    pub paused_at: Option<String>,
    /// Runs working at the same time; more wait in line.
    pub max_parallel_runs: i64,
    pub max_runs_per_day: i64,
    pub max_steps_per_run: i64,
    pub max_tokens_per_run: i64,
    pub approval_hours: i64,
    pub retention_days: i64,
    pub notify_approvals: bool,
    pub notify_failures: bool,
    /// Portals whose records a run changes only after a person says yes.
    pub ask_first: Vec<String>,
    /// Portals, or `portal.module`s, workflows never change.
    pub blocked: Vec<String>,
    /// Web addresses a "Web request" may call; empty = any public one.
    pub allowed_hosts: Vec<String>,
    /// The AI model of every step that names none; empty = the one in AI settings.
    pub ai_model: String,
    pub version: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            paused: false,
            paused_by: String::new(),
            paused_at: None,
            max_parallel_runs: 10,
            max_runs_per_day: 1000,
            max_steps_per_run: 500,
            max_tokens_per_run: 200_000,
            approval_hours: 72,
            retention_days: 90,
            notify_approvals: true,
            notify_failures: true,
            ask_first: Vec::new(),
            blocked: Vec::new(),
            allowed_hosts: Vec::new(),
            ai_model: String::new(),
            version: 0,
        }
    }
}

/// The smaller of the workflow's limit (0 = none) and the organization's.
pub fn limit(own: i64, org: i64) -> i64 {
    if own > 0 { own.min(org) } else { org }
}

/// The portal's collections.
#[derive(Clone, Copy)]
pub struct Store<'a> {
    db: &'a Database,
}

pub fn of(records: &Records) -> Store<'_> {
    Store { db: &records.db }
}

type Res<T> = Result<T, mongodb::error::Error>;

impl Store<'_> {
    pub fn revisions(&self) -> Collection<Revision> {
        self.db.collection(REVISIONS)
    }
    pub fn live(&self) -> Collection<Live> {
        self.db.collection(LIVE)
    }
    pub fn runs(&self) -> Collection<Run> {
        self.db.collection(RUNS)
    }
    pub fn steps(&self) -> Collection<Step> {
        self.db.collection(STEPS)
    }
    pub fn approvals(&self) -> Collection<Approval> {
        self.db.collection(APPROVALS)
    }
    pub fn schedules(&self) -> Collection<Plan> {
        self.db.collection(SCHEDULES)
    }
    pub fn trust(&self) -> Collection<Trust> {
        self.db.collection(TRUST)
    }
    pub fn ideas(&self) -> Collection<Idea> {
        self.db.collection(IDEAS)
    }
    pub fn raw(&self, name: &str) -> Collection<Document> {
        self.db.collection(name)
    }

    pub async fn run(&self, org: &str, id: &str) -> Res<Option<Run>> {
        self.runs().find_one(doc! { "_id": id, "orgId": org }).await
    }

    pub async fn revision(&self, org: &str, workflow: &str, number: i64) -> Res<Option<Revision>> {
        self.revisions()
            .find_one(doc! { "_id": format!("{workflow}|{number}"), "orgId": org })
            .await
    }

    pub async fn settings(&self, org: &str) -> Res<Settings> {
        let row = self.raw(SETTINGS).find_one(doc! { "_id": org }).await?;
        Ok(row
            .and_then(|d| serde_json::from_str(d.get_str("settings").unwrap_or_default()).ok())
            .unwrap_or_default())
    }

    /// Saves settings read at `version`; false when someone else saved first.
    pub async fn save_settings(&self, org: &str, s: &Settings, version: i64) -> Res<bool> {
        let set = doc! { "$set": { "settings": serde_json::to_string(s).unwrap_or_default(), "version": s.version } };
        let filter = if version == 0 {
            doc! { "_id": org, "version": { "$exists": false } }
        } else {
            doc! { "_id": org, "version": version }
        };
        let done = self
            .raw(SETTINGS)
            .update_one(filter, set)
            .upsert(version == 0)
            .await;
        match done {
            Ok(r) => Ok(r.matched_count > 0 || r.upserted_id.is_some()),
            Err(e) if duplicate(&e) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub async fn ensure_indexes(&self) -> Res<()> {
        let index = |keys: Document| IndexModel::builder().keys(keys).build();
        let unique = |keys: Document, partial: Option<Document>| {
            let options = IndexOptions::builder()
                .unique(true)
                .partial_filter_expression(partial)
                .build();
            IndexModel::builder().keys(keys).options(options).build()
        };
        let kept = |days: u64| {
            let options = IndexOptions::builder()
                .expire_after(Duration::from_secs(days * 86_400))
                .build();
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(options)
                .build()
        };
        for (name, indexes) in [
            (
                REVISIONS,
                vec![index(doc! { "orgId": 1, "workflow": 1, "number": -1 })],
            ),
            (LIVE, vec![index(doc! { "orgId": 1, "events": 1 })]),
            (
                RUNS,
                vec![
                    index(doc! { "orgId": 1, "createdAt": -1 }),
                    index(doc! { "orgId": 1, "workflow": 1, "createdAt": -1 }),
                    index(doc! { "status": 1, "touchedAt": 1 }),
                    unique(
                        doc! { "dedupe": 1 },
                        Some(doc! { "dedupe": { "$exists": true } }),
                    ),
                ],
            ),
            (
                STEPS,
                vec![
                    unique(doc! { "run": 1, "key": 1 }, None),
                    index(doc! { "status": 1, "wakeAt": 1 }),
                    index(doc! { "orgId": 1, "workflow": 1, "startedAt": -1 }),
                    index(doc! { "orgId": 1, "changed": 1, "finishedAt": -1 }),
                ],
            ),
            (
                APPROVALS,
                vec![
                    index(doc! { "orgId": 1, "status": 1, "createdAt": -1 }),
                    index(doc! { "status": 1, "expiresAt": 1 }),
                    index(doc! { "run": 1 }),
                ],
            ),
            (
                SCHEDULES,
                vec![
                    index(doc! { "orgId": 1, "workflow": 1 }),
                    index(doc! { "enabled": 1, "nextAt": 1 }),
                ],
            ),
            (SEEN, vec![index(doc! { "orgId": 1 }), kept(90)]),
            (TRUST, vec![index(doc! { "orgId": 1, "workflow": 1 })]),
            (
                IDEAS,
                vec![
                    index(doc! { "orgId": 1, "workflow": 1, "at": -1 }),
                    kept(180),
                ],
            ),
        ] {
            self.raw(name).create_indexes(indexes).await?;
        }
        Ok(())
    }
}

pub fn duplicate(e: &mongodb::error::Error) -> bool {
    use mongodb::error::{ErrorKind, WriteFailure};
    match &*e.kind {
        ErrorKind::Write(WriteFailure::WriteError(w)) => w.code == 11_000,
        ErrorKind::Command(c) => c.code == 11_000,
        _ => false,
    }
}

/// Cuts a text to `n` characters, with an ellipsis when something was cut.
pub fn short(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        text.to_owned()
    } else {
        let cut: String = text.chars().take(n.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

/// A text value of an object, trimmed.
pub fn word(v: &Value, key: &str) -> String {
    text_of(&v[key]).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_helpers() {
        assert_eq!(limit(0, 10), 10);
        assert_eq!(limit(5, 10), 5);
        assert_eq!(limit(50, 10), 10);
        assert_eq!(short("hello", 5), "hello");
        assert_eq!(short("hello", 4), "hel…");
        assert_eq!(word(&json!({ "a": " x " }), "a"), "x");
        assert!(later(60) > now());
    }
}
