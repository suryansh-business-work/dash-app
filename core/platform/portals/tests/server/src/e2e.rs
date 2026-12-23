//! End to end runs, started from the portal by the platform team. The portal holds no GitHub token: starting a run is
//! a request to Integrations (`github.workflow-dispatch`, see [`crate::github`]) that starts the organization's
//! workflow with an id of its own (`dispatch_id`). The workflow sends its results to the CI intake with that id as
//! `run`, and the run record learns how it went from the test run that carries it. Each start is a record: who, when,
//! which suites and branch, and how it ended.
//!
//! The settings also hold the schedule (every day or one weekday, at a time of day in UTC), the safety mode for the
//! run (see [`crate::safety`]) and the Slack channel that hears of a failed run, chosen from the workspace's channels.

use crate::prefs::{self, Saved, channel_ok, host_ok, ref_ok, repo_ok, time_ok};
use crate::util::{Values, Who, field, int, live, now, text};
use crate::{github, safety};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SETTINGS: &str = "tests_e2e_settings";
pub const MODULE: &str = "e2e-runs";
/// A run that is not over.
const ACTIVE: [&str; 2] = ["starting", "started"];
/// The test runs this portal hears of, to know how an end to end run went.
pub const HEARD: &str = "tests.test-runs.*";
const SCHEDULER: &str = "schedule@tests";
const SWEEPER: &str = "sweep@tests";
const MAX_SUITES: usize = 50;

fn minutes() -> u32 {
    90
}

fn frequency() -> String {
    "daily".into()
}

fn at() -> String {
    "02:00".into()
}

fn branch() -> String {
    "main".into()
}

/// What the platform team decides about end to end runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct E2eSettings {
    /// The project (its id) the runs belong to; its CI token sends the results.
    pub project: String,
    /// The repository of the CI, `owner/name`.
    pub repo: String,
    /// The workflow's file name, such as e2e.yml. It must take the inputs dispatch_id, suites and safety_mode.
    pub workflow: String,
    /// The branch or tag the workflow runs on.
    #[serde(rename = "ref")]
    pub git_ref: String,
    /// The suites a run takes when none is chosen; none means every suite.
    pub suites: Vec<String>,
    /// Start a run by itself.
    pub schedule: bool,
    /// daily or weekly.
    pub frequency: String,
    /// HH:MM, UTC.
    pub time_of_day: String,
    /// The weekday of a weekly run, 0 for Sunday to 6.
    pub weekday: u32,
    /// Hold the organization's outgoing messages while a run is on.
    pub mute_messages: bool,
    /// Hold one-time codes while a run is on.
    pub hold_otp: bool,
    /// After a run, throw away the held messages of the test accounts.
    pub purge_after: bool,
    /// The email domain of the test accounts.
    pub test_domain: String,
    /// The phone number (with its country code) of the test accounts.
    pub test_phone: String,
    /// The longest a run may take; the safety mode ends then and a run without results is timed out.
    #[serde(default = "minutes")]
    pub safety_minutes: u32,
    /// Tell a Slack channel when a run fails.
    pub alert: bool,
    /// The id of the channel, from the workspace's list.
    pub slack_channel: String,
    /// Its name, as shown.
    pub slack_channel_name: String,
}

impl Default for E2eSettings {
    fn default() -> Self {
        Self {
            project: String::new(),
            repo: String::new(),
            workflow: String::new(),
            git_ref: branch(),
            suites: Vec::new(),
            schedule: false,
            frequency: frequency(),
            time_of_day: at(),
            weekday: 1,
            mute_messages: false,
            hold_otp: false,
            purge_after: false,
            test_domain: String::new(),
            test_phone: String::new(),
            safety_minutes: minutes(),
            alert: false,
            slack_channel: String::new(),
            slack_channel_name: String::new(),
        }
    }
}

fn phone_ok(s: &str) -> bool {
    let digits = s.chars().filter(char::is_ascii_digit).count();
    s.len() <= 20
        && (8..=15).contains(&digits)
        && s.chars()
            .enumerate()
            .all(|(i, c)| c.is_ascii_digit() || (i == 0 && c == '+'))
}

impl E2eSettings {
    /// Does a run change what the organization sends at all?
    pub fn wants_safety(&self) -> bool {
        self.mute_messages || self.hold_otp || self.purge_after
    }

    fn can_start(&self) -> bool {
        !self.repo.is_empty() && !self.workflow.is_empty() && !self.project.is_empty()
    }

    fn check(&self) -> ApiResult<()> {
        if !self.repo.is_empty() && !repo_ok(&self.repo) {
            return Err(field("repo", "Write the repository like owner/name."));
        }
        if !self.workflow.is_empty() && !prefs::name_ok(&self.workflow) {
            return Err(field(
                "workflow",
                "Write the workflow's file name, like e2e.yml.",
            ));
        }
        if !ref_ok(&self.git_ref) {
            return Err(field("ref", "Write a branch or tag, like main."));
        }
        check_suites(&self.suites).map_err(|m| field("suites", m))?;
        if !["daily", "weekly"].contains(&self.frequency.as_str()) {
            return Err(field("frequency", "Choose daily or weekly."));
        }
        if !time_ok(&self.time_of_day) {
            return Err(field("timeOfDay", "Write the time like 02:30."));
        }
        if self.weekday > 6 {
            return Err(field("weekday", "Choose a day of the week."));
        }
        if self.schedule && !self.can_start() {
            return Err(field(
                "schedule",
                "Choose the project, repository and workflow before it runs by itself.",
            ));
        }
        if !(10..=720).contains(&self.safety_minutes) {
            return Err(field("safetyMinutes", "Use 10 to 720 minutes."));
        }
        if !self.test_domain.is_empty() && !host_ok(&self.test_domain) {
            return Err(field(
                "testDomain",
                "Write the domain only, like example.com.",
            ));
        }
        if !self.test_phone.is_empty() && !phone_ok(&self.test_phone) {
            return Err(field(
                "testPhone",
                "Write the number with its country code, like +15550100.",
            ));
        }
        if self.purge_after && self.test_domain.is_empty() && self.test_phone.is_empty() {
            return Err(field(
                "purgeAfter",
                "Say which test accounts to clear: their domain or phone number.",
            ));
        }
        if self.slack_channel_name.chars().count() > 80 {
            return Err(field("slackChannelName", "Use at most 80 characters."));
        }
        if !self.slack_channel.is_empty() && !channel_ok(&self.slack_channel) {
            return Err(field("slackChannel", "Choose a channel of the workspace."));
        }
        if self.alert && self.slack_channel.is_empty() {
            return Err(field("slackChannel", "Choose the channel to tell."));
        }
        Ok(())
    }
}

fn check_suites(suites: &[String]) -> Result<(), String> {
    if suites.len() > MAX_SUITES
        || suites.iter().any(|s| {
            s.trim().is_empty() || s.chars().count() > 100 || s.chars().any(char::is_control)
        })
    {
        return Err(format!(
            "Use up to {MAX_SUITES} suites, each a line of at most 100 characters."
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    pub settings: E2eSettings,
    pub version: i64,
}

pub async fn settings(records: &Records, org: &str, who: &Who) -> ApiResult<Saved<E2eSettings>> {
    who.must_be_platform("read the end to end settings")?;
    prefs::get(records, SETTINGS, org).await
}

pub async fn save(
    records: &Records,
    org: &str,
    who: &Who,
    input: &Save,
) -> ApiResult<Saved<E2eSettings>> {
    who.must_be_platform("change the end to end settings")?;
    input.settings.check()?;
    if !input.settings.project.is_empty() {
        live(records, org, "projects", &input.settings.project)
            .await
            .map_err(|_| field("project", "Choose a project of this organization."))?;
    }
    prefs::put(records, SETTINGS, org, who, &input.settings, input.version).await
}

/// What starts a run; what is left out comes from the settings.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Start {
    pub project: String,
    pub suites: Option<Vec<String>>,
    #[serde(rename = "ref")]
    pub git_ref: String,
}

pub async fn start(
    records: &Records,
    org: &str,
    who: &Who,
    input: &Start,
) -> ApiResult<RecordView> {
    who.must_be_platform("start end to end runs")?;
    launch(records, org, &who.email, "manual", input).await
}

fn conflict(why: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, why)
}

/// The run of the organization that is not over, if one started lately enough to still be going.
async fn going(records: &Records, org: &str, minutes: u32) -> ApiResult<Option<RecordView>> {
    let cutoff =
        DateTime::from_millis(DateTime::now().timestamp_millis() - i64::from(minutes) * 60_000);
    let found = records
        .coll(MODULE)
        .find_one(doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": { "$in": ACTIVE.to_vec() }, "createdAt": { "$gt": cutoff } })
        .await?;
    Ok(found.as_ref().map(RecordView::from_doc))
}

async fn launch(
    records: &Records,
    org: &str,
    by: &str,
    trigger: &str,
    input: &Start,
) -> ApiResult<RecordView> {
    let s = prefs::get::<E2eSettings>(records, SETTINGS, org)
        .await?
        .settings;
    if s.repo.is_empty() || s.workflow.is_empty() {
        return Err(field(
            "repo",
            "Choose the repository and workflow under End to end settings first.",
        ));
    }
    let project = if input.project.is_empty() {
        &s.project
    } else {
        &input.project
    };
    let found = live(records, org, "projects", project)
        .await
        .map_err(|_| field("project", "Choose a project."))?;
    if found.values.get("archived") == Some(&json!(true)) {
        return Err(field("project", "This project is archived."));
    }
    let suites = input.suites.clone().unwrap_or_else(|| s.suites.clone());
    check_suites(&suites).map_err(|m| field("suites", m))?;
    let git_ref = if input.git_ref.is_empty() {
        s.git_ref.clone()
    } else {
        input.git_ref.clone()
    };
    if !ref_ok(&git_ref) {
        return Err(field("ref", "Write a branch or tag, like main."));
    }
    if going(records, org, s.safety_minutes).await?.is_some() {
        return Err(conflict(
            "An end to end run is already going. Wait for its results.",
        ));
    }
    let dispatch = token(12);
    let made = records
        .create(
            org,
            MODULE,
            &obj(json!({
                "title": format!("End to end on {git_ref}"), "project": project, "status": "starting", "trigger": trigger,
                "ref": git_ref, "suites": suites, "dispatchId": dispatch, "startedBy": by, "safety": s.wants_safety(),
            })),
            None,
            &Actor::person(by),
        )
        .await?;
    // The mode is on before the workflow starts, so nothing it does can reach a real person.
    safety::begin(records, org, &s, &made.id, by).await?;
    let inputs = json!({
        "dispatch_id": dispatch, "suites": suites.join(","), "safety_mode": if s.wants_safety() { "true" } else { "false" },
    });
    let sent = github::Workflow {
        repo: &s.repo,
        workflow: &s.workflow,
        git_ref: &git_ref,
        inputs,
    };
    match github::dispatch(records, org, by, &sent).await {
        Ok(()) => set(records, org, &made.id, json!({ "status": "started" })).await,
        Err(e) => {
            let why = e.message.clone();
            set(
                records,
                org,
                &made.id,
                json!({ "status": "error", "message": why, "finishedAt": now() }),
            )
            .await?;
            safety::end(records, org, &made.id, "The run did not start.", by).await?;
            Err(e)
        }
    }
}

fn obj(v: Value) -> Values {
    v.as_object().cloned().unwrap_or_default()
}

async fn set(records: &Records, org: &str, id: &str, changes: Value) -> ApiResult<RecordView> {
    let changes = obj(changes);
    crate::util::change(
        records,
        org,
        MODULE,
        id,
        &Actor::person("tests@events"),
        |v| {
            v.extend(changes.clone());
        },
    )
    .await
}

/// The newest runs, with their projects, and what the safety mode says now.
pub async fn list(records: &Records, org: &str, who: &Who) -> ApiResult<Value> {
    who.must_be_platform("see the end to end runs")?;
    let rows: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null })
        .sort(doc! { "createdAt": -1 })
        .limit(50)
        .await?
        .try_collect()
        .await?;
    let mut items: Vec<RecordView> = rows.iter().map(RecordView::from_doc).collect();
    records
        .with_refs(org, records.module(MODULE)?, &mut items)
        .await?;
    let s = prefs::get::<E2eSettings>(records, SETTINGS, org)
        .await?
        .settings;
    let mode = safety::current(records, org).await?;
    Ok(json!({
        "items": items.iter().map(RecordView::json).collect::<Vec<_>>(),
        "ready": s.can_start(),
        "safety": mode.map(|m| m.json()),
        "suites": s.suites,
        "ref": s.git_ref,
        "project": s.project,
    }))
}

pub async fn end_safety(records: &Records, org: &str, who: &Who) -> ApiResult<Value> {
    who.must_be_platform("end the safety mode")?;
    let was = safety::end(records, org, "", "Ended by hand.", &who.email).await?;
    Ok(json!({ "ended": was }))
}

pub async fn channels(records: &Records, org: &str, who: &Who) -> ApiResult<Value> {
    who.must_be_platform("read the Slack workspace")?;
    github::channels(records, org, &who.email).await
}

/// A finished test run that carries the id of an end to end run settles it, once its results are in.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !ev.kind.starts_with("tests.test-runs.") || ev.source != "tests" {
        return Ok(());
    }
    let (Some(id), Some(v)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    let key = text(v, "runKey");
    let status = match text(v, "status") {
        s @ ("passed" | "failed") => s,
        _ => return Ok(()),
    };
    if key.is_empty() {
        return Ok(());
    }
    let found = records
        .coll(MODULE)
        .find_one(doc! { "orgId": &ev.org_id, "deletedAt": Bson::Null, "values.dispatchId": key })
        .await?;
    let Some(run) = found.as_ref().map(RecordView::from_doc) else {
        return Ok(());
    };
    if !["started", "passed", "failed"].contains(&text(&run.values, "status")) {
        return Ok(());
    }
    let mut message = String::new();
    if status == "failed" {
        message = format!("{} of {} tests failed.", int(v, "failed"), int(v, "total"));
    }
    let settled = set(
        records,
        &ev.org_id,
        &run.id,
        json!({ "status": status, "testRun": id, "message": message, "finishedAt": now() }),
    )
    .await?;
    safety::end(records, &ev.org_id, &run.id, "The run is over.", SWEEPER).await?;
    if status == "failed" {
        tell(records, &ev.org_id, &settled).await?;
    }
    Ok(())
}

/// Tells the chosen Slack channel that a run failed, once: the message is a record that Communications posts.
async fn tell(records: &Records, org: &str, run: &RecordView) -> ApiResult<()> {
    if run.values.get("alerted") == Some(&json!(true)) {
        return Ok(());
    }
    let s = prefs::get::<E2eSettings>(records, SETTINGS, org)
        .await?
        .settings;
    if !s.alert || s.slack_channel.is_empty() {
        return Ok(());
    }
    set(records, org, &run.id, json!({ "alerted": true })).await?;
    let why = text(&run.values, "message");
    let body = format!(
        "The end to end run on {} {}. {why}",
        text(&run.values, "ref"),
        if text(&run.values, "status") == "timed-out" {
            "gave no results in time"
        } else {
            "failed"
        },
    );
    records
        .create(
            org,
            "alerts",
            &obj(json!({ "title": format!("{} failed", text(&run.values, "title")), "channel": s.slack_channel, "text": body.trim(), "status": "queued", "run": run.id })),
            None,
            &Actor::person("tests@events"),
        )
        .await?;
    Ok(())
}

/// The day number (days since 1970) a scheduled run is due, if one is due now and has not started today.
pub fn due(s: &E2eSettings, now_ms: i64, last_day: i64) -> Option<i64> {
    const DAY: i64 = 86_400_000;
    let day = now_ms.div_euclid(DAY);
    // 1 January 1970 was a Thursday.
    let weekday = u32::try_from((day + 4).rem_euclid(7)).unwrap_or(0);
    let minute = now_ms.rem_euclid(DAY) / 60_000;
    let (h, m) = s.time_of_day.split_once(':')?;
    let at = i64::from(h.parse::<u32>().ok()?) * 60 + i64::from(m.parse::<u32>().ok()?);
    let today = s.frequency == "daily" || weekday == s.weekday;
    (s.schedule && s.can_start() && today && minute >= at && day != last_day).then_some(day)
}

/// Once a minute: starts the run that is due, times out runs that never reported, ends a safety mode whose time is up.
pub async fn tick(records: &Records) -> Result<(), String> {
    for org in portal_engine::schedule::orgs(records).await? {
        if let Err(e) = tick_org(records, &org).await {
            tracing::warn!(org, error = %e.message, "the end to end schedule did not finish");
        }
    }
    Ok(())
}

async fn tick_org(records: &Records, org: &str) -> ApiResult<()> {
    let s = prefs::get::<E2eSettings>(records, SETTINGS, org)
        .await?
        .settings;
    sweep(records, org, &s).await?;
    safety::expire(records, org).await?;
    let table = records.db.collection::<Document>(SETTINGS);
    let last = table
        .find_one(doc! { "_id": org })
        .await?
        .and_then(|d| d.get_i64("lastDay").ok())
        .unwrap_or(-1);
    let Some(day) = due(&s, DateTime::now().timestamp_millis(), last) else {
        return Ok(());
    };
    // One replica takes the day; the others find it taken.
    let taken = table
        .update_one(
            doc! { "_id": org, "lastDay": { "$ne": day } },
            doc! { "$set": { "lastDay": day } },
        )
        .await?;
    if taken.matched_count == 1
        && let Err(e) = launch(records, org, SCHEDULER, "schedule", &Start::default()).await
    {
        tracing::warn!(org, error = %e.message, "the scheduled end to end run did not start");
    }
    Ok(())
}

/// Runs that started and gave no results in time are over.
async fn sweep(records: &Records, org: &str, s: &E2eSettings) -> ApiResult<()> {
    let cutoff = DateTime::from_millis(
        DateTime::now().timestamp_millis() - i64::from(s.safety_minutes) * 60_000,
    );
    let rows: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": { "$in": ACTIVE.to_vec() }, "createdAt": { "$lte": cutoff } })
        .limit(20)
        .await?
        .try_collect()
        .await?;
    for d in &rows {
        let run = RecordView::from_doc(d);
        let why = format!("No results came in {} minutes.", s.safety_minutes);
        let done = set(
            records,
            org,
            &run.id,
            json!({ "status": "timed-out", "message": why, "finishedAt": now() }),
        )
        .await?;
        safety::end(records, org, &run.id, "The run timed out.", SWEEPER).await?;
        tell(records, org, &done).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scheduled_run_is_due_once_a_day_at_its_time() {
        let mut s = E2eSettings {
            schedule: true,
            project: "p".into(),
            repo: "a/b".into(),
            workflow: "e2e.yml".into(),
            time_of_day: "02:30".into(),
            ..E2eSettings::default()
        };
        // Monday 5 January 1970 is day 4; 02:29 and 02:30.
        let day = 4_i64;
        let at = |h: i64, m: i64| day * 86_400_000 + (h * 60 + m) * 60_000;
        assert_eq!(due(&s, at(2, 29), -1), None);
        assert_eq!(due(&s, at(2, 30), -1), Some(day));
        assert_eq!(due(&s, at(23, 0), -1), Some(day));
        assert_eq!(due(&s, at(23, 0), day), None);
        // Weekly: Monday is 1.
        s.frequency = "weekly".into();
        s.weekday = 1;
        assert_eq!(due(&s, at(3, 0), -1), Some(day));
        s.weekday = 2;
        assert_eq!(due(&s, at(3, 0), -1), None);
        s.weekday = 1;
        s.schedule = false;
        assert_eq!(due(&s, at(3, 0), -1), None);
        s.schedule = true;
        s.repo.clear();
        assert_eq!(due(&s, at(3, 0), -1), None);
        s.repo = "a/b".into();
        s.time_of_day = "oops".into();
        assert_eq!(due(&s, at(3, 0), -1), None);
        s.time_of_day = "x:30".into();
        assert_eq!(due(&s, at(3, 0), -1), None);
        s.time_of_day = "02:xx".into();
        assert_eq!(due(&s, at(3, 0), -1), None);
        assert!(
            !phone_ok("12345")
                && phone_ok("+15550100")
                && !phone_ok("+1 555 0100")
                && !phone_ok("1+5550100")
        );
    }

    #[test]
    fn settings_must_make_sense_before_they_are_saved() {
        assert!(E2eSettings::default().check().is_ok());
        let bad = |edit: fn(&mut E2eSettings)| {
            let mut s = E2eSettings::default();
            edit(&mut s);
            s.check().unwrap_err().extra.unwrap().1
        };
        assert!(bad(|s| s.repo = "acme".into())["repo"].is_string());
        assert!(bad(|s| s.workflow = "a b".into())["workflow"].is_string());
        assert!(bad(|s| s.git_ref = "a..b".into())["ref"].is_string());
        assert!(bad(|s| s.suites = vec![String::new()])["suites"].is_string());
        assert!(bad(|s| s.suites = vec!["x".repeat(101)])["suites"].is_string());
        assert!(bad(|s| s.suites = vec!["x".into(); 51])["suites"].is_string());
        assert!(bad(|s| s.frequency = "hourly".into())["frequency"].is_string());
        assert!(bad(|s| s.time_of_day = "25:00".into())["timeOfDay"].is_string());
        assert!(bad(|s| s.weekday = 7)["weekday"].is_string());
        assert!(bad(|s| s.schedule = true)["schedule"].is_string());
        assert!(bad(|s| s.safety_minutes = 5)["safetyMinutes"].is_string());
        assert!(bad(|s| s.test_domain = "nodot".into())["testDomain"].is_string());
        assert!(bad(|s| s.test_phone = "123".into())["testPhone"].is_string());
        assert!(bad(|s| s.purge_after = true)["purgeAfter"].is_string());
        assert!(bad(|s| s.slack_channel_name = "x".repeat(81))["slackChannelName"].is_string());
        assert!(bad(|s| s.slack_channel = "#builds".into())["slackChannel"].is_string());
        assert!(bad(|s| s.alert = true)["slackChannel"].is_string());
        let ok = E2eSettings {
            project: "p".into(),
            repo: "a/b".into(),
            workflow: "e2e.yml".into(),
            schedule: true,
            mute_messages: true,
            purge_after: true,
            test_domain: "example.com".into(),
            alert: true,
            slack_channel: "C01BUILDS".into(),
            ..E2eSettings::default()
        };
        assert!(ok.check().is_ok() && ok.wants_safety());
        assert!(!E2eSettings::default().wants_safety());
    }

    #[test]
    fn settings_saved_before_a_new_one_existed_still_count() {
        let old = json!({ "repo": "a/b", "workflow": "e2e.yml" });
        let s: E2eSettings = serde_json::from_value(old).unwrap();
        assert_eq!(
            (s.safety_minutes, s.git_ref.as_str(), s.frequency.as_str()),
            (90, "main", "daily")
        );
    }
}
