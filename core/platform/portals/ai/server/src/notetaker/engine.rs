//! The scheduler of the Note Taker, in the style of the campaign engine: every few seconds, for each organization, it
//! moves due meetings into the queue, sends queued ones to the capture worker, follows the ones in a meeting (the
//! worker's callbacks are the main news, asking it is the fallback), and turns finished recordings into notes.
//! Every step reads the meeting again and changes it only from the status it expects, so a callback, a person and the
//! scheduler can meet on one meeting without undoing each other.

use super::platform::{Rules, portal_of, too_late};
use super::settings::{self, Settings};
use super::store::{self, MEETINGS};
use super::worker::{self, CaptureWorker, SessionView, StartRequest, WorkerError};
use crate::desk::{Desk, clash};
use crate::util::{flag, instant_ms, iso, now_ms, num, text, text_or};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::schedule::orgs;
use serde_json::{Map, Value};

/// Meetings sent to the worker in one round.
const STARTS_PER_TICK: usize = 5;
/// A meeting that could not be started this long after its time fails.
const GIVE_UP_MS: i64 = 30 * 60_000;
/// A recording that sent no news for this long is asked about.
const QUIET_MS: i64 = 60_000;
/// Waiting for the last parts of a recording, then notes are written from what arrived.
const PARTS_WAIT_MS: i64 = 30 * 60_000;
/// Extra time past the longest meeting before the note taker is told to leave.
const OVERRUN_MS: i64 = 10 * 60_000;

pub async fn tick(records: Records) -> Result<(), String> {
    let mut first = None;
    for org in orgs(&records).await? {
        if let Err(e) = round(&records, &org).await {
            first.get_or_insert(e.message);
        }
    }
    first.map_or(Ok(()), Err)
}

/// Meetings of the organization in these statuses, oldest start first.
async fn with_status(
    records: &Records,
    org: &str,
    statuses: &[&str],
    limit: i64,
) -> ApiResult<Vec<RecordView>> {
    let mut rows = records
        .coll(MEETINGS)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": { "$in": statuses.to_vec() } })
        .sort(doc! { "values.scheduledAt": 1 })
        .limit(limit)
        .await?;
    let mut out = Vec::new();
    while rows.advance().await? {
        out.push(RecordView::from_doc(&rows.deserialize_current()?));
    }
    Ok(out)
}

async fn round(records: &Records, org: &str) -> ApiResult<()> {
    let s = settings::load(records, org).await?;
    let cap = worker::open(records);
    let mut first: Option<ApiError> = None;
    let mut note = |r: ApiResult<()>| {
        if let Err(e) = r {
            first.get_or_insert(e);
        }
    };
    for m in with_status(records, org, &["scheduled"], 200).await? {
        if instant_ms(&text_or(&m.values, "scheduledAt")).is_some_and(|t| t <= now_ms()) {
            note(queue(records, org, &m).await);
        }
    }
    if s.enabled {
        let rules = Rules::load(records).await?;
        let mut started = 0;
        for m in with_status(records, org, &["queued"], 200).await? {
            if started == STARTS_PER_TICK {
                break;
            }
            let portal = portal_of(&m.values);
            if let Some(why) = rules.holds(records, &portal).await? {
                if too_late(&m.values, GIVE_UP_MS) {
                    note(fail(records, org, &m.id, "NOT_ALLOWED_NOW", &why).await);
                }
                continue;
            }
            started += 1;
            let s = rules.named(&s, &portal);
            note(begin(records, org, &m, &s, cap.as_ref()).await);
        }
    }
    for m in with_status(
        records,
        org,
        &["joining", "waiting-admission", "recording"],
        100,
    )
    .await?
    {
        note(watch(records, org, &m, &s, cap.as_ref()).await);
    }
    for m in with_status(records, org, &["processing"], 50).await? {
        note(finish(records, org, &m, &s, cap.as_ref()).await);
    }
    first.map_or(Ok(()), Err)
}

async fn queue(records: &Records, org: &str, m: &RecordView) -> ApiResult<()> {
    let moved = store::change(records, org, &m.id, store::ACTOR, |c| {
        if text_or(&c.values, "status") != "scheduled" {
            return Ok(Map::new());
        }
        let mut set = Map::new();
        set.insert("status".into(), "queued".into());
        Ok(set)
    })
    .await?;
    if text_or(&moved.values, "status") == "queued" {
        store::log(records, org, &m.id, store::ACTOR, "queued", "its time came").await;
    }
    Ok(())
}

/// Ends a meeting that cannot go on, with a code and a reason a person can read.
pub async fn fail(
    records: &Records,
    org: &str,
    id: &str,
    code: &str,
    reason: &str,
) -> ApiResult<()> {
    let (code, reason) = (
        code.to_owned(),
        reason.chars().take(500).collect::<String>(),
    );
    let done = store::change(records, org, id, store::ACTOR, |c| {
        if ![
            "queued",
            "joining",
            "waiting-admission",
            "recording",
            "processing",
        ]
        .contains(&text_or(&c.values, "status").as_str())
        {
            return Ok(Map::new());
        }
        let mut set = Map::new();
        set.insert("status".into(), "failed".into());
        set.insert("failureCode".into(), code.clone().into());
        set.insert("failureReason".into(), reason.clone().into());
        set.insert("endedAt".into(), iso(now_ms()).into());
        Ok(set)
    })
    .await?;
    if text_or(&done.values, "status") == "failed" {
        store::log(
            records,
            org,
            id,
            store::ACTOR,
            "failed",
            &format!("{code}: {reason}"),
        )
        .await;
    }
    Ok(())
}

async fn begin(
    records: &Records,
    org: &str,
    m: &RecordView,
    s: &Settings,
    cap: &dyn CaptureWorker,
) -> ApiResult<()> {
    let v = &m.values;
    #[allow(clippy::cast_possible_truncation)]
    let attempt = num(v, "joinAttempts").map_or(0, |n| n as i64) + 1;
    let session = format!("{}-{attempt}", m.id);
    let request = StartRequest {
        id: session.clone(),
        org: org.to_owned(),
        meeting_url: text_or(v, "meetUrl"),
        display_name: s.bot_name.clone(),
        language: text_or(v, "language"),
        max_minutes: s.max_minutes,
        segment_seconds: s.segment_seconds,
        alone_minutes: s.alone_minutes,
        consent_message: s.consent_words(),
        audio_retention_hours: s.audio_hours,
        callback: worker::callback_for(org),
    };
    match cap.start(&request).await {
        Ok(_) => {
            let moved = store::change(records, org, &m.id, store::ACTOR, |c| {
                if text_or(&c.values, "status") != "queued" {
                    return Err(clash("This meeting is no longer waiting."));
                }
                let mut set = Map::new();
                set.insert("status".into(), "joining".into());
                set.insert("sessionId".into(), session.clone().into());
                set.insert("joinAttempts".into(), attempt.into());
                set.insert("stopRequested".into(), false.into());
                set.insert("segmentsTotal".into(), 0.into());
                set.insert("segmentsDone".into(), 0.into());
                set.insert("startedAt".into(), iso(now_ms()).into());
                for k in ["failureCode", "failureReason", "admittedAt", "endedAt"] {
                    set.insert(k.into(), Value::Null);
                }
                Ok(set)
            })
            .await;
            match moved {
                Ok(_) => {
                    store::purge_transcript(records, org, &m.id).await?;
                    store::log(
                        records,
                        org,
                        &m.id,
                        store::ACTOR,
                        "joining",
                        &format!("attempt {attempt}"),
                    )
                    .await;
                    Ok(())
                }
                Err(e) => {
                    let _ = cap.forget(&session).await;
                    Err(e)
                }
            }
        }
        Err(e) if e.waits() => {
            if too_late(v, GIVE_UP_MS) {
                fail(records, org, &m.id, "WORKER_UNAVAILABLE", &e.text()).await
            } else {
                Ok(())
            }
        }
        Err(e) => {
            let code = match &e {
                WorkerError::Refused { code, .. } => code.clone(),
                _ => "START_FAILED".into(),
            };
            fail(records, org, &m.id, &code, &e.text()).await
        }
    }
}

fn to(set: &mut Map<String, Value>, status: &str) {
    set.insert("status".into(), status.into());
}

/// How far into a meeting a state is: a late news about an early state does not move a meeting back.
fn rank(status: &str) -> u8 {
    match status {
        "joining" => 1,
        "waiting-admission" => 2,
        "recording" => 3,
        _ => 0,
    }
}

/// What a news from the worker changes on the meeting of that session; nothing for another session or a meeting that is
/// not in a meeting any more. Answers the meeting as it is.
pub async fn apply_view(
    records: &Records,
    org: &str,
    id: &str,
    session: &str,
    view: &SessionView,
) -> ApiResult<RecordView> {
    let now = iso(now_ms());
    let mut was = String::new();
    let after = store::change(records, org, id, store::ACTOR, |c| {
        let v = &c.values;
        let status = text_or(v, "status");
        was.clone_from(&status);
        if text(v, "sessionId").as_deref() != Some(session) || rank(&status) == 0 {
            return Ok(Map::new());
        }
        let mut set = Map::new();
        match view.state.as_str() {
            "LAUNCHING" | "JOINING" if rank(&status) <= 1 => to(&mut set, "joining"),
            "WAITING_ADMISSION" if rank(&status) <= 2 => to(&mut set, "waiting-admission"),
            "IN_MEETING" => {
                to(&mut set, "recording");
                if text(v, "admittedAt").is_none() {
                    set.insert(
                        "admittedAt".into(),
                        view.admitted_at
                            .clone()
                            .unwrap_or_else(|| now.clone())
                            .into(),
                    );
                }
            }
            "LEFT" => {
                to(&mut set, "processing");
                set.insert(
                    "endedAt".into(),
                    view.ended_at.clone().unwrap_or_else(|| now.clone()).into(),
                );
            }
            "FAILED" => {
                let code = view.reason_code.clone().unwrap_or_else(|| "FAILED".into());
                let why = view
                    .reason
                    .clone()
                    .unwrap_or_else(|| "The note taker could not stay in the meeting.".into());
                set.insert("failureCode".into(), code.into());
                set.insert("failureReason".into(), why.into());
                set.insert(
                    "endedAt".into(),
                    view.ended_at.clone().unwrap_or_else(|| now.clone()).into(),
                );
                // What was recorded before it went wrong is still turned into notes.
                to(
                    &mut set,
                    if view.segments_total > 0 {
                        "processing"
                    } else {
                        "failed"
                    },
                );
            }
            _ => {}
        }
        if !set.is_empty() {
            if view.segments_total > 0 {
                set.insert("segmentsTotal".into(), view.segments_total.into());
            }
            if view.recorded_seconds > 0.0 {
                set.insert(
                    "durationSeconds".into(),
                    view.recorded_seconds.round().into(),
                );
            }
        }
        Ok(set)
    })
    .await?;
    let now_status = text_or(&after.values, "status");
    if now_status != was && text(&after.values, "sessionId").as_deref() == Some(session) {
        store::log(
            records,
            org,
            id,
            store::ACTOR,
            &now_status,
            &view.reason.clone().unwrap_or_default(),
        )
        .await;
    }
    Ok(after)
}

/// Asks the worker to leave and takes in its answer. A worker that cannot be asked now is asked again by the next round.
pub async fn stop_session(records: &Records, org: &str, m: &RecordView) -> ApiResult<RecordView> {
    let Some(session) = text(&m.values, "sessionId") else {
        return Ok(m.clone());
    };
    let cap = worker::open(records);
    match cap.stop(&session).await {
        Ok(view) => apply_view(records, org, &m.id, &session, &view).await,
        Err(WorkerError::Gone) => lost(records, org, m, &session).await,
        Err(_) => store::meeting(records, org, &m.id).await,
    }
}

/// The worker does not know the session: what it already sent is turned into notes, else the meeting failed.
async fn lost(
    records: &Records,
    org: &str,
    m: &RecordView,
    session: &str,
) -> ApiResult<RecordView> {
    let parts = i64::try_from(store::parts(records, org, &m.id).await?.len()).unwrap_or(0);
    let view = SessionView {
        state: if parts > 0 { "LEFT" } else { "FAILED" }.into(),
        reason_code: Some("SESSION_LOST".into()),
        reason: Some("The meeting capture service lost this meeting.".into()),
        segments_total: parts,
        ..SessionView::default()
    };
    apply_view(records, org, &m.id, session, &view).await
}

async fn watch(
    records: &Records,
    org: &str,
    m: &RecordView,
    s: &Settings,
    cap: &dyn CaptureWorker,
) -> ApiResult<()> {
    let v = &m.values;
    let Some(session) = text(v, "sessionId") else {
        return fail(
            records,
            org,
            &m.id,
            "NO_SESSION",
            "The note taker lost track of this meeting.",
        )
        .await;
    };
    let long = text(v, "admittedAt")
        .and_then(|t| instant_ms(&t))
        .is_some_and(|t| now_ms() - t > s.max_minutes * 60_000 + OVERRUN_MS);
    if flag(v, "stopRequested", false) || long {
        stop_session(records, org, m).await?;
        return Ok(());
    }
    let quiet = instant_ms(&m.updated_at).is_none_or(|t| now_ms() - t > QUIET_MS);
    if !quiet {
        return Ok(());
    }
    match cap.status(&session).await {
        Ok(view) => {
            apply_view(records, org, &m.id, &session, &view).await?;
        }
        Err(WorkerError::Gone) => {
            lost(records, org, m, &session).await?;
        }
        Err(_) => {}
    }
    Ok(())
}

/// Writes the notes of a meeting whose recording is over, once every part has come in.
async fn finish(
    records: &Records,
    org: &str,
    m: &RecordView,
    s: &Settings,
    cap: &dyn CaptureWorker,
) -> ApiResult<()> {
    let v = &m.values;
    let from_bot =
        text_or(v, "transcriptFrom") != "pasted" && text_or(v, "transcriptFrom") != "uploaded";
    if from_bot {
        #[allow(clippy::cast_possible_truncation)]
        let total = num(v, "segmentsTotal").map_or(0, |n| n as i64);
        let have = i64::try_from(store::parts(records, org, &m.id).await?.len()).unwrap_or(0);
        let waited = text(v, "endedAt")
            .and_then(|t| instant_ms(&t))
            .is_some_and(|t| now_ms() - t > PARTS_WAIT_MS);
        if text(v, "endedAt").is_none() || (have < total && !waited) {
            return Ok(());
        }
    }
    let lines = store::count_lines(records, org, &m.id).await?;
    if lines == 0 {
        fail(
            records,
            org,
            &m.id,
            "NO_SPEECH",
            "Nothing was said that could be heard, so there are no notes.",
        )
        .await?;
    } else {
        let desk = Desk::background(records, [org, &text_or(v, "owner"), org, &m.id]);
        let lines = i64::try_from(lines).unwrap_or(0);
        store::change(records, org, &m.id, store::ACTOR, |_| {
            let mut set = Map::new();
            set.insert("transcriptLines".into(), lines.into());
            if from_bot {
                set.insert("transcriptFrom".into(), "bot".into());
            }
            Ok(set)
        })
        .await?;
        desk.write_notes(&m.id, false).await?;
    }
    if let (Some(session), 0) = (text(v, "sessionId"), s.audio_hours) {
        let _ = cap.forget(&session).await;
        for p in store::parts(records, org, &m.id).await? {
            store::audio_gone(records, org, &m.id, p.index).await?;
        }
    }
    Ok(())
}
