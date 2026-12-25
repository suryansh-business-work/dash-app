//! What a person (or an AI client) does with a meeting: schedule it, join now, stop, cancel, retry, write the notes
//! again, review them, add a transcript by hand, delete. Each step looks at the meeting as it is at that moment and
//! answers only what its status allows; the same rules serve the routes and the tools.

use super::notes::Notes;
use super::settings;
use super::store::{self, MEETINGS};
use super::tell;
use super::transcript::{self, MAX_CHARS};
use super::worker;
use crate::desk::{Desk, bad_field, checked, clash, obj, refuse};
use crate::util::{flag, instant_ms, iso, now_ms, text, text_or};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const UPCOMING: [&str; 2] = ["scheduled", "queued"];
pub const ACTIVE: [&str; 3] = ["joining", "waiting-admission", "recording"];
pub const LIVE: [&str; 4] = ["joining", "waiting-admission", "recording", "processing"];
const MEET: &str = "https://meet.google.com/";
const LANGUAGES: [&str; 4] = ["auto", "mixed", "hi", "en"];
/// A start time within this long from now is a meeting for now.
const NOW_MS: i64 = 60_000;
const FAR_MS: i64 = 365 * 24 * 3600 * 1000;
/// Two bookings of one link closer than this are taken for a mistake.
const SAME_MS: i64 = 30 * 60_000;

/// A Google Meet address as a person pasted it, as `https://meet.google.com/abc-defg-hij`.
pub fn meet_link(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let rest = raw
        .get(..MEET.len())
        .filter(|p| p.eq_ignore_ascii_case(MEET))
        .map(|_| &raw[MEET.len()..])?;
    let code = rest.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = code.split('-').collect();
    let shape = parts.len() == 3
        && [3, 4, 3]
            .iter()
            .zip(&parts)
            .all(|(n, p)| p.len() == *n && p.chars().all(|c| c.is_ascii_lowercase()));
    shape.then(|| format!("{MEET}{code}"))
}

pub fn consent_given(v: &Map<String, Value>) -> bool {
    flag(v, "consent", false)
}

/// What can be done with a meeting now.
pub fn actions(v: &Map<String, Value>, lines: i64) -> Vec<&'static str> {
    let has_link = text(v, "meetUrl").is_some();
    let status = text_or(v, "status");
    let reviewed = text(v, "reviewedAt").is_some();
    let stop_asked = flag(v, "stopRequested", false);
    let mut out: Vec<&'static str> = Vec::new();
    match status.as_str() {
        "scheduled" => out.extend(["join-now", "cancel", "delete"]),
        "queued" => out.push("cancel"),
        "joining" | "waiting-admission" | "recording" if !stop_asked => out.push("stop"),
        "completed" => {
            if lines > 0 {
                out.push("regenerate");
            } else {
                out.push("add-transcript");
            }
            if text_or(v, "notesStatus") == "ready" && !reviewed {
                out.push("review");
            }
            out.push("export");
            if lines > 0 {
                out.push("remove-transcript");
            }
            out.push("delete");
        }
        "failed" | "cancelled" => {
            if has_link {
                out.push("retry");
            }
            if lines > 0 {
                out.push("remove-transcript");
            } else {
                out.push("add-transcript");
            }
            out.push("delete");
        }
        _ => {}
    }
    out
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Linked {
    pub portal: String,
    #[serde(default)]
    pub module: String,
    pub id: String,
    #[serde(default)]
    pub label: String,
}

/// A transcript a person pasted, or the text of a file they chose.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptInput {
    pub text: String,
    /// The file's name, when it came from a file.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduleInput {
    pub title: String,
    #[serde(default)]
    pub meet_url: Option<String>,
    /// When it starts; left out (or now) means now. For a transcript this is when it took place.
    #[serde(default)]
    pub scheduled_at: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    /// The kind of meeting, one of the organization's list.
    #[serde(default)]
    pub r#use: Option<String>,
    #[serde(default)]
    pub linked: Option<Linked>,
    /// Email addresses of the people invited (at most 50): the CRM files the meeting with those it knows.
    #[serde(default)]
    pub guests: Vec<String>,
    /// Everyone in the meeting will be told it is recorded. Required to send the note taker.
    #[serde(default)]
    pub consent: bool,
    /// Notes from words that are already written down instead of a bot in a meeting.
    #[serde(default)]
    pub transcript: Option<TranscriptInput>,
}

/// The addresses among what was given, each once, in small letters.
pub fn guests_of(given: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for g in given {
        let g = g.trim().to_lowercase();
        let address = g.len() <= 254
            && g.split_once('@')
                .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'));
        if address && !out.contains(&g) {
            out.push(g);
        }
    }
    out.truncate(50);
    out
}

fn kind_ok(kind: &str) -> bool {
    !kind.is_empty()
        && kind.len() <= 40
        && kind
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Desk {
    fn check_schedule(
        &self,
        input: &ScheduleInput,
        settings: &settings::Settings,
    ) -> ApiResult<Map<String, Value>> {
        let mut errors = Map::new();
        let mut bad = |k: &str, why: &str| {
            errors.insert(k.into(), Value::String(why.into()));
        };
        let title = input.title.trim();
        if title.is_empty() || title.chars().count() > 200 {
            bad("title", "Give the meeting a name of 1 to 200 characters.");
        }
        let mut values = Map::new();
        values.insert("title".into(), title.into());
        match (
            &input.transcript,
            input
                .meet_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty()),
        ) {
            (Some(_), Some(_)) => bad("meetUrl", "Use a meeting link or a transcript, not both."),
            (None, None) => bad(
                "meetUrl",
                "Paste the Google Meet link, like https://meet.google.com/abc-defg-hij.",
            ),
            (None, Some(url)) => match meet_link(url) {
                Some(link) => {
                    values.insert("meetUrl".into(), link.into());
                }
                None => bad(
                    "meetUrl",
                    "Use a Google Meet link, like https://meet.google.com/abc-defg-hij.",
                ),
            },
            (Some(_), None) => {}
        }
        if input.transcript.is_none() && !input.consent {
            bad(
                "consent",
                "Confirm that everyone in the meeting has been told it is recorded.",
            );
        }
        if let Some(l) = input.language.as_deref() {
            if LANGUAGES.contains(&l) {
                values.insert("language".into(), l.into());
            } else {
                bad("language", "Choose one of the languages in the list.");
            }
        } else {
            values.insert("language".into(), settings.default_language.clone().into());
        }
        let kind = input.r#use.as_deref().unwrap_or("general");
        if kind_ok(kind) {
            values.insert("use".into(), kind.into());
        } else {
            bad("use", "Choose a kind of meeting from the list.");
        }
        if let Some(l) = &input.linked {
            let long = |s: &str, n: usize| s.trim().chars().count() > n;
            if l.portal.trim().is_empty()
                || l.id.trim().is_empty()
                || long(&l.portal, 60)
                || long(&l.module, 60)
                || long(&l.id, 64)
                || long(&l.label, 200)
            {
                bad(
                    "linked",
                    "Say which record this is about: its portal, its id and its name.",
                );
            } else {
                values.insert("linkedPortal".into(), l.portal.trim().into());
                values.insert("linkedModule".into(), l.module.trim().into());
                values.insert("linkedId".into(), l.id.trim().into());
                values.insert("linkedLabel".into(), l.label.trim().into());
            }
        }
        let guests = guests_of(&input.guests);
        if !guests.is_empty() {
            values.insert("guests".into(), json!(guests));
        }
        checked(errors)?;
        Ok(values)
    }

    /// Books a meeting for the note taker, or makes one from a transcript that is already written.
    pub async fn schedule_meeting(&self, input: &ScheduleInput) -> ApiResult<Value> {
        let s = settings::load(&self.records, &self.org).await?;
        let mut values = self.check_schedule(input, &s)?;
        let now = now_ms();
        let at = match input
            .scheduled_at
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            None => now,
            Some(t) => instant_ms(t).ok_or_else(|| {
                bad_field(
                    "scheduledAt",
                    "Use a date and time like 2026-12-31T09:30:00Z.",
                )
            })?,
        };
        if at > now + FAR_MS {
            return Err(bad_field(
                "scheduledAt",
                "Choose a time within the next year.",
            ));
        }
        values.insert("owner".into(), self.email.to_lowercase().into());
        values.insert("joinAttempts".into(), 0.into());
        if let Some(t) = &input.transcript {
            let lines = transcript::parse(&t.text).map_err(|e| bad_field("transcript", e))?;
            values.insert("scheduledAt".into(), iso(at.min(now)).into());
            values.insert("status".into(), "processing".into());
            values.insert(
                "transcriptFrom".into(),
                if t.name.is_some() {
                    "uploaded"
                } else {
                    "pasted"
                }
                .into(),
            );
            values.insert(
                "transcriptLines".into(),
                i64::try_from(lines.len()).unwrap_or(0).into(),
            );
            let made = self.create(MEETINGS, &values).await?;
            store::log(
                &self.records,
                &self.org,
                &made.id,
                &self.email,
                "transcript-added",
                t.name.as_deref().unwrap_or("pasted"),
            )
            .await;
            store::replace_lines(&self.records, &self.org, &made.id, &lines).await?;
            let done = self.write_notes(&made.id, false).await?;
            return self.detail_of(&done).await;
        }
        if !s.enabled {
            return Err(refuse(
                "The note taker is switched off for this organization.",
            ));
        }
        let url = text_or(&values, "meetUrl");
        self.refuse_double_booking(&url, at, &s).await?;
        let later = at > now + NOW_MS;
        values.insert(
            "scheduledAt".into(),
            iso(if later { at } else { now }).into(),
        );
        values.insert(
            "status".into(),
            if later { "scheduled" } else { "queued" }.into(),
        );
        values.insert("consent".into(), true.into());
        values.insert("consentBy".into(), self.email.to_lowercase().into());
        values.insert("consentAt".into(), iso(now).into());
        let made = self.create(MEETINGS, &values).await?;
        store::log(
            &self.records,
            &self.org,
            &made.id,
            &self.email,
            if later { "scheduled" } else { "queued" },
            "",
        )
        .await;
        self.detail_of(&made).await
    }

    /// The same link twice around the same time, or too many meetings waiting, is refused with the reason.
    async fn refuse_double_booking(
        &self,
        url: &str,
        at: i64,
        s: &settings::Settings,
    ) -> ApiResult<()> {
        let mut rows = self
            .records
            .coll(MEETINGS)
            .find(doc! { "orgId": &self.org, "deletedAt": Bson::Null, "values.status": { "$in": UPCOMING.to_vec() } })
            .await?;
        let mut waiting = 0;
        while rows.advance().await? {
            let m = RecordView::from_doc(&rows.deserialize_current()?);
            waiting += 1;
            if text_or(&m.values, "meetUrl") == url
                && instant_ms(&text_or(&m.values, "scheduledAt"))
                    .is_some_and(|t| (t - at).abs() < SAME_MS)
            {
                return Err(clash(
                    "This meeting link is already booked for about the same time.",
                ));
            }
        }
        if waiting >= s.max_queue {
            return Err(refuse(format!(
                "{} meetings are already waiting. Cancel one or wait for it to start.",
                s.max_queue
            )));
        }
        let mut live = self
            .records
            .coll(MEETINGS)
            .find(doc! { "orgId": &self.org, "deletedAt": Bson::Null, "values.meetUrl": url, "values.status": { "$in": LIVE.to_vec() } })
            .await?;
        if live.advance().await? {
            return Err(clash("The note taker is already in this meeting."));
        }
        Ok(())
    }

    /// Moves a meeting between statuses only when it is still in one of `from`; says what happened otherwise.
    async fn move_to(
        &self,
        id: &str,
        from: &[&str],
        to: &str,
        extra: Map<String, Value>,
        why: &str,
    ) -> ApiResult<RecordView> {
        let from: Vec<String> = from.iter().map(|s| (*s).to_owned()).collect();
        let to = to.to_owned();
        let at = store::change(&self.records, &self.org, id, &self.email, |m| {
            let status = text_or(&m.values, "status");
            if !from.contains(&status) {
                return Err(clash(format!(
                    "This meeting is {} now, so that cannot be done. Reload it and look again.",
                    status.replace('-', " ")
                )));
            }
            let mut set = extra.clone();
            set.insert("status".into(), to.clone().into());
            Ok(set)
        })
        .await?;
        store::log(&self.records, &self.org, id, &self.email, &to, why).await;
        Ok(at)
    }

    pub async fn join_now(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let mut set = Map::new();
        set.insert("scheduledAt".into(), iso(now_ms()).into());
        let done = self
            .move_to(&m.id, &["scheduled"], "queued", set, "join now")
            .await?;
        self.detail_of(&done).await
    }

    pub async fn cancel_meeting(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let done = self
            .move_to(&m.id, &UPCOMING, "cancelled", Map::new(), "")
            .await?;
        self.detail_of(&done).await
    }

    /// Asks the note taker to leave; what it heard so far is kept and turned into notes.
    pub async fn stop_meeting(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let ask = store::change(&self.records, &self.org, &m.id, &self.email, |c| {
            if !ACTIVE.contains(&text_or(&c.values, "status").as_str()) {
                return Err(clash(
                    "The note taker is not in this meeting, so there is nothing to stop.",
                ));
            }
            let mut set = Map::new();
            set.insert("stopRequested".into(), true.into());
            Ok(set)
        })
        .await?;
        store::log(
            &self.records,
            &self.org,
            &m.id,
            &self.email,
            "stop-requested",
            "",
        )
        .await;
        let now = super::engine::stop_session(&self.records, &self.org, &ask).await?;
        self.detail_of(&now).await
    }

    /// Joins again after a failure or a cancellation.
    pub async fn retry_meeting(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        if text(&m.values, "meetUrl").is_none() {
            return Err(refuse(
                "This meeting has no link to join. Add a transcript instead.",
            ));
        }
        if !settings::load(&self.records, &self.org).await?.enabled {
            return Err(refuse(
                "The note taker is switched off for this organization.",
            ));
        }
        let mut set = Map::new();
        for k in [
            "failureCode",
            "failureReason",
            "sessionId",
            "admittedAt",
            "endedAt",
        ] {
            set.insert(k.into(), Value::Null);
        }
        set.insert("stopRequested".into(), false.into());
        set.insert("scheduledAt".into(), iso(now_ms()).into());
        let done = self
            .move_to(&m.id, &["failed", "cancelled"], "queued", set, "retry")
            .await?;
        self.detail_of(&done).await
    }

    /// Writes the notes again from the transcript that is kept.
    pub async fn regenerate_notes(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        if text_or(&m.values, "status") != "completed" {
            return Err(clash(
                "Notes can be written again once the meeting is over.",
            ));
        }
        if store::count_lines(&self.records, &self.org, &m.id).await? == 0 {
            return Err(refuse(
                "This meeting has no transcript to write notes from. Add one first.",
            ));
        }
        let done = self.write_notes(&m.id, true).await?;
        self.detail_of(&done).await
    }

    /// Marks the notes as read and checked, and tells the other portals what the meeting decided.
    pub async fn review_notes(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let by = self.email.to_lowercase();
        let done = store::change(&self.records, &self.org, &m.id, &self.email, |c| {
            if text_or(&c.values, "status") != "completed"
                || text_or(&c.values, "notesStatus") != "ready"
            {
                return Err(clash("There are no finished notes to review."));
            }
            if text(&c.values, "reviewedAt").is_some() {
                return Err(clash("These notes were reviewed already."));
            }
            let mut set = Map::new();
            set.insert("reviewedBy".into(), by.clone().into());
            set.insert("reviewedAt".into(), iso(now_ms()).into());
            Ok(set)
        })
        .await?;
        store::log(
            &self.records,
            &self.org,
            &m.id,
            &self.email,
            "notes-reviewed",
            "",
        )
        .await;
        if text(&done.values, "linkedId").is_some() {
            self.tell_notes(&done).await?;
        }
        self.plan_deliveries(&done, "reviewed").await;
        self.detail_of(&done).await
    }

    /// `ai.meeting-notes.created`: the reviewed notes of a meeting about a record of another portal, with everything
    /// that portal needs to show them (the README says which parts).
    async fn tell_notes(&self, m: &RecordView) -> ApiResult<()> {
        let notes = store::read_notes(&self.records, &self.org, &m.id)
            .await?
            .unwrap_or_default();
        let v = &m.values;
        let mut values = obj(serde_json::to_value(&notes).unwrap_or_default());
        values.extend(obj(json!({
            "meetingId": m.id, "title": text_or(v, "title"), "use": text_or(v, "use"),
            "meetingAt": text(v, "scheduledAt"), "reviewedBy": text(v, "reviewedBy"),
            "link": { "portal": text_or(v, "linkedPortal"), "module": text_or(v, "linkedModule"), "id": text_or(v, "linkedId"),
                "label": text_or(v, "linkedLabel") },
        })));
        let data = json!({ "id": m.id, "title": text_or(v, "title"), "values": values, "changed": [],
            "source": format!("ai.meetings:{}", m.id) });
        tell::send(&self.records, tell::NOTES, &self.org, &self.email, 0, data).await
    }

    /// Adds the words of a meeting by hand (pasted, or the text of a file) and writes the notes from them.
    pub async fn add_transcript(&self, input: &TranscriptInput) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        if input.text.chars().count() > MAX_CHARS {
            return Err(bad_field(
                "transcript",
                format!("Keep the transcript under {MAX_CHARS} characters."),
            ));
        }
        let lines = transcript::parse(&input.text).map_err(|e| bad_field("transcript", e))?;
        let from = if input.name.is_some() {
            "uploaded"
        } else {
            "pasted"
        };
        let count = i64::try_from(lines.len()).unwrap_or(0);
        let had = store::count_lines(&self.records, &self.org, &m.id).await?;
        let mut set = Map::new();
        set.insert("transcriptFrom".into(), from.into());
        set.insert("transcriptLines".into(), count.into());
        set.insert("transcriptPurgedAt".into(), Value::Null);
        set.insert("failureCode".into(), Value::Null);
        set.insert("failureReason".into(), Value::Null);
        if had > 0 {
            return Err(clash("This meeting has a transcript already."));
        }
        self.move_to(
            &m.id,
            &["completed", "failed", "cancelled"],
            "processing",
            set,
            input.name.as_deref().unwrap_or("pasted"),
        )
        .await?;
        store::replace_lines(&self.records, &self.org, &m.id, &lines).await?;
        store::log(
            &self.records,
            &self.org,
            &m.id,
            &self.email,
            "transcript-added",
            input.name.as_deref().unwrap_or("pasted"),
        )
        .await;
        let done = self.write_notes(&m.id, true).await?;
        self.detail_of(&done).await
    }

    /// Deletes a meeting and everything kept for it: the notes, the transcript and the trail.
    pub async fn delete_meeting(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let status = text_or(&m.values, "status");
        if ACTIVE.contains(&status.as_str()) || status == "processing" {
            return Err(clash(
                "The note taker is working on this meeting. Stop it first and wait until it is finished.",
            ));
        }
        if let Some(session) = text(&m.values, "sessionId") {
            let _ = worker::open(&self.records).forget(&session).await;
        }
        store::purge_all(&self.records, &self.org, &m.id).await?;
        match self
            .records
            .set_deleted(&self.org, MEETINGS, &m.id, true, None, &self.actor())
            .await?
        {
            portal_engine::records::Outcome::NotFound => {
                Err(ApiError::not_found("That meeting no longer exists."))
            }
            _ => Ok(json!({ "ok": true, "id": m.id })),
        }
    }

    /// Replaces the notes with the person's own version.
    pub async fn put_notes(&self, notes: &Notes) -> ApiResult<Value> {
        let done = self.edit_notes(notes).await?;
        self.detail_of(&done).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::obj;

    #[test]
    fn reads_only_google_meet_links() {
        assert_eq!(
            meet_link(" https://meet.google.com/abc-defg-hij?authuser=1 ").as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(
            meet_link("HTTPS://MEET.GOOGLE.COM/abc-defg-hij").as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        for bad in [
            "",
            "http://meet.google.com/abc-defg-hij",
            "https://meet.google.com/abc-defg",
            "https://meet.google.com/ABC-defg-hij",
            "https://zoom.us/j/12345",
            "https://meet.google.com/abc-defg-hij-k",
            "https://meet.google.com.evil.com/abc-defg-hij",
            "meet",
        ] {
            assert!(meet_link(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn lists_only_what_the_status_allows() {
        let v = |status: &str, extra: Value| {
            let mut m =
                obj(json!({ "status": status, "meetUrl": "https://meet.google.com/abc-defg-hij" }));
            m.extend(obj(extra));
            m
        };
        assert_eq!(
            actions(&v("scheduled", json!({})), 0),
            ["join-now", "cancel", "delete"]
        );
        assert_eq!(actions(&v("queued", json!({})), 0), ["cancel"]);
        assert_eq!(actions(&v("recording", json!({})), 0), ["stop"]);
        assert!(actions(&v("recording", json!({ "stopRequested": true })), 0).is_empty());
        assert!(actions(&v("processing", json!({})), 0).is_empty());
        assert_eq!(
            actions(&v("completed", json!({ "notesStatus": "ready" })), 5),
            [
                "regenerate",
                "review",
                "export",
                "remove-transcript",
                "delete"
            ]
        );
        assert_eq!(
            actions(
                &v(
                    "completed",
                    json!({ "notesStatus": "ready", "reviewedAt": "2026-12-01T00:00:00.000Z" })
                ),
                5
            ),
            ["regenerate", "export", "remove-transcript", "delete"]
        );
        assert_eq!(
            actions(&v("completed", json!({ "notesStatus": "failed" })), 0),
            ["add-transcript", "export", "delete"]
        );
        assert_eq!(
            actions(&v("failed", json!({})), 0),
            ["retry", "add-transcript", "delete"]
        );
        let mut no_link = v("cancelled", json!({}));
        no_link.remove("meetUrl");
        assert_eq!(actions(&no_link, 0), ["add-transcript", "delete"]);
        assert!(kind_ok("sales") && !kind_ok("Sales") && !kind_ok(""));
    }
}
