//! The Note Taker end to end: booking, the scheduler and the capture worker (played by a fake), the worker's signed
//! callbacks, notes written by the model (played by `ai_reply`), who sees what, retention, export and the tools.

use super::*;
use crate::notetaker::worker::{self, SIGNATURE, SessionView, TIMESTAMP, WorkerError, fake::Fake};
use crate::notetaker::{sweep, tick};
use crate::util::{iso, now_ms};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::testing::{McpClient, member_event, org_event};

const LINK: &str = "https://meet.google.com/abc-defg-hij";
const NOTES: &str = r#"{"summary":"The team agreed to ship on Friday.","decisions":["Ship on Friday"],"actionItems":[{"text":"Send the plan","owner":"Asha","due":"Monday"},{"text":"Book the room","owner":"","due":""}],"blockers":[],"followUps":["Meet again next week"]}"#;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

mod calendar;
mod contract;
mod deliveries;
mod platform;
mod prompts;
mod screens;
mod sharing;
mod speakers;

fn nt(path: &str) -> String {
    format!("/notetaker{path}")
}

fn booking(title: &str) -> Value {
    json!({ "title": title, "meetUrl": LINK, "consent": true })
}

impl World {
    async fn book(&self, who: &str, body: Value) -> (StatusCode, Value) {
        self.post(who, &nt("/meetings"), body).await
    }

    /// A meeting Asha booked for now.
    async fn booked(&self) -> String {
        let (s, m) = self.book(&self.asha, booking("Weekly sync")).await;
        assert_eq!(s, StatusCode::CREATED, "{m}");
        m["id"].as_str().unwrap().to_owned()
    }

    async fn meeting(&self, who: &str, id: &str) -> Value {
        let (s, m) = self.get(who, &nt(&format!("/meetings/{id}"))).await;
        assert_eq!(s, StatusCode::OK, "{m}");
        m
    }

    async fn act(&self, who: &str, id: &str, what: &str) -> (StatusCode, Value) {
        self.post(who, &nt(&format!("/meetings/{id}/{what}")), json!({}))
            .await
    }

    async fn words(&self, id: &str, body: Value) -> (StatusCode, Value) {
        self.post(&self.asha, &nt(&format!("/meetings/{id}/transcript")), body)
            .await
    }

    async fn put_settings(&self, who: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::PUT, &nt("/settings"), Some(body))
            .await
    }

    async fn tick(&self) {
        tick(self.h.records.clone()).await.unwrap();
    }

    /// A round of the scheduler while the model answers the notes it asks for.
    async fn tick_with_notes(&self, answer: Result<&str, &str>) {
        let (round, _) = tokio::join!(
            tick(self.h.records.clone()),
            self.h.ai_reply(ORG, answer, 400)
        );
        round.unwrap();
    }

    fn fake(&self) -> Arc<Fake> {
        worker::fake::plug(&self.h.records)
    }

    /// What the capture worker posts, signed as it would.
    async fn worker_says_with(
        &self,
        body: &Value,
        seconds: i64,
        secret: &str,
    ) -> (StatusCode, Value) {
        let path = worker::callback_path(ORG);
        let sig = worker::sign(secret, seconds, "POST", &path, &body.to_string());
        let headers = [(TIMESTAMP, seconds.to_string()), (SIGNATURE, sig)];
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.h
            .call_with(Method::POST, &path, Some(body.clone()), None, &headers)
            .await
    }

    async fn worker_says(&self, body: Value) -> (StatusCode, Value) {
        self.worker_says_with(&body, now_ms() / 1000, worker::TEST_SECRET)
            .await
    }

    async fn state(&self, session: &str, state: &str) -> Value {
        let (s, v) = self
            .worker_says(json!({ "event": "status", "session": session, "state": state }))
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn part(&self, session: &str, index: i64, lines: Value) -> (StatusCode, Value) {
        self.worker_says(json!({ "event": "segment", "session": session, "index": index, "startMs": index * 300_000,
            "seconds": 300, "audioKept": false, "lines": lines })).await
    }

    /// Changes values of a meeting behind the portal's back (a clock that moved on).
    async fn age(&self, id: &str, set: Value) {
        let mut update = Document::new();
        for (k, v) in set.as_object().unwrap() {
            update.insert(format!("values.{k}"), v.as_str().unwrap());
        }
        self.h
            .records
            .coll("meetings")
            .update_one(doc! { "_id": id }, doc! { "$set": update })
            .await
            .unwrap();
    }

    async fn quiet(&self, id: &str) {
        let old = DateTime::from_millis(now_ms() - 10 * 60_000);
        self.h
            .records
            .coll("meetings")
            .update_one(doc! { "_id": id }, doc! { "$set": { "updatedAt": old } })
            .await
            .unwrap();
    }

    async fn joined(&self) -> (String, String) {
        self.fake();
        let id = self.booked().await;
        self.tick().await;
        (id.clone(), format!("{id}-1"))
    }

    async fn settings(&self, body: Value) {
        let (s, v) = self.put_settings(&self.admin, body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    async fn other_member(&self, email: &str) -> String {
        self.h
            .send(member_event(ORG, email, "member", &["ai"], 1))
            .await;
        sso(email, false)
    }
}

/* ---------------------------------- booking --------------------------------- */

#[tokio::test]
async fn takes_a_meeting_from_booking_to_written_notes() {
    let w = world_with_events().await;
    let fake = w.fake();
    let (s, m) = w
        .book(&w.asha, json!({ "title": "Weekly sync", "meetUrl": format!("{LINK}?authuser=1"), "consent": true, "language": "hi", "use": "standup" }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let id = m["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            &m["status"],
            &m["owner"],
            &m["meetUrl"],
            &m["consent"]["given"],
            &m["consent"]["by"],
            &m["actions"]
        ),
        (
            &json!("queued"),
            &json!("asha@acme.com"),
            &json!(LINK),
            &json!(true),
            &json!("asha@acme.com"),
            &json!(["cancel"])
        )
    );

    w.tick().await;
    let session = format!("{id}-1");
    {
        let started = fake.started.lock().unwrap();
        assert_eq!(started.len(), 1);
        let req = &started[0];
        assert_eq!(
            (
                req.id.as_str(),
                req.meeting_url.as_str(),
                req.display_name.as_str(),
                req.language.as_str()
            ),
            (session.as_str(), LINK, "Note Taker", "hi")
        );
        assert!(
            req.callback.ends_with(&worker::callback_path(ORG))
                && req.consent_message.contains("recorded"),
            "{req:?}"
        );
        assert_eq!(
            (
                req.max_minutes,
                req.segment_seconds,
                req.audio_retention_hours
            ),
            (120, 300, 0)
        );
    }
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["joinAttempts"], &m["actions"]),
        (&json!("joining"), &json!(1), &json!(["stop"]))
    );
    // A second round does not send it again.
    w.tick().await;
    assert_eq!(fake.started.lock().unwrap().len(), 1);

    assert_eq!(
        w.state(&session, "WAITING_ADMISSION").await["ignored"],
        false
    );
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "waiting-admission");
    // Milliseconds that end in no zero: a time is kept without those.
    let admitted = iso((now_ms() / 1000 - 5) * 1000 + 123);
    w.worker_says(json!({ "event": "status", "session": session, "state": "IN_MEETING", "admittedAt": admitted })).await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["admittedAt"]),
        (&json!("recording"), &json!(admitted))
    );
    // News that is behind the meeting does not move it back.
    w.state(&session, "JOINING").await;
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "recording");

    let lines = json!([{ "startMs": 1000, "endMs": 4000, "speaker": "Asha", "text": "We should ship on Friday." }, { "startMs": 5000, "text": "Agreed." }, { "text": "   " }]);
    assert_eq!(
        w.part(&session, 0, lines).await.1,
        json!({ "ok": true, "ignored": false })
    );
    w.part(
        &session,
        1,
        json!([{ "startMs": 305_000, "text": "Send the plan on Monday." }]),
    )
    .await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (
            &m["transcriptLines"],
            &m["segmentsDone"],
            &m["transcriptFrom"]
        ),
        (&json!(3), &json!(2), &json!("bot"))
    );
    // News of an older try is ignored, and so is news of a meeting that is not there.
    assert_eq!(
        w.part(&format!("{id}-0"), 2, json!([{ "text": "Old" }]))
            .await
            .1["ignored"],
        true
    );
    assert_eq!(
        w.part("nothing-1", 0, json!([{ "text": "Old" }])).await.1["ignored"],
        true
    );
    assert_eq!(w.state(&format!("{id}-0"), "LEFT").await["ignored"], false);
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "recording");

    fake.set(
        &session,
        SessionView {
            state: "IN_MEETING".into(),
            segments_total: 2,
            recorded_seconds: 610.0,
            ..SessionView::default()
        },
    );
    let (s, m) = w.act(&w.asha, &id, "stop").await;
    assert_eq!(s, StatusCode::OK, "{m}");
    assert_eq!(
        (&m["status"], &m["durationSeconds"], &m["actions"]),
        (&json!("processing"), &json!(610), &json!([]))
    );
    assert_eq!(*fake.stopped.lock().unwrap(), vec![session.clone()]);

    w.tick_with_notes(Ok(NOTES)).await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["notesStatus"], &m["transcriptLines"]),
        (&json!("completed"), &json!("ready"), &json!(3))
    );
    assert_eq!(
        m["actions"],
        json!([
            "regenerate",
            "review",
            "export",
            "remove-transcript",
            "delete"
        ])
    );
    assert_eq!(m["notes"]["summary"], "The team agreed to ship on Friday.");
    assert_eq!(
        m["notes"]["actionItems"][0],
        json!({ "text": "Send the plan", "owner": "Asha", "due": "Monday", "done": false })
    );
    assert_eq!(*fake.forgotten.lock().unwrap(), vec![session.clone()]);

    let (_, page) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/transcript")))
        .await;
    assert_eq!(
        (
            &page["total"],
            &page["items"][0]["speaker"],
            &page["items"][2]["text"]
        ),
        (
            &json!(3),
            &json!("Asha"),
            &json!("Send the plan on Monday.")
        )
    );
    let (_, found) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/transcript?q=FRIDAY")))
        .await;
    assert_eq!(found["total"], 1);
    let (_, found) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/transcript?q=asha")))
        .await;
    assert_eq!(found["total"], 1);
    let (_, none) = w
        .get(
            &w.asha,
            &nt(&format!("/meetings/{id}/transcript?q=zebra&page=3")),
        )
        .await;
    assert_eq!((&none["total"], &none["items"]), (&json!(0), &json!([])));

    let (_, trail) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/activity")))
        .await;
    let actions: Vec<&str> = trail["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    for expected in [
        "queued",
        "joining",
        "recording",
        "part-done",
        "stop-requested",
        "processing",
        "notes-ready",
    ] {
        assert!(actions.contains(&expected), "{expected} in {actions:?}");
    }
    assert_eq!(actions[0], "notes-ready");
}

#[tokio::test]
async fn schedules_for_later_and_joins_now_or_cancels() {
    let w = world().await;
    let fake = w.fake();
    let later = iso(now_ms() + 2 * HOUR);
    let (s, m) = w
        .book(
            &w.asha,
            json!({ "title": "Planning", "meetUrl": LINK, "consent": true, "scheduledAt": later }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let id = m["id"].as_str().unwrap();
    assert_eq!(
        (&m["status"], &m["actions"]),
        (
            &json!("scheduled"),
            &json!(["join-now", "cancel", "delete"])
        )
    );
    w.tick().await;
    assert!(fake.started.lock().unwrap().is_empty());
    // The same link around the same time is a mistake; a different time is not.
    let (s, e) = w.book(&w.asha, json!({ "title": "Again", "meetUrl": LINK, "consent": true, "scheduledAt": iso(now_ms() + 2 * HOUR + 600_000) })).await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    let (s, _) = w.book(&w.asha, json!({ "title": "Tomorrow", "meetUrl": LINK, "consent": true, "scheduledAt": iso(now_ms() + 26 * HOUR) })).await;
    assert_eq!(s, StatusCode::CREATED);

    let (s, m) = w.act(&w.asha, id, "join").await;
    assert_eq!((s, &m["status"]), (StatusCode::OK, &json!("queued")));
    let (s, e) = w.act(&w.asha, id, "join").await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    assert!(e["error"].as_str().unwrap().contains("queued"), "{e}");
    w.tick().await;
    assert_eq!(fake.started.lock().unwrap().len(), 1);

    // A meeting whose time comes is queued by the scheduler.
    let (_, due) = w.book(&w.asha, json!({ "title": "Soon", "meetUrl": "https://meet.google.com/zzz-yyyy-xxx", "consent": true, "scheduledAt": iso(now_ms() + 2 * HOUR) })).await;
    let due = due["id"].as_str().unwrap();
    w.age(due, json!({ "scheduledAt": iso(now_ms() - 1000) }))
        .await;
    w.tick().await;
    assert_eq!(fake.started.lock().unwrap().len(), 2);

    let (_, third) = w.book(&w.asha, json!({ "title": "Third", "meetUrl": "https://meet.google.com/ccc-dddd-eee", "consent": true, "scheduledAt": iso(now_ms() + 5 * HOUR) })).await;
    let third = third["id"].as_str().unwrap();
    let (s, m) = w.act(&w.asha, third, "cancel").await;
    assert_eq!(
        (s, &m["status"], &m["actions"]),
        (
            StatusCode::OK,
            &json!("cancelled"),
            &json!(["retry", "add-transcript", "delete"])
        )
    );
    assert_eq!(
        w.act(&w.asha, third, "cancel").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(w.act(&w.asha, third, "stop").await.0, StatusCode::CONFLICT);
    assert_eq!(
        w.act(&w.asha, third, "review").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.act(&w.asha, third, "regenerate").await.0,
        StatusCode::CONFLICT
    );
    let (s, m) = w.act(&w.asha, third, "retry").await;
    assert_eq!((s, &m["status"]), (StatusCode::OK, &json!("queued")));
    assert_eq!(w.act(&w.asha, third, "retry").await.0, StatusCode::CONFLICT);
    // Something in a meeting cannot be deleted; a cancelled one can.
    assert_eq!(
        w.call(
            &w.asha,
            Method::DELETE,
            &nt(&format!("/meetings/{id}")),
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn refuses_what_cannot_be_booked() {
    let w = world().await;
    let (s, e) = w
        .book(&w.asha, json!({ "title": "x", "meetUrl": LINK }))
        .await;
    assert_eq!(
        (s, e["fields"]["consent"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true),
        "{e}"
    );
    for (body, field) in [
        (
            json!({ "title": " ", "meetUrl": LINK, "consent": true }),
            "title",
        ),
        (
            json!({ "title": "x", "meetUrl": "https://zoom.us/j/123", "consent": true }),
            "meetUrl",
        ),
        (json!({ "title": "x", "consent": true }), "meetUrl"),
        (
            json!({ "title": "x", "meetUrl": LINK, "consent": true, "language": "fr" }),
            "language",
        ),
        (
            json!({ "title": "x", "meetUrl": LINK, "consent": true, "use": "Not A Kind" }),
            "use",
        ),
        (
            json!({ "title": "x", "meetUrl": LINK, "consent": true, "scheduledAt": "tomorrow" }),
            "scheduledAt",
        ),
        (
            json!({ "title": "x", "meetUrl": LINK, "consent": true, "scheduledAt": iso(now_ms() + 400 * DAY) }),
            "scheduledAt",
        ),
        (
            json!({ "title": "x", "meetUrl": LINK, "consent": true, "linked": { "portal": "crm", "id": " " } }),
            "linked",
        ),
        (
            json!({ "title": "x", "meetUrl": LINK, "transcript": { "text": "Hi there" } }),
            "meetUrl",
        ),
        (
            json!({ "title": "x", "transcript": { "text": "   " } }),
            "transcript",
        ),
    ] {
        let (s, e) = w.book(&w.asha, body.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body} {e}");
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    // A field nobody knows is refused, not dropped.
    assert_eq!(
        w.book(
            &w.asha,
            json!({ "title": "x", "meetUrl": LINK, "consent": true, "owner": "ravi@acme.com" })
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(w.book(&w.asha, booking("A")).await.0, StatusCode::CREATED);
    let (s, e) = w.book(&w.asha, booking("B")).await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    // The booking cap and the switch are the organization's.
    w.settings(json!({ "maxQueue": 1 })).await;
    let (s, e) = w.book(&w.asha, json!({ "title": "C", "meetUrl": "https://meet.google.com/ccc-dddd-eee", "consent": true, "scheduledAt": iso(now_ms() + 3 * HOUR) })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        e["error"]
            .as_str()
            .unwrap()
            .contains("1 meetings are already waiting"),
        "{e}"
    );
    w.settings(json!({ "enabled": false })).await;
    let (s, e) = w.book(&w.asha, json!({ "title": "D", "meetUrl": "https://meet.google.com/ddd-eeee-fff", "consent": true })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["error"].as_str().unwrap().contains("switched off"), "{e}");
}

/* ----------------------------------- worker --------------------------------- */

#[tokio::test]
async fn waits_for_a_busy_worker_and_fails_what_it_refuses() {
    let w = world().await;
    let fake = w.fake();
    let id = w.booked().await;
    *fake.refuse_start.lock().unwrap() = Some(WorkerError::Refused {
        code: "AT_CAPACITY".into(),
        message: "full".into(),
        status: 503,
    });
    w.tick().await;
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "queued");
    // Not a single note of the wait is kept, but a late meeting gives up.
    w.age(&id, json!({ "scheduledAt": iso(now_ms() - HOUR) }))
        .await;
    w.tick().await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["failureCode"]),
        (&json!("failed"), &json!("WORKER_UNAVAILABLE"))
    );
    assert!(m["failureReason"].as_str().unwrap().contains("busy"), "{m}");
    assert_eq!(m["actions"], json!(["retry", "add-transcript", "delete"]));

    *fake.refuse_start.lock().unwrap() = Some(WorkerError::Refused {
        code: "INVALID_REQUEST".into(),
        message: "That meeting does not exist.".into(),
        status: 400,
    });
    assert_eq!(w.act(&w.asha, &id, "retry").await.1["status"], "queued");
    w.tick().await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["failureCode"], &m["failureReason"]),
        (
            &json!("failed"),
            &json!("INVALID_REQUEST"),
            &json!("That meeting does not exist.")
        )
    );

    *fake.refuse_start.lock().unwrap() = None;
    w.act(&w.asha, &id, "retry").await;
    w.tick().await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["joinAttempts"], &m["failureCode"]),
        (&json!("joining"), &json!(1), &Value::Null)
    );
    // Retrying is for what failed.
    assert_eq!(w.act(&w.asha, &id, "retry").await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn waits_when_no_worker_is_set_up() {
    let w = world().await;
    let id = w.booked().await;
    w.tick().await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(m["status"], "queued");
    let (_, s) = w.get(&w.asha, &nt("/settings")).await;
    assert_eq!(s["workerConfigured"], false);
}

#[tokio::test]
async fn follows_a_meeting_the_worker_forgot_and_ones_that_overrun() {
    let w = world_with_events().await;
    let fake = w.fake();
    let (id, session) = w.joined().await;
    // Quiet for a while, the worker is asked and says what it knows.
    w.quiet(&id).await;
    fake.set(
        &session,
        SessionView {
            state: "IN_MEETING".into(),
            ..SessionView::default()
        },
    );
    w.tick().await;
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "recording");
    // It no longer knows the meeting and nothing was recorded.
    w.quiet(&id).await;
    fake.sessions.lock().unwrap().clear();
    w.tick().await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["failureCode"]),
        (&json!("failed"), &json!("SESSION_LOST"))
    );

    // The same with a part already in: what it sent is kept and written up.
    w.act(&w.asha, &id, "retry").await;
    w.tick().await;
    let session = format!("{id}-2");
    w.state(&session, "IN_MEETING").await;
    w.part(&session, 0, json!([{ "text": "We decided to wait." }]))
        .await;
    w.quiet(&id).await;
    fake.sessions.lock().unwrap().clear();
    w.tick_with_notes(Ok(NOTES)).await;
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "completed");

    // A meeting that runs much past the longest allowed is told to leave.
    let id = w.book(&w.asha, json!({ "title": "Long", "meetUrl": "https://meet.google.com/lll-oooo-nnn", "consent": true })).await.1["id"].as_str().unwrap().to_owned();
    w.tick().await;
    let session = format!("{id}-1");
    w.worker_says(json!({ "event": "status", "session": session, "state": "IN_MEETING", "admittedAt": iso(now_ms() - 3 * HOUR) })).await;
    w.tick().await;
    assert!(fake.stopped.lock().unwrap().contains(&session));
}

#[tokio::test]
async fn takes_in_a_worker_that_fails_and_one_that_cannot_be_asked_to_stop() {
    let w = world_with_events().await;
    let fake = w.fake();
    let (id, session) = w.joined().await;
    w.worker_says(json!({ "event": "status", "session": session, "state": "FAILED", "reasonCode": "DENIED", "reason": "The host did not let the note taker in." })).await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["failureCode"], &m["failureReason"]),
        (
            &json!("failed"),
            &json!("DENIED"),
            &json!("The host did not let the note taker in.")
        )
    );
    // News after the end changes nothing.
    w.state(&session, "IN_MEETING").await;
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "failed");

    w.act(&w.asha, &id, "retry").await;
    w.tick().await;
    let session = format!("{id}-2");
    w.state(&session, "IN_MEETING").await;
    w.part(&session, 0, json!([{ "text": "A few words." }]))
        .await;
    w.worker_says(json!({ "event": "status", "session": session, "state": "FAILED", "reasonCode": "CRASHED", "segmentsTotal": 1 })).await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["failureCode"]),
        (&json!("processing"), &json!("CRASHED"))
    );
    w.tick_with_notes(Ok(NOTES)).await;
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "completed");

    // Stop when the worker does not answer: the ask is kept and tried again.
    let id = w.book(&w.asha, json!({ "title": "Other", "meetUrl": "https://meet.google.com/ooo-tttt-hhh", "consent": true })).await.1["id"].as_str().unwrap().to_owned();
    w.tick().await;
    let session = format!("{id}-1");
    w.state(&session, "IN_MEETING").await;
    fake.sessions.lock().unwrap().remove(&session);
    let (s, m) = w.act(&w.asha, &id, "stop").await;
    assert_eq!(s, StatusCode::OK, "{m}");
    // The worker had lost it: nothing was recorded, so it failed.
    assert_eq!(
        (&m["status"], &m["failureCode"]),
        (&json!("failed"), &json!("SESSION_LOST"))
    );
    assert_eq!(w.act(&w.asha, &id, "stop").await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn fails_a_recording_with_nothing_heard_and_notes_the_model_cannot_write() {
    let w = world_with_events().await;
    let fake = w.fake();
    let (id, session) = w.joined().await;
    w.state(&session, "IN_MEETING").await;
    fake.set(
        &session,
        SessionView {
            state: "IN_MEETING".into(),
            segments_total: 1,
            ..SessionView::default()
        },
    );
    w.part(&session, 0, json!([{ "text": "  " }])).await;
    w.act(&w.asha, &id, "stop").await;
    w.tick().await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["status"], &m["failureCode"]),
        (&json!("failed"), &json!("NO_SPEECH"))
    );

    // Words but a reply that is not the notes asked for: the meeting is over, the notes failed, and can be asked again.
    let (s, m) = tokio::join!(
        w.book(
            &w.asha,
            json!({ "title": "Pasted", "transcript": { "text": "Asha: Let us ship." } })
        ),
        w.h.ai_reply(ORG, Ok("I could not do that."), 50)
    )
    .0;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    assert_eq!(
        (&m["status"], &m["notesStatus"]),
        (&json!("completed"), &json!("failed"))
    );
    assert!(!m["notesError"].as_str().unwrap().is_empty(), "{m}");
    let id = m["id"].as_str().unwrap();
    assert_eq!(
        m["actions"],
        json!(["regenerate", "export", "remove-transcript", "delete"])
    );
    let ((s, m), _) = tokio::join!(
        w.act(&w.asha, id, "regenerate"),
        w.h.ai_reply(ORG, Ok(NOTES), 50)
    );
    assert_eq!(s, StatusCode::OK, "{m}");
    assert_eq!(
        (&m["notesStatus"], &m["notes"]["summary"]),
        (
            &json!("ready"),
            &json!("The team agreed to ship on Friday.")
        )
    );
}

/* --------------------------------- callbacks -------------------------------- */

#[tokio::test]
async fn only_takes_news_the_worker_signed() {
    let w = world().await;
    let (id, session) = w.joined().await;
    let said = json!({ "event": "status", "session": session, "state": "IN_MEETING" });
    let now = now_ms() / 1000;
    let path = worker::callback_path(ORG);
    // No signature, a wrong one, another secret, an old one, a body that was changed.
    assert_eq!(
        w.h.call(Method::POST, &path, Some(said.clone()), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (s, e) =
        w.h.call_with(
            Method::POST,
            &path,
            Some(said.clone()),
            None,
            &[(TIMESTAMP, "now"), (SIGNATURE, "sha256=00")],
        )
        .await;
    assert_eq!(
        (s, e["error"].as_str().is_some()),
        (StatusCode::UNAUTHORIZED, true)
    );
    assert_eq!(
        w.worker_says_with(&said, now, "another-secret-another-secret-123")
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.worker_says_with(&said, now - 3600, worker::TEST_SECRET)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let seconds = now.to_string();
    let sig = worker::sign(worker::TEST_SECRET, now, "POST", &path, &said.to_string());
    let changed = json!({ "event": "status", "session": session, "state": "LEFT" });
    let (s, _) =
        w.h.call_with(
            Method::POST,
            &path,
            Some(changed),
            None,
            &[(TIMESTAMP, &seconds), (SIGNATURE, &sig)],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // Signed for another organization's address.
    let other = worker::sign(
        worker::TEST_SECRET,
        now,
        "POST",
        "/api/notetaker/worker/beta/events",
        &said.to_string(),
    );
    let (s, _) =
        w.h.call_with(
            Method::POST,
            &path,
            Some(said.clone()),
            None,
            &[(TIMESTAMP, &seconds), (SIGNATURE, &other)],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "joining");

    assert_eq!(w.worker_says(said).await.0, StatusCode::OK);
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "recording");
    for (body, why) in [
        (
            json!({ "event": "status", "session": "nodash", "state": "LEFT" }),
            "no session",
        ),
        (
            json!({ "event": "dance", "session": session }),
            "unknown event",
        ),
        (
            json!({ "event": "status", "session": session, "state": 5 }),
            "unreadable status",
        ),
        (
            json!({ "event": "segment", "session": session, "lines": [] }),
            "no part number",
        ),
        (
            json!({ "event": "segment", "session": session, "index": 99999, "lines": [] }),
            "part too far",
        ),
    ] {
        assert_eq!(
            w.worker_says(body).await.0,
            StatusCode::BAD_REQUEST,
            "{why}"
        );
    }
    let many: Vec<Value> = (0..5001).map(|_| json!({ "text": "x" })).collect();
    assert_eq!(
        w.part(&session, 0, json!(many)).await.0,
        StatusCode::BAD_REQUEST
    );
    // A body that is not JSON.
    let text = "not json";
    let sig = worker::sign(worker::TEST_SECRET, now, "POST", &path, text);
    let res =
        w.h.raw(
            Method::POST,
            &path,
            axum::body::Body::from(text),
            Some("application/json"),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let _ = sig;
}

#[tokio::test]
async fn keeps_a_failed_part_and_corrects_a_part_sent_again() {
    let w = world().await;
    let (id, session) = w.joined().await;
    w.state(&session, "IN_MEETING").await;
    w.part(
        &session,
        0,
        json!([{ "text": "First try", "speaker": "Asha" }]),
    )
    .await;
    w.part(
        &session,
        0,
        json!([{ "text": "Second try" }, { "text": "More" }]),
    )
    .await;
    w.worker_says(json!({ "event": "segment", "session": session, "index": 1, "status": "failed", "error": "The audio was silent." })).await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["transcriptLines"], &m["segmentsDone"]),
        (&json!(2), &json!(2))
    );
    let (_, page) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/transcript")))
        .await;
    assert_eq!(page["items"][0]["text"], "Second try");
    let (_, trail) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/activity")))
        .await;
    assert!(
        trail["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "part-failed")
    );
}

/* ----------------------------- transcripts and notes ------------------------ */

#[tokio::test]
async fn makes_notes_from_a_pasted_or_uploaded_transcript() {
    let w = world_with_events().await;
    let text = "[00:00:05] Asha: We ship on Friday.\n[00:00:20] Ravi: Fine with me.";
    let ((s, m), _) = tokio::join!(
        w.book(&w.asha, json!({ "title": "Call with Ravi", "use": "sales", "transcript": { "text": text }, "linked": { "portal": "crm", "module": "leads", "id": "lead-1", "label": "Ravi Kumar" } })),
        w.h.ai_reply(ORG, Ok(NOTES), 300)
    );
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let id = m["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            &m["status"],
            &m["notesStatus"],
            &m["transcriptFrom"],
            &m["transcriptLines"],
            &m["hasLink"],
            &m["linked"]["label"]
        ),
        (
            &json!("completed"),
            &json!("ready"),
            &json!("pasted"),
            &json!(2),
            &json!(false),
            &json!("Ravi Kumar")
        )
    );
    assert_eq!(m["meetUrl"], Value::Null);
    // Transcripts are only added to a meeting that has none.
    assert_eq!(
        w.words(&id, json!({ "text": "More words", "name": "call.vtt" }))
            .await
            .0,
        StatusCode::CONFLICT
    );

    let (s, m) = w.book(&w.asha, json!({ "title": "Planning", "meetUrl": "https://meet.google.com/ppp-llll-aaa", "consent": true, "scheduledAt": iso(now_ms() + HOUR) })).await;
    assert_eq!(s, StatusCode::CREATED);
    let other = m["id"].as_str().unwrap().to_owned();
    // A meeting that has not happened has no transcript to add.
    let add_other = |text: String| w.words(&other, json!({ "text": text, "name": "call.srt" }));
    assert_eq!(
        add_other("1\n00:00:01,000 --> 00:00:03,000\nHello".into())
            .await
            .0,
        StatusCode::CONFLICT
    );
    w.act(&w.asha, &other, "cancel").await;
    let srt = "1\n00:00:01,000 --> 00:00:03,500\nHello everyone\n\n2\n00:00:04,000 --> 00:00:06,000\n<v Asha>Let us start";
    assert_eq!(
        add_other(String::new()).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        add_other("x".repeat(200_001)).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let ((s, m), _) = tokio::join!(add_other(srt.into()), w.h.ai_reply(ORG, Ok(NOTES), 300));
    assert_eq!(s, StatusCode::OK, "{m}");
    assert_eq!(
        (&m["status"], &m["transcriptFrom"], &m["transcriptLines"]),
        (&json!("completed"), &json!("uploaded"), &json!(2))
    );
    let (_, page) = w
        .get(&w.asha, &nt(&format!("/meetings/{other}/transcript")))
        .await;
    assert_eq!(
        (
            &page["items"][1]["speaker"],
            &page["items"][1]["startMs"],
            &page["from"]
        ),
        (&json!("Asha"), &json!(4000), &json!("uploaded"))
    );
}

#[tokio::test]
async fn edits_the_notes_and_tells_the_other_portal_when_they_are_reviewed() {
    let w = world_with_events().await;
    let ((s, m), _) = tokio::join!(
        w.book(&w.asha, json!({ "title": "Call with Ravi", "transcript": { "text": "Asha: We ship on Friday." }, "linked": { "portal": "crm", "module": "leads", "id": "lead-1", "label": "Ravi Kumar" } })),
        w.h.ai_reply(ORG, Ok(NOTES), 300)
    );
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let id = m["id"].as_str().unwrap().to_owned();
    let notes_path = nt(&format!("/meetings/{id}/notes"));
    let (_, read) = w.get(&w.asha, &notes_path).await;
    assert_eq!(
        (&read["status"], &read["notes"]["decisions"]),
        (&json!("ready"), &json!(["Ship on Friday"]))
    );

    let mut mine = read["notes"].clone();
    mine["summary"] = json!("We will ship on Friday.");
    mine["actionItems"][0]["done"] = json!(true);
    mine["actionItems"][1]["owner"] = json!("Ravi");
    mine["actionItems"][1]["due"] = json!("next week");
    let (s, saved) = w
        .call(&w.asha, Method::PUT, &notes_path, Some(mine.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (
            &saved["notes"]["summary"],
            &saved["notes"]["actionItems"][1]["owner"],
            &saved["actions"][1]
        ),
        (
            &json!("We will ship on Friday."),
            &json!("Ravi"),
            &json!("review")
        )
    );
    for (change, why) in [
        (json!({ "summary": "x".repeat(4001) }), "long summary"),
        (
            json!({ "actionItems": [{ "text": " ", "owner": "A" }] }),
            "empty action",
        ),
        (json!({ "decisions": ["y".repeat(601)] }), "long point"),
    ] {
        let mut bad = mine.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, e) = w.call(&w.asha, Method::PUT, &notes_path, Some(bad)).await;
        assert!(
            s == StatusCode::UNPROCESSABLE_ENTITY || s == StatusCode::BAD_REQUEST,
            "{why}: {s} {e}"
        );
    }

    assert!(w.h.told("ai.meeting-notes.created").await.is_empty());
    let (s, m) = w.act(&w.asha, &id, "review").await;
    assert_eq!(
        (s, &m["reviewedBy"], &m["actions"]),
        (
            StatusCode::OK,
            &json!("asha@acme.com"),
            &json!(["regenerate", "export", "remove-transcript", "delete"])
        )
    );
    assert_eq!(w.act(&w.asha, &id, "review").await.0, StatusCode::CONFLICT);
    let told = w.h.told("ai.meeting-notes.created").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0]["link"],
        json!({ "portal": "crm", "module": "leads", "id": "lead-1", "label": "Ravi Kumar" })
    );
    assert_eq!(
        (&told[0]["summary"], &told[0]["actionItems"][1]["owner"]),
        (&json!("We will ship on Friday."), &json!("Ravi"))
    );
    // Editing again asks for a new review.
    let (_, saved) = w.call(&w.asha, Method::PUT, &notes_path, Some(mine)).await;
    assert_eq!(
        (&saved["reviewedBy"], &saved["actions"][1]),
        (&Value::Null, &json!("review"))
    );

    // Notes cannot be edited while the meeting is not over.
    let (_, live) = w.book(&w.asha, json!({ "title": "Live", "meetUrl": "https://meet.google.com/lll-iiii-vvv", "consent": true })).await;
    let live_notes = nt(&format!("/meetings/{}/notes", live["id"].as_str().unwrap()));
    let (s, e) = w
        .call(
            &w.asha,
            Method::PUT,
            &live_notes,
            Some(json!({ "summary": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let (_, empty) = w.get(&w.asha, &live_notes).await;
    assert_eq!(
        (&empty["status"], &empty["notes"]),
        (&json!("none"), &Value::Null)
    );
}

#[tokio::test]
async fn exports_notes_as_markdown_or_text() {
    let w = world_with_events().await;
    let ((_, m), _) = tokio::join!(
        w.book(&w.asha, json!({ "title": "Weekly sync: Q4!", "scheduledAt": "2026-12-10T09:00:00Z", "transcript": { "text": "Asha: We ship on Friday." } })),
        w.h.ai_reply(ORG, Ok(NOTES), 300)
    );
    let id = m["id"].as_str().unwrap();
    let (s, md) = w.get(&w.asha, &nt(&format!("/meetings/{id}/export"))).await;
    assert_eq!(s, StatusCode::OK, "{md}");
    assert_eq!(
        (
            &md["mime"],
            md["fileName"]
                .as_str()
                .unwrap()
                .starts_with("weekly-sync-q4-"),
            md["fileName"].as_str().unwrap().ends_with(".md")
        ),
        (&json!("text/markdown"), true, true)
    );
    let body = md["content"].as_str().unwrap();
    assert!(
        body.starts_with("# Weekly sync: Q4!")
            && body.contains("- [ ] Send the plan (owner: Asha, due: Monday)")
            && !body.contains("## Transcript"),
        "{body}"
    );
    let (_, full) = w
        .get(
            &w.asha,
            &nt(&format!("/meetings/{id}/export?format=text&transcript=1")),
        )
        .await;
    let body = full["content"].as_str().unwrap();
    assert!(
        full["fileName"].as_str().unwrap().ends_with(".txt")
            && body.contains("TRANSCRIPT")
            && body.contains("Asha: We ship on Friday."),
        "{body}"
    );
    assert_eq!(
        w.get(&w.asha, &nt(&format!("/meetings/{id}/export?format=pdf")))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (_, none) = w.book(&w.asha, booking("Nothing yet")).await;
    let (s, e) = w
        .get(
            &w.asha,
            &nt(&format!(
                "/meetings/{}/export",
                none["id"].as_str().unwrap()
            )),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
}

/* ------------------------------------ access ------------------------------- */

#[tokio::test]
async fn shows_people_their_own_meetings_and_managers_all_of_them() {
    let w = world().await;
    let ravi = w.other_member("ravi@acme.com").await;
    let mine = w.booked().await;
    let (_, rm) = w.book(&ravi, json!({ "title": "Ravi's call", "meetUrl": "https://meet.google.com/rrr-aaaa-vvv", "consent": true })).await;
    let theirs = rm["id"].as_str().unwrap().to_owned();

    let ids = |v: &Value| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let (_, asha) = w.get(&w.asha, &nt("/meetings?bucket=upcoming")).await;
    assert_eq!(
        (ids(&asha), &asha["counts"]["upcoming"]),
        (vec![mine.clone()], &json!(1))
    );
    let (_, admin) = w.get(&w.admin, &nt("/meetings")).await;
    assert_eq!(admin["total"], 2);
    // A person cannot read or change what is not theirs; it is as if it were not there.
    for (method, path) in [
        (Method::GET, format!("/meetings/{theirs}")),
        (Method::GET, format!("/meetings/{theirs}/notes")),
        (Method::GET, format!("/meetings/{theirs}/transcript")),
        (Method::GET, format!("/meetings/{theirs}/activity")),
        (Method::GET, format!("/meetings/{theirs}/export")),
        (Method::DELETE, format!("/meetings/{theirs}")),
    ] {
        assert_eq!(
            w.call(&w.asha, method, &nt(&path), None).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    for what in [
        "cancel",
        "join",
        "stop",
        "retry",
        "regenerate",
        "review",
        "remove-transcript",
    ] {
        assert_eq!(
            w.act(&w.asha, &theirs, what).await.0,
            StatusCode::NOT_FOUND,
            "{what}"
        );
    }
    // Managers read and change every meeting.
    let (s, m) = w.act(&w.admin, &theirs, "cancel").await;
    assert_eq!(
        (s, &m["status"], &m["canChange"]),
        (StatusCode::OK, &json!("cancelled"), &json!(true))
    );

    // People named in the settings read every meeting but change none.
    w.settings(json!({ "viewerEmails": ["asha@acme.com", "Asha@acme.com"] }))
        .await;
    let (_, asha) = w.get(&w.asha, &nt("/meetings?bucket=failed")).await;
    assert_eq!(
        (ids(&asha), &asha["items"][0]["canChange"]),
        (vec![theirs.clone()], &json!(false))
    );
    assert_eq!(
        w.get(&w.asha, &nt(&format!("/meetings/{theirs}"))).await.0,
        StatusCode::OK
    );
    let (s, e) = w.act(&w.asha, &theirs, "retry").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
    assert_eq!(
        w.call(
            &w.asha,
            Method::DELETE,
            &nt(&format!("/meetings/{theirs}")),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    // Another organization never sees them.
    w.h.send(org_event("beta", 1, "Beta")).await;
    w.h.send(member_event("beta", "asha@acme.com", "owner", &["ai"], 1))
        .await;
    let (s, m) =
        w.h.call(
            Method::GET,
            &format!("/api/o/beta/notetaker/meetings/{mine}"),
            None,
            Some(&w.asha),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{m}");
    let (_, beta) =
        w.h.call(
            Method::GET,
            "/api/o/beta/notetaker/meetings",
            None,
            Some(&w.asha),
        )
        .await;
    assert_eq!(beta["total"], 0);
    // Nobody who is not signed in or not a member.
    assert_eq!(
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/notetaker/meetings"),
            None,
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/notetaker/meetings"),
            None,
            Some(&sso("stranger@x.com", false))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn lists_the_tabs_with_search_and_pages() {
    let w = world().await;
    for i in 0..3 {
        let link = format!("https://meet.google.com/aaa-bbbb-cc{}", ["a", "b", "c"][i]);
        let (s, _) = w.book(&w.asha, json!({ "title": format!("Sync {i}"), "meetUrl": link, "consent": true, "scheduledAt": iso(now_ms() + (i as i64 + 2) * HOUR) })).await;
        assert_eq!(s, StatusCode::CREATED);
    }
    let (_, all) = w.get(&w.asha, &nt("/meetings?pageSize=10")).await;
    assert_eq!(
        (&all["total"], &all["pageSize"], &all["counts"]),
        (
            &json!(3),
            &json!(10),
            &json!({ "upcoming": 3, "live": 0, "completed": 0, "failed": 0 })
        )
    );
    assert_eq!(all["items"][0]["title"], "Sync 0");
    let (_, page) = w.get(&w.asha, &nt("/meetings?pageSize=10&page=1")).await;
    assert_eq!(
        (page["items"].as_array().unwrap().len(), &page["page"]),
        (0, &json!(1))
    );
    let (_, found) = w.get(&w.asha, &nt("/meetings?q=sync%201")).await;
    assert_eq!(found["total"], 1);
    let (_, odd) = w
        .get(&w.asha, &nt("/meetings?bucket=nothing&pageSize=7&page=x"))
        .await;
    assert_eq!(
        (&odd["total"], &odd["pageSize"], &odd["page"]),
        (&json!(3), &json!(25), &json!(0))
    );
    let (_, live) = w.get(&w.asha, &nt("/meetings?bucket=live")).await;
    assert_eq!(live["total"], 0);
}

#[tokio::test]
async fn deletes_a_meeting_with_everything_kept_for_it() {
    let w = world_with_events().await;
    let ((_, m), _) = tokio::join!(
        w.book(
            &w.asha,
            json!({ "title": "Call", "transcript": { "text": "Asha: Hello there." } })
        ),
        w.h.ai_reply(ORG, Ok(NOTES), 300)
    );
    let id = m["id"].as_str().unwrap().to_owned();
    let path = nt(&format!("/meetings/{id}"));
    let (s, gone) = w.call(&w.asha, Method::DELETE, &path, None).await;
    assert_eq!((s, &gone["ok"]), (StatusCode::OK, &json!(true)), "{gone}");
    assert_eq!(w.get(&w.asha, &path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.call(&w.asha, Method::DELETE, &path, None).await.0,
        StatusCode::NOT_FOUND
    );
    for name in [
        "_notetaker_notes",
        "_notetaker_lines",
        "_notetaker_activity",
    ] {
        let key = if name == "_notetaker_notes" {
            "_id"
        } else {
            "meeting"
        };
        let left =
            w.h.records
                .db
                .collection::<Document>(name)
                .count_documents(doc! { key: &id })
                .await
                .unwrap();
        assert_eq!(left, 0, "{name}");
    }
    let (_, list) = w.get(&w.asha, &nt("/meetings?bucket=completed")).await;
    assert_eq!(list["total"], 0);
}

/* ---------------------------------- retention ------------------------------- */

#[tokio::test]
async fn removes_old_audio_and_old_transcripts_and_nothing_else() {
    let w = world_with_events().await;
    let fake = w.fake();
    w.settings(json!({ "audioRetentionHours": 2, "transcriptRetentionDays": 30 }))
        .await;
    let (id, session) = w.joined().await;
    assert_eq!(fake.started.lock().unwrap()[0].audio_retention_hours, 2);
    w.state(&session, "IN_MEETING").await;
    w.worker_says(json!({ "event": "segment", "session": session, "index": 0, "audioKept": true, "lines": [{ "text": "Words that stay a while." }] })).await;
    fake.set(
        &session,
        SessionView {
            state: "IN_MEETING".into(),
            segments_total: 1,
            ..SessionView::default()
        },
    );
    w.act(&w.asha, &id, "stop").await;
    w.tick_with_notes(Ok(NOTES)).await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(m["status"], "completed");
    // The audio is still the worker's: it was not told to forget.
    assert!(fake.forgotten.lock().unwrap().is_empty());
    sweep(w.h.records.clone()).await.unwrap();
    assert!(fake.dropped.lock().unwrap().is_empty(), "too early");

    let parts = w.h.records.db.collection::<Document>("_notetaker_parts");
    parts
        .update_one(
            doc! { "meeting": &id },
            doc! { "$set": { "doneAt": now_ms() - 3 * HOUR } },
        )
        .await
        .unwrap();
    sweep(w.h.records.clone()).await.unwrap();
    assert_eq!(*fake.dropped.lock().unwrap(), vec![(session.clone(), 0)]);
    assert_eq!(*fake.forgotten.lock().unwrap(), vec![session.clone()]);
    let kept = parts
        .count_documents(doc! { "meeting": &id, "audioKept": true })
        .await
        .unwrap();
    assert_eq!(kept, 0);
    assert_eq!(w.meeting(&w.asha, &id).await["transcriptLines"], 1);

    // The transcript goes after its days; the notes stay.
    w.age(&id, json!({ "endedAt": iso(now_ms() - 40 * DAY) }))
        .await;
    sweep(w.h.records.clone()).await.unwrap();
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (&m["transcriptLines"], &m["notes"]["summary"]),
        (&json!(0), &json!("The team agreed to ship on Friday."))
    );
    assert!(m["transcriptPurgedAt"].is_string(), "{m}");
    assert_eq!(
        m["actions"],
        json!(["add-transcript", "review", "export", "delete"])
    );
    let (_, page) = w
        .get(&w.asha, &nt(&format!("/meetings/{id}/transcript")))
        .await;
    assert_eq!(
        (&page["total"], page["purgedAt"].is_string()),
        (&json!(0), true)
    );
}

#[tokio::test]
async fn lets_a_person_remove_a_transcript_and_clears_what_is_left_of_deleted_meetings() {
    let w = world_with_events().await;
    let ((_, m), _) = tokio::join!(
        w.book(
            &w.asha,
            json!({ "title": "Call", "transcript": { "text": "Asha: Hello there." } })
        ),
        w.h.ai_reply(ORG, Ok(NOTES), 300)
    );
    let id = m["id"].as_str().unwrap().to_owned();
    let path = nt(&format!("/meetings/{id}/transcript"));
    let (s, m) = w.call(&w.asha, Method::DELETE, &path, None).await;
    assert_eq!(
        (s, &m["transcriptLines"]),
        (StatusCode::OK, &json!(0)),
        "{m}"
    );
    assert_eq!(
        w.call(&w.asha, Method::DELETE, &path, None).await.0,
        StatusCode::CONFLICT
    );

    // Words left behind by a meeting that is gone are removed by the sweep.
    let lines = w.h.records.db.collection::<Document>("_notetaker_lines");
    lines.insert_one(doc! { "orgId": ORG, "meeting": "ghost", "seg": 0, "n": 0, "speaker": "", "text": "Left behind" }).await.unwrap();
    sweep(w.h.records.clone()).await.unwrap();
    assert_eq!(
        lines
            .count_documents(doc! { "meeting": "ghost" })
            .await
            .unwrap(),
        0
    );
    // A transcript of a meeting that is not over is not removed.
    let (id, session) = w.joined().await;
    w.state(&session, "IN_MEETING").await;
    w.part(&session, 0, json!([{ "text": "Still talking" }]))
        .await;
    assert_eq!(
        w.call(
            &w.asha,
            Method::DELETE,
            &nt(&format!("/meetings/{id}/transcript")),
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    w.settings(json!({ "transcriptRetentionDays": 1 })).await;
    w.age(&id, json!({ "scheduledAt": iso(now_ms() - 10 * DAY) }))
        .await;
    sweep(w.h.records.clone()).await.unwrap();
    assert_eq!(w.meeting(&w.asha, &id).await["transcriptLines"], 1);
}

/* ------------------------------------ settings ------------------------------ */

#[tokio::test]
async fn saves_the_settings_of_the_organization() {
    let w = world().await;
    let (s, d) = w.get(&w.asha, &nt("/settings")).await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(
        (
            &d["enabled"],
            &d["botName"],
            &d["maxMinutes"],
            &d["audioRetentionHours"],
            &d["transcriptRetentionDays"]
        ),
        (
            &json!(true),
            &json!("Note Taker"),
            &json!(120),
            &json!(0),
            &json!(180)
        )
    );
    assert_eq!(
        w.put_settings(&w.asha, json!({ "maxMinutes": 60 })).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, saved) = w.put_settings(&w.owner, json!({ "botName": "Scribe", "maxMinutes": 60, "viewerEmails": "hr@acme.com, Hr@acme.com\ncfo@acme.com", "consentMessage": "We record this." })).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (
            &saved["botName"],
            &saved["maxMinutes"],
            &saved["viewerEmails"],
            &saved["consentWords"]
        ),
        (
            &json!("Scribe"),
            &json!(60),
            &json!(["hr@acme.com", "cfo@acme.com"]),
            &json!("We record this.")
        )
    );
    // What is left out stays; a second save changes the same record.
    let (_, again) = w
        .put_settings(&w.admin, json!({ "transcriptRetentionDays": 90 }))
        .await;
    assert_eq!(
        (&again["botName"], &again["transcriptRetentionDays"]),
        (&json!("Scribe"), &json!(90))
    );
    assert_eq!(
        w.h.records
            .all(ORG, "notetaker-settings", &Map::new())
            .await
            .unwrap()
            .len(),
        1
    );
    for bad in [
        json!({ "maxMinutes": 2 }),
        json!({ "botName": "" }),
        json!({ "viewerEmails": ["nobody"] }),
        json!({ "defaultLanguage": "fr" }),
    ] {
        assert_eq!(
            w.put_settings(&w.admin, bad).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let (_, options) = w.get(&w.asha, &nt("/options")).await;
    assert_eq!(
        (
            &options["botName"],
            &options["uses"][0]["value"],
            options["languages"].as_array().unwrap().len()
        ),
        (&json!("Scribe"), &json!("general"), 4)
    );
    // The bot starts under the name and with the words chosen.
    let fake = w.fake();
    w.booked().await;
    w.tick().await;
    let started = fake.started.lock().unwrap();
    assert_eq!(
        (
            started[0].display_name.as_str(),
            started[0].consent_message.as_str(),
            started[0].max_minutes
        ),
        ("Scribe", "We record this.", 60)
    );
}

/* -------------------------------------- tools ------------------------------- */

async fn call(app: &mut McpClient, tool: &str, args: Value) -> Result<Value, String> {
    let mut args = args;
    args["org"] = json!(ORG);
    app.call(tool, args).await
}

#[tokio::test]
async fn gives_ai_clients_every_step() {
    let w = world_with_events().await;
    w.opens_mcp().await;
    let ravi = w.other_member("ravi@acme.com").await;
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let mut read_only = w.h.mcp_as(ORG, "asha@acme.com", false).await;

    let booked = call(&mut asha, "schedule_meeting", json!({ "title": "Weekly sync", "meet_url": LINK, "consent": true, "kind": "standup", "reason": "Asked to take notes" })).await.unwrap();
    let id = booked["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (&booked["status"], &booked["owner"], &booked["use"]),
        (&json!("queued"), &json!("asha@acme.com"), &json!("standup"))
    );
    let bad = call(
        &mut asha,
        "schedule_meeting",
        json!({ "title": "x", "meet_url": LINK, "reason": "No consent" }),
    )
    .await;
    assert!(bad.is_err(), "{bad:?}");
    assert!(
        call(
            &mut read_only,
            "schedule_meeting",
            json!({ "title": "x", "meet_url": LINK, "consent": true, "reason": "Read only" })
        )
        .await
        .is_err()
    );

    let list = call(&mut asha, "list_meetings", json!({ "tab": "upcoming" }))
        .await
        .unwrap();
    assert_eq!(
        (&list["total"], &list["items"][0]["id"]),
        (&json!(1), &json!(id))
    );
    let (_, theirs) = w.book(&ravi, json!({ "title": "Ravi", "meetUrl": "https://meet.google.com/rrr-aaaa-vvv", "consent": true })).await;
    let theirs = theirs["id"].as_str().unwrap();
    assert!(
        call(&mut asha, "get_meeting", json!({ "id": theirs }))
            .await
            .is_err()
    );
    assert_eq!(
        call(&mut dev, "list_meetings", json!({})).await.unwrap()["total"],
        2
    );
    assert_eq!(
        call(&mut asha, "get_meeting", json!({ "id": id }))
            .await
            .unwrap()["title"],
        "Weekly sync"
    );

    assert_eq!(
        call(
            &mut asha,
            "cancel_meeting",
            json!({ "id": id, "reason": "Not needed" })
        )
        .await
        .unwrap()["status"],
        "cancelled"
    );
    assert_eq!(
        call(
            &mut asha,
            "retry_meeting",
            json!({ "id": id, "reason": "Needed after all" })
        )
        .await
        .unwrap()["status"],
        "queued"
    );
    assert!(
        call(
            &mut asha,
            "stop_meeting",
            json!({ "id": id, "reason": "Too early" })
        )
        .await
        .is_err()
    );
    let later = call(&mut asha, "schedule_meeting", json!({ "title": "Later", "meet_url": "https://meet.google.com/lll-aaaa-ttt", "consent": true, "scheduled_at": iso(now_ms() + 5 * HOUR), "reason": "Booked" })).await.unwrap();
    let later = later["id"].as_str().unwrap();
    assert_eq!(
        call(
            &mut asha,
            "join_meeting_now",
            json!({ "id": later, "reason": "Started early" })
        )
        .await
        .unwrap()["status"],
        "queued"
    );

    // Words, notes, review, export and the trail.
    let (made, _) = tokio::join!(
        call(
            &mut asha,
            "schedule_meeting",
            json!({ "title": "Call", "transcript": "Asha: We ship on Friday.", "linked_portal": "crm", "linked_module": "leads", "linked_id": "lead-9", "linked_label": "Ravi Kumar", "reason": "Notes of a call" })
        ),
        w.h.ai_reply(ORG, Ok(NOTES), 100)
    );
    let made = made.unwrap();
    let done = made["id"].as_str().unwrap();
    let notes = call(&mut asha, "get_meeting_notes", json!({ "id": done }))
        .await
        .unwrap();
    assert_eq!(
        (&notes["status"], &notes["notes"]["summary"]),
        (
            &json!("ready"),
            &json!("The team agreed to ship on Friday.")
        )
    );
    let changed = call(&mut asha, "update_meeting_notes", json!({ "id": done, "summary": "Ship on Friday.", "action_items": [{ "text": "Send the plan", "owner": "Asha" }], "reason": "Made it shorter" })).await.unwrap();
    assert_eq!(
        (
            &changed["notes"]["summary"],
            &changed["notes"]["decisions"],
            &changed["notes"]["actionItems"][0]["due"]
        ),
        (
            &json!("Ship on Friday."),
            &json!(["Ship on Friday"]),
            &json!("")
        )
    );
    let reviewed = call(
        &mut asha,
        "review_meeting_notes",
        json!({ "id": done, "reason": "Checked" }),
    )
    .await
    .unwrap();
    assert_eq!(reviewed["reviewedBy"], "asha@acme.com");
    assert_eq!(w.h.told("ai.meeting-notes.created").await.len(), 1);
    let page = call(
        &mut asha,
        "get_meeting_transcript",
        json!({ "id": done, "q": "friday" }),
    )
    .await
    .unwrap();
    assert_eq!(page["total"], 1);
    let file = call(
        &mut asha,
        "export_meeting_notes",
        json!({ "id": done, "format": "text", "with_transcript": true }),
    )
    .await
    .unwrap();
    assert!(
        file["content"]
            .as_str()
            .unwrap()
            .contains("Ship on Friday."),
        "{file}"
    );
    let trail = call(&mut asha, "get_meeting_activity", json!({ "id": done }))
        .await
        .unwrap();
    assert!(
        trail["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "notes-reviewed")
    );
    let (again, _) = tokio::join!(
        call(
            &mut asha,
            "regenerate_meeting_notes",
            json!({ "id": done, "reason": "Try again" })
        ),
        w.h.ai_reply(ORG, Ok(NOTES), 100)
    );
    assert_eq!(
        again.unwrap()["notes"]["summary"],
        "The team agreed to ship on Friday."
    );

    // A meeting that failed gets its words by hand.
    let failed = call(
        &mut asha,
        "cancel_meeting",
        json!({ "id": later, "reason": "Not needed" }),
    )
    .await
    .unwrap();
    assert_eq!(failed["status"], "cancelled");
    let (added, _) = tokio::join!(
        call(
            &mut asha,
            "add_meeting_transcript",
            json!({ "id": later, "text": "Asha: Hello.", "reason": "Pasted" })
        ),
        w.h.ai_reply(ORG, Ok(NOTES), 100)
    );
    assert_eq!(added.unwrap()["status"], "completed");

    // The steps that cannot be undone ask first.
    let no = call(
        &mut asha,
        "delete_meeting",
        json!({ "id": later, "reason": "Done with it" }),
    )
    .await;
    assert!(no.is_err(), "{no:?}");
    assert_eq!(
        call(
            &mut asha,
            "remove_meeting_transcript",
            json!({ "id": later, "reason": "Privacy", "confirm": true })
        )
        .await
        .unwrap()["transcriptLines"],
        0
    );
    assert_eq!(
        call(
            &mut asha,
            "delete_meeting",
            json!({ "id": later, "reason": "Done with it", "confirm": true })
        )
        .await
        .unwrap()["ok"],
        true
    );
    assert!(
        call(&mut asha, "get_meeting", json!({ "id": later }))
            .await
            .is_err()
    );

    // The settings are for managers.
    assert!(
        call(&mut asha, "get_notetaker_settings", json!({}))
            .await
            .is_err()
    );
    assert!(
        call(
            &mut asha,
            "update_notetaker_settings",
            json!({ "max_minutes": 30, "reason": "Shorter" })
        )
        .await
        .is_err()
    );
    let set = call(&mut dev, "update_notetaker_settings", json!({ "max_minutes": 30, "transcript_retention_days": 7, "viewer_emails": ["hr@acme.com"], "reason": "Shorter meetings" })).await.unwrap();
    assert_eq!(
        (
            &set["maxMinutes"],
            &set["transcriptRetentionDays"],
            &set["viewerEmails"]
        ),
        (&json!(30), &json!(7), &json!(["hr@acme.com"]))
    );
    assert_eq!(
        call(&mut dev, "get_notetaker_settings", json!({}))
            .await
            .unwrap()["maxMinutes"],
        30
    );
    let _ = (w.h.run_schedules().await, w.owner.len());
}

#[tokio::test]
async fn offers_every_tool_and_prompt() {
    let w = world().await;
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let names: Vec<String> = dev
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for tool in [
        "list_meetings",
        "get_meeting",
        "get_meeting_notes",
        "get_meeting_transcript",
        "get_meeting_activity",
        "export_meeting_notes",
        "schedule_meeting",
        "join_meeting_now",
        "stop_meeting",
        "cancel_meeting",
        "retry_meeting",
        "regenerate_meeting_notes",
        "update_meeting_notes",
        "add_meeting_transcript",
        "review_meeting_notes",
        "remove_meeting_transcript",
        "delete_meeting",
        "get_notetaker_settings",
        "update_notetaker_settings",
    ] {
        assert!(names.contains(&tool.to_owned()), "{tool}");
    }
    // The prompts are shipped and can be tuned like any other: one rule text and one request per kind of meeting.
    let (_, prompts) = w.get(&w.admin, "/ai/prompts").await;
    let keys: Vec<String> = prompts["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["key"].as_str().map(str::to_owned))
        .collect();
    for key in [
        "notetaker.notes.rules",
        "notetaker.notes.general",
        "notetaker.notes.sales",
        "notetaker.notes.standup",
        "notetaker.notes.interview",
        "notetaker.notes.support",
    ] {
        assert!(keys.contains(&key.to_owned()), "{key} in {keys:?}");
    }
}
