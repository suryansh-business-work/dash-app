//! How long the words of a meeting are kept. Audio is the worker's: by default it is deleted as soon as a part is
//! transcribed, and an organization that keeps it for some hours has it deleted here once they pass. The transcript is
//! removed after the days the organization chose (0 keeps it); the notes stay until the meeting is deleted. A person
//! may also remove a transcript at any time.

use super::settings::{self, Settings};
use super::store;
use super::worker::{self, CaptureWorker, WorkerError};
use crate::desk::{DAY_MS, Desk, clash};
use crate::util::{instant_ms, iso, now_ms, text, text_or};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::schedule::orgs;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

const HOUR_MS: i64 = 3_600_000;
const DONE: [&str; 3] = ["completed", "failed", "cancelled"];

pub async fn sweep(records: Records) -> Result<(), String> {
    let mut first = None;
    for org in orgs(&records).await? {
        if let Err(e) = org_sweep(&records, &org).await {
            first.get_or_insert(e.message);
        }
    }
    first.map_or(Ok(()), Err)
}

async fn org_sweep(records: &Records, org: &str) -> ApiResult<()> {
    let s = settings::load(records, org).await?;
    let cap = worker::open(records);
    drop_old_audio(records, org, &s, cap.as_ref()).await?;
    drop_old_transcripts(records, org, &s, cap.as_ref()).await
}

/// Audio the worker still holds past the hours the organization keeps it.
async fn drop_old_audio(
    records: &Records,
    org: &str,
    s: &Settings,
    cap: &dyn CaptureWorker,
) -> ApiResult<()> {
    let held = store::parts_with_audio(records, org).await?;
    let mut touched = BTreeSet::new();
    for (meeting, part) in held {
        if part.done_at + s.audio_hours * HOUR_MS > now_ms() {
            continue;
        }
        let Ok(m) = store::meeting(records, org, &meeting).await else {
            store::audio_gone(records, org, &meeting, part.index).await?;
            continue;
        };
        let Some(session) = text(&m.values, "sessionId") else {
            store::audio_gone(records, org, &meeting, part.index).await?;
            continue;
        };
        match cap.drop_audio(&session, part.index).await {
            Ok(()) | Err(WorkerError::Gone) => {
                store::audio_gone(records, org, &meeting, part.index).await?;
                touched.insert((meeting, session, text_or(&m.values, "status")));
            }
            Err(_) => {}
        }
    }
    for (meeting, session, status) in touched {
        let rest = store::parts(records, org, &meeting)
            .await?
            .iter()
            .any(|p| p.audio_kept);
        if !rest && DONE.contains(&status.as_str()) {
            let _ = cap.forget(&session).await;
        }
    }
    Ok(())
}

/// Transcripts older than the days the organization keeps them, and the leftovers of meetings that are gone.
async fn drop_old_transcripts(
    records: &Records,
    org: &str,
    s: &Settings,
    cap: &dyn CaptureWorker,
) -> ApiResult<()> {
    for id in store::meetings_with_lines(records, org).await? {
        let Ok(m) = store::meeting(records, org, &id).await else {
            store::purge_all(records, org, &id).await?;
            continue;
        };
        if s.transcript_days == 0 || !DONE.contains(&text_or(&m.values, "status").as_str()) {
            continue;
        }
        let over = text(&m.values, "endedAt")
            .or_else(|| text(&m.values, "scheduledAt"))
            .or_else(|| Some(m.created_at.clone()))
            .and_then(|t| instant_ms(&t))
            .is_some_and(|t| now_ms() - t > s.transcript_days * DAY_MS);
        if over {
            remove_transcript(records, org, &id, store::ACTOR, cap).await?;
        }
    }
    Ok(())
}

/// Removes the lines and parts of a meeting and says so on it (its notes stay).
async fn remove_transcript(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
    cap: &dyn CaptureWorker,
) -> ApiResult<()> {
    let session = store::meeting(records, org, id)
        .await
        .ok()
        .and_then(|m| text(&m.values, "sessionId"));
    if let Some(session) = session {
        let _ = cap.forget(&session).await;
    }
    store::purge_transcript(records, org, id).await?;
    store::change(records, org, id, by, |_| {
        let mut set = Map::new();
        set.insert("transcriptLines".into(), 0.into());
        set.insert("segmentsDone".into(), 0.into());
        set.insert("transcriptPurgedAt".into(), iso(now_ms()).into());
        Ok(set)
    })
    .await?;
    store::log(records, org, id, by, "transcript-removed", "").await;
    Ok(())
}

impl Desk {
    /// Removes the transcript of a finished meeting now; the notes stay.
    pub async fn remove_transcript(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        if !DONE.contains(&text_or(&m.values, "status").as_str()) {
            return Err(clash(
                "The transcript can be removed once the meeting is over.",
            ));
        }
        if store::count_lines(&self.records, &self.org, &m.id).await? == 0 {
            return Err(clash("This meeting has no transcript."));
        }
        remove_transcript(
            &self.records,
            &self.org,
            &m.id,
            &self.email,
            worker::open(&self.records).as_ref(),
        )
        .await?;
        let after = store::meeting(&self.records, &self.org, &m.id).await?;
        self.detail_of(&after).await
    }
}
