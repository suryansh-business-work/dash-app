//! The warm-up round. Every few minutes, for each organization: every mailbox that is switched on sends the mails that
//! are due (its day's quota spread over the sending window), every Gmail mailbox looks for what was sent to it, files it
//! the way a person who wanted it would and sometimes answers, and the health and status of each mailbox are worked out
//! from where its mail landed. Providers and the name system are reached through [`Services`], so tests play both.

use super::chance;
use super::compose;
use super::domain::{self, Dns};
use super::log::{self, New};
use super::plan::{
    DAY_MS, HEALTH_DAYS, MIN_SAMPLE, NOT_FOUND_AFTER_MS, Status, day_number, failure_rate,
    health_score, is_due, status_for, window_progress,
};
use super::pool::{self, Kind, Mailbox};
use super::provider::{Answer, Found, Outgoing, Provider, Refused, placement_of};
use super::settings::{self, Plan};
use crate::routes;
use axum::http::StatusCode;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};

const BY: &str = "warmup@communications";
/// How many waiting mails one mailbox looks for in a round.
const RECEIVE_BATCH: i64 = 25;
/// The most a round may take; another round starts after it.
const HOLD_MS: i64 = 10 * 60 * 1000;
/// The sends of this long are what the failure rate is worked out from.
const FAILURE_WINDOW_MS: i64 = DAY_MS;
/// Fewest sends before a failure rate may pause a mailbox.
const MIN_ATTEMPTS: i64 = MIN_SAMPLE;
pub const RUNS: &str = "_warmup_runs";

/// What the round needs from outside.
pub struct Services<'a> {
    pub provider: &'a dyn Provider,
    pub dns: &'a dyn Dns,
}

/// What one round did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub sent: i64,
    pub failed: i64,
    pub skipped: i64,
    pub found: i64,
    pub rescued: i64,
    pub replies: i64,
    pub paused: i64,
}

impl Report {
    pub fn json(self) -> Value {
        json!({ "sent": self.sent, "failed": self.failed, "skipped": self.skipped, "found": self.found,
            "rescued": self.rescued, "replies": self.replies, "paused": self.paused })
    }
}

fn actor() -> Actor {
    Actor::person(BY)
}

fn runs(records: &Records) -> mongodb::Collection<mongodb::bson::Document> {
    records.db.collection(RUNS)
}

/// One round at a time for an organization: a round started while another runs does nothing.
async fn lock(records: &Records, org: &str, now: i64) -> ApiResult<bool> {
    let until = DateTime::from_millis(now + HOLD_MS);
    let taken = runs(records)
        .update_one(
            doc! { "_id": org, "until": { "$lt": DateTime::from_millis(now) } },
            doc! { "$set": { "until": until } },
        )
        .await?;
    if taken.modified_count == 1 {
        return Ok(true);
    }
    Ok(runs(records)
        .insert_one(doc! { "_id": org, "until": until })
        .await
        .is_ok())
}

async fn unlock(records: &Records, org: &str) -> ApiResult<()> {
    runs(records)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { "until": DateTime::from_millis(0) } },
        )
        .await?;
    Ok(())
}

/// The scheduled round of one organization.
pub async fn round(
    records: &Records,
    org: &str,
    svc: &Services<'_>,
    now: i64,
) -> ApiResult<Report> {
    if !lock(records, org, now).await? {
        return Ok(Report::default());
    }
    let done = tick(records, org, svc, now, None).await;
    unlock(records, org).await?;
    done
}

/// Run now for one mailbox: it sends one mail now whatever the time of day, if its quota is not used up, and looks for
/// what waits for it.
pub async fn run_now(
    records: &Records,
    org: &str,
    svc: &Services<'_>,
    id: &str,
    now: i64,
) -> ApiResult<Value> {
    let m = pool::find(records, org, id).await?;
    if m.status == Status::Error {
        return Err(routes::refuse("Connect this mailbox again first."));
    }
    if !m.enabled {
        return Err(routes::refuse("Switch warm-up on for this mailbox first."));
    }
    if !lock(records, org, now).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "A warm-up round is running. Try again in a minute.",
        ));
    }
    let done = tick(records, org, svc, now, Some(id)).await;
    unlock(records, org).await?;
    Ok(done?.json())
}

/// One round. With `only`, just that mailbox, sending whatever the time.
pub async fn tick(
    records: &Records,
    org: &str,
    svc: &Services<'_>,
    now: i64,
    only: Option<&str>,
) -> ApiResult<Report> {
    let plan = settings::get(records, org).await?;
    let (clock, day_start) = settings::clock(records, org, &plan.timezone, now).await?;
    let progress = if only.is_some() {
        Some(1.0)
    } else {
        window_progress(clock, &plan.rules())
    };
    let mut report = Report::default();
    let boxes = pool::all(records, org).await?;
    send_due(
        records,
        org,
        svc,
        &plan,
        &boxes,
        (progress, day_start),
        now,
        only,
        &mut report,
    )
    .await?;
    let boxes = pool::all(records, org).await?;
    for m in boxes
        .iter()
        .filter(|m| m.is_live() && m.kind == Kind::Gmail && only.is_none_or(|id| id == m.id))
    {
        receive_for(records, org, svc, &plan, &boxes, m, now, &mut report).await?;
    }
    let boxes = pool::all(records, org).await?;
    refresh_health(records, org, &plan, &boxes, now, &mut report).await?;
    if only.is_none() {
        let boxes = pool::all(records, org).await?;
        domain::refresh_stale(records, org, svc.dns, &boxes, now).await?;
    }
    Ok(report)
}

/// Sends the mail each live mailbox is due to send: one per mailbox per round.
#[allow(clippy::too_many_arguments)]
async fn send_due(
    records: &Records,
    org: &str,
    svc: &Services<'_>,
    plan: &Plan,
    boxes: &[Mailbox],
    (progress, day_start): (Option<f64>, i64),
    now: i64,
    only: Option<&str>,
    report: &mut Report,
) -> ApiResult<()> {
    let rules = plan.rules();
    let sent = log::sent_since(records, org, day_start).await?;
    let receivers: Vec<&Mailbox> = boxes
        .iter()
        .filter(|m| m.is_live() && m.kind == Kind::Gmail)
        .collect();
    for m in boxes
        .iter()
        .filter(|m| m.is_live() && only.is_none_or(|id| id == m.id))
    {
        let done = sent.get(&m.id).copied().unwrap_or(0);
        if !is_due(m.quota(&rules, now), done, progress) {
            continue;
        }
        let others: Vec<&&Mailbox> = receivers.iter().filter(|r| r.id != m.id).collect();
        let Some(to) = chance::pick(&others) else {
            continue;
        };
        send_one(records, org, svc, plan, m, to, now, report).await?;
    }
    Ok(())
}

fn language_of(plan: &Plan, from: &Mailbox) -> String {
    let own = if from.languages.is_empty() {
        &plan.languages
    } else {
        &from.languages
    };
    chance::pick(own)
        .cloned()
        .unwrap_or_else(|| "english".to_owned())
}

#[allow(clippy::too_many_arguments)]
async fn send_one(
    records: &Records,
    org: &str,
    svc: &Services<'_>,
    plan: &Plan,
    from: &Mailbox,
    to: &Mailbox,
    now: i64,
    report: &mut Report,
) -> ApiResult<()> {
    let code = chance::tag();
    let mut row = New {
        kind: "send",
        from_mailbox: from.id.clone(),
        from_email: from.email.clone(),
        to_mailbox: to.id.clone(),
        to_email: to.email.clone(),
        subject: String::new(),
        status: "skipped",
        error: String::new(),
        tag: plan.tag.clone(),
        code: code.clone(),
        sent_ms: now,
    };
    let note = compose::language_note(records, org, &language_of(plan, from));
    let mail = match compose::new_mail(records, org, &from.email, &to.email, &note).await {
        Ok(mail) => mail,
        Err(why) => {
            row.error = why;
            report.skipped += 1;
            log::insert(records, org, &row).await?;
            return Ok(());
        }
    };
    row.subject = mail.subject.clone();
    let out = Outgoing {
        from: from.email.clone(),
        to: to.email.clone(),
        subject: mail.subject,
        text: format!("{}\n\n{} {code}", mail.body, plan.tag),
    };
    match svc.provider.send(org, from, &out).await {
        Ok(_) => {
            row.status = "sent";
            report.sent += 1;
        }
        Err(refused) => {
            row.status = "failed";
            row.error = refused.message.clone();
            report.failed += 1;
            note_refusal(records, org, from, &refused).await?;
        }
    }
    log::insert(records, org, &row).await?;
    Ok(())
}

/// A mailbox the provider no longer lets in stops until it is connected again.
async fn note_refusal(
    records: &Records,
    org: &str,
    m: &Mailbox,
    refused: &Refused,
) -> ApiResult<()> {
    if refused.sign_in {
        pool::stop_for_sign_in(records, org, m, &refused.message, &actor()).await?;
    }
    Ok(())
}

/// What the receiver does with each mail waiting for it: finds it, files it and sometimes answers.
#[allow(clippy::too_many_arguments)]
async fn receive_for(
    records: &Records,
    org: &str,
    svc: &Services<'_>,
    plan: &Plan,
    boxes: &[Mailbox],
    at: &Mailbox,
    now: i64,
    report: &mut Report,
) -> ApiResult<()> {
    for row in log::pending_for(records, org, &at.id, RECEIVE_BATCH, now).await? {
        let query = format!("\"{} {}\"", row.tag, row.code);
        let found = match svc.provider.find(org, at, &query).await {
            Ok(found) => found,
            Err(refused) => {
                note_refusal(records, org, at, &refused).await?;
                return Ok(());
            }
        };
        let Some(f) = found else {
            if now - row.sent_ms >= NOT_FOUND_AFTER_MS {
                let lost =
                    doc! { "placement": "not-found", "checkedAt": DateTime::from_millis(now) };
                log::set(records, org, &row.id, lost).await?;
            }
            continue;
        };
        report.found += 1;
        log::set(
            records,
            org,
            &row.id,
            log::found_set(&f.labels, &f.id, &f.thread, now),
        )
        .await?;
        match svc.provider.rescue(org, at, &f.id, &plan.label).await {
            Ok(()) => report.rescued += i64::from(placement_of(&f.labels) == "spam"),
            Err(refused) => {
                let why = format!("Could not file it: {}", refused.message);
                log::set(records, org, &row.id, doc! { "error": why }).await?;
                note_refusal(records, org, at, &refused).await?;
            }
        }
        let wants_reply =
            row.kind == "send" && chance::percent(at.reply_rate.unwrap_or(plan.reply_rate));
        let sender = boxes
            .iter()
            .find(|b| b.id == row.from_mailbox && b.kind == Kind::Gmail && b.is_live());
        if let (true, Some(sender)) = (wants_reply, sender) {
            reply_to(
                records, org, svc, plan, at, sender, &f, &row.id, now, report,
            )
            .await?;
        }
        if !at.is_live() {
            break;
        }
    }
    Ok(())
}

/// Reads the mail found, has the AI answer it and sends the answer in its thread.
#[allow(clippy::too_many_arguments)]
async fn reply_to(
    records: &Records,
    org: &str,
    svc: &Services<'_>,
    plan: &Plan,
    from: &Mailbox,
    to: &Mailbox,
    found: &Found,
    row_id: &str,
    now: i64,
    report: &mut Report,
) -> ApiResult<()> {
    let code = chance::tag();
    let mut row = New {
        kind: "reply",
        from_mailbox: from.id.clone(),
        from_email: from.email.clone(),
        to_mailbox: to.id.clone(),
        to_email: to.email.clone(),
        subject: String::new(),
        status: "skipped",
        error: String::new(),
        tag: plan.tag.clone(),
        code: code.clone(),
        sent_ms: now,
    };
    let original = match svc.provider.read(org, from, &found.id).await {
        Ok(o) => o,
        Err(refused) => {
            row.status = "failed";
            row.error = refused.message.clone();
            report.failed += 1;
            note_refusal(records, org, from, &refused).await?;
            log::insert(records, org, &row).await?;
            return Ok(());
        }
    };
    let subject = if original.subject.to_lowercase().starts_with("re:") {
        original.subject.clone()
    } else {
        format!("Re: {}", original.subject)
    };
    row.subject = subject.clone();
    let note = compose::language_note(records, org, &language_of(plan, from));
    let written = compose::reply(records, org, &from.email, &original, &note).await;
    let Ok(mail) = written else {
        row.error = written.err().unwrap_or_default();
        report.skipped += 1;
        log::insert(records, org, &row).await?;
        return Ok(());
    };
    let answer = Answer {
        from: from.email.clone(),
        to: to.email.clone(),
        subject,
        text: format!("{}\n\n{} {code}", mail.body, plan.tag),
        thread: found.thread.clone(),
        in_reply_to: found.message_id.clone(),
        references: format!("{} {}", found.references, found.message_id)
            .trim()
            .to_owned(),
    };
    match svc.provider.reply(org, from, &answer).await {
        Ok(_) => {
            row.status = "sent";
            report.replies += 1;
            log::set(records, org, row_id, doc! { "replied": true }).await?;
        }
        Err(refused) => {
            row.status = "failed";
            row.error = refused.message.clone();
            report.failed += 1;
            note_refusal(records, org, from, &refused).await?;
        }
    }
    log::insert(records, org, &row).await?;
    Ok(())
}

/// Health and status of every mailbox that is switched on, from the last seven days; a mailbox whose sends keep
/// failing is paused.
async fn refresh_health(
    records: &Records,
    org: &str,
    plan: &Plan,
    boxes: &[Mailbox],
    now: i64,
    report: &mut Report,
) -> ApiResult<()> {
    let places = log::placements(records, org, now - HEALTH_DAYS * DAY_MS).await?;
    let windows: Vec<(String, i64)> = boxes
        .iter()
        .filter(|m| m.is_live())
        .map(|m| {
            (
                m.id.clone(),
                (now - FAILURE_WINDOW_MS).max(m.resumed_ms.unwrap_or(0)),
            )
        })
        .collect();
    let failures = log::failures(records, org, &windows).await?;
    for m in boxes.iter().filter(|m| m.is_live()) {
        let (attempts, failed) = failures.get(&m.id).copied().unwrap_or((0, 0));
        let rate = failure_rate(failed, attempts);
        if attempts >= MIN_ATTEMPTS && rate > plan.pause_failure_rate {
            let why =
                format!("Paused automatically: {rate}% of sends failed in the last 24 hours.");
            let at = crate::rules::iso(now);
            pool::patch(records, org, &m.id, &actor(), |v| {
                v.insert("enabled".into(), json!(false));
                v.insert("status".into(), json!("paused"));
                v.insert("lastError".into(), json!(why));
                v.insert("lastErrorAt".into(), json!(at));
            })
            .await?;
            report.paused += 1;
            continue;
        }
        let count = |k: &str| {
            places
                .get(&m.id)
                .and_then(|p| p.get(k))
                .copied()
                .unwrap_or(0)
        };
        let good = count("inbox") + count("promotions") + count("other-tab");
        let health = health_score(good, good + count("spam") + count("not-found"));
        let status = status_for(health, day_number(m.started_ms, now));
        if health != m.health || status != m.status {
            pool::patch(records, org, &m.id, &actor(), |v| {
                v.insert("health".into(), json!(health));
                v.insert("status".into(), json!(status.as_str()));
            })
            .await?;
        }
    }
    Ok(())
}
