//! The Note Taker in the CRM's phone app: a person reads a screen, fills its form and presses its button.

use super::*;
use dashapp_sdui::testing::{pressed, submit, words};

impl World {
    async fn screen(&self, who: &str, route: &str) -> Value {
        let (s, v) = self.get(who, &nt(&format!("/screens/{route}"))).await;
        assert_eq!(s, StatusCode::OK, "{route}: {v}");
        v
    }

    async fn press(
        &self,
        who: &str,
        screen: &Value,
        label: &str,
        typed: Value,
    ) -> (StatusCode, Value) {
        let (method, url, body) = submit(screen, label, &typed);
        let method: Method = method.parse().unwrap();
        self.h.call(method, &url, Some(body), Some(who)).await
    }

    async fn pressed_ok(&self, who: &str, screen: &Value, label: &str, typed: Value) -> Value {
        let (s, v) = self.press(who, screen, label, typed).await;
        assert!(s.is_success(), "{label}: {s} {v}");
        v
    }

    /// The titles in one tab of the phone's list.
    async fn tab(&self, who: &str, bucket: &str, more: &str) -> Vec<Value> {
        let path = nt(&format!("/phone/meetings?bucket={bucket}&page=0{more}"));
        let (s, v) = self.get(who, &path).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["items"].as_array().unwrap().clone()
    }

    /// A meeting that is over, with notes and three lines of transcript.
    async fn over(&self) -> String {
        let said = "Asha: We ship on Friday.\nRavi: I will book the room.\nAsha: Good.";
        let body = json!({ "title": "Weekly sync", "scheduledAt": "2026-12-10T09:00:00Z", "transcript": { "text": said },
            "linked": { "portal": "crm", "module": "leads", "id": "lead-1", "label": "Ravi Kumar" } });
        let ((s, m), _) = tokio::join!(
            self.book(&self.asha, body),
            self.h.ai_reply(ORG, Ok(NOTES), 300)
        );
        assert_eq!(s, StatusCode::CREATED, "{m}");
        m["id"].as_str().unwrap().to_owned()
    }

    async fn file(&self, who: &str, path: &str) -> (StatusCode, String, String) {
        let path = format!("/api/o/{ORG}{}", nt(path));
        let res = self
            .h
            .raw(Method::GET, &path, Default::default(), None, Some(who))
            .await;
        let named = res.headers().get("content-disposition");
        let named = named.map_or("", |v| v.to_str().unwrap()).to_owned();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await;
        let text = String::from_utf8(bytes.unwrap().to_vec()).unwrap();
        (status, named, text)
    }
}

#[tokio::test]
async fn books_a_meeting_from_the_phone_and_calls_it_off() {
    let w = world_with_events().await;
    let form = w.screen(&w.asha, "new").await;
    let day = iso(now_ms() + 30 * DAY)[..10].to_owned();
    let good = json!({ "book.title": "Roadmap", "book.meetUrl": LINK, "book.day": day, "book.time": "15:30",
        "book.consent": "yes" });
    for (field, bad, at) in [
        ("book.title", "", "title"),
        ("book.meetUrl", "https://example.com/x", "meetUrl"),
        ("book.day", "soon", "scheduledAt"),
        ("book.time", "half past", "scheduledAt"),
        ("book.consent", "", "consent"),
    ] {
        let mut wrong = good.clone();
        wrong[field] = json!(bad);
        let (s, e) = w.press(&w.asha, &form, "Schedule", wrong).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {e}");
        assert!(e["fields"][at].is_string(), "{field}: {e}");
        // The field shows it: it listens to that name.
        assert!(words(&form).contains(&format!("book.errors.{at}")) || words(&form).contains(at));
    }
    let made = w.pressed_ok(&w.asha, &form, "Schedule", good).await;
    let id = made["id"].as_str().unwrap();
    assert_eq!(made["route"], format!("notetaker/meeting/{id}"));
    // Typed in the organization's own time, which is India's until it says otherwise.
    let m = w.meeting(&w.asha, id).await;
    assert_eq!(
        (&m["scheduledAt"], &m["status"]),
        (&json!(format!("{day}T10:00:00Z")), &json!("scheduled"))
    );

    let home = w.screen(&w.asha, "home").await;
    assert_eq!(home["state"]["tab"], "upcoming");
    for label in ["Upcoming (1)", "Live (0)", "Completed (0)", "Failed (0)"] {
        assert!(words(&home).contains(label), "{label}: {home}");
    }
    let rows = w.tab(&w.asha, "upcoming", "&q=road").await;
    assert_eq!(rows[0]["title"], "Roadmap");
    assert!(
        rows[0]["subtitle"].as_str().unwrap().contains("15:30")
            || rows[0]["subtitle"].as_str().unwrap().contains("3:30")
    );
    assert!(w.tab(&w.asha, "upcoming", "&q=nothing").await.is_empty());

    let page = w.screen(&w.asha, &format!("meeting/{id}")).await;
    w.pressed_ok(&w.asha, &page, "Cancel", json!({})).await;
    let page = w.screen(&w.asha, &format!("meeting/{id}")).await;
    assert!(words(&page).contains("Cancelled"), "{page}");
    w.pressed_ok(&w.asha, &page, "Delete", json!({})).await;
    let (s, _) = w.get(&w.asha, &nt(&format!("/screens/meeting/{id}"))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_meeting_without_a_day_is_joined_now_and_stopped_from_the_phone() {
    let w = world_with_events().await;
    w.fake();
    let form = w.screen(&w.asha, "new").await;
    let now = json!({ "book.title": "Stand-up", "book.meetUrl": LINK, "book.consent": "yes" });
    let made = w.pressed_ok(&w.asha, &form, "Schedule", now).await;
    let id = made["id"].as_str().unwrap();
    w.tick().await;
    w.state(&format!("{id}-1"), "IN_MEETING").await;
    // What is going on now is what the tabs open on.
    let home = w.screen(&w.asha, "home").await;
    assert_eq!(home["state"]["tab"], "live");
    assert_eq!(
        w.tab(&w.asha, "live", "").await[0]["badge"]["text"],
        "Listening"
    );
    let page = w.screen(&w.asha, &format!("meeting/{id}")).await;
    assert!(words(&page).contains("Refresh"));
    w.pressed_ok(&w.asha, &page, "Stop", json!({})).await;
    assert_eq!(w.meeting(&w.asha, id).await["stopRequested"], true);
}

#[tokio::test]
async fn notes_are_read_changed_approved_and_shared_from_the_phone() {
    let w = world_with_events().await;
    let id = w.over().await;
    let at = format!("meeting/{id}");
    let page = w.screen(&w.asha, &at).await;
    for said in [
        "The team agreed to ship on Friday.",
        "○ Send the plan",
        "Asha · Monday",
        "• Ship on Friday",
    ] {
        assert!(words(&page).contains(said), "{said}: {page}");
    }

    // The lead's name opens the lead, and the lead gets the notes once they are approved.
    assert_eq!(pressed(&page, "Ravi Kumar")[0]["route"], "lead/lead-1");
    w.pressed_ok(&w.asha, &page, "Approve the notes", json!({}))
        .await;
    let page = w.screen(&w.asha, &at).await;
    assert!(!words(&page).contains("Approve the notes"), "{page}");

    let form = w.screen(&w.asha, &format!("{at}/edit")).await;
    assert_eq!(form["state"]["notes.item0.text"], "Send the plan");
    let typed = json!({ "notes.summary": "We ship on Friday.", "notes.item0.done": "yes", "notes.item1.text": " ",
        "notes.item2.text": "Tell the client", "notes.item2.owner": "Ravi", "notes.blockers": "No tester\n\n  No room " });
    w.pressed_ok(&w.asha, &form, "Save", typed).await;
    let notes = w.meeting(&w.asha, &id).await["notes"].clone();
    assert_eq!(
        (
            &notes["summary"],
            &notes["actionItems"],
            &notes["blockers"],
            &notes["decisions"]
        ),
        (
            &json!("We ship on Friday."),
            &json!([
                { "text": "Send the plan", "owner": "Asha", "due": "Monday", "done": true },
                { "text": "Tell the client", "owner": "Ravi", "due": "", "done": false }
            ]),
            &json!(["No tester", "No room"]),
            &json!(["Ship on Friday"])
        )
    );

    // The files the share sheet gets, with a name of their own.
    let (s, named, md) = w
        .file(&w.asha, &format!("/phone/meetings/{id}/notes.md"))
        .await;
    assert_eq!(s, StatusCode::OK, "{md}");
    assert!(
        named.contains("weekly-sync-") && named.contains(".md"),
        "{named}"
    );
    assert!(
        md.contains("- [x] Send the plan") && !md.contains("## Transcript"),
        "{md}"
    );
    let whole = format!("/phone/meetings/{id}/notes-and-transcript.md");
    let (_, _, md) = w.file(&w.asha, &whole).await;
    assert!(md.contains("I will book the room."), "{md}");
    let page = w.screen(&w.asha, &at).await;
    let share = pressed(&page, "Share with transcript");
    assert!(
        share[0]["url"].as_str().unwrap().ends_with(&whole),
        "{share:?}"
    );

    let (_, found) = w
        .get(
            &w.asha,
            &nt(&format!(
                "/phone/meetings/{id}/transcript?page=0&pageSize=100&q=room"
            )),
        )
        .await;
    assert_eq!(
        (
            &found["total"],
            &found["items"][0]["title"],
            &found["items"][0]["subtitle"]
        ),
        (&json!(1), &json!("I will book the room."), &json!("Ravi"))
    );
    let list = w.screen(&w.asha, &format!("{at}/transcript")).await;
    assert!(words(&list).contains("Weekly sync"));
}

#[tokio::test]
async fn words_are_pasted_when_nothing_was_heard() {
    let w = world_with_events().await;
    let id = w.booked().await;
    w.act(&w.asha, &id, "cancel").await;
    let page = w.screen(&w.asha, &format!("meeting/{id}")).await;
    assert_eq!(
        pressed(&page, "Paste a transcript")[0]["route"],
        format!("notetaker/meeting/{id}/words")
    );
    let form = w.screen(&w.asha, &format!("meeting/{id}/words")).await;
    let (s, e) = w.press(&w.asha, &form, "Write the notes", json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert!(e["fields"]["transcript"].is_string(), "{e}");
    let said = json!({ "words.text": "Asha: We ship on Friday." });
    let (_, _) = tokio::join!(
        w.pressed_ok(&w.asha, &form, "Write the notes", said),
        w.h.ai_reply(ORG, Ok(NOTES), 300)
    );
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "completed");
}

#[tokio::test]
async fn the_phone_shows_nobody_a_meeting_they_cannot_see_on_the_web() {
    let w = world_with_events().await;
    let ravi = w.other_member("ravi@acme.com").await;
    let id = w.over().await;
    let at = format!("meeting/{id}");
    let pages = [
        at.clone(),
        format!("{at}/edit"),
        format!("{at}/transcript"),
        format!("{at}/words"),
    ];
    for page in &pages {
        let (s, _) = w.get(&ravi, &nt(&format!("/screens/{page}"))).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{page}");
    }
    for path in ["transcript", "notes.md", "notes-and-transcript.md"] {
        let (s, ..) = w.file(&ravi, &format!("/phone/meetings/{id}/{path}")).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    let form = w.screen(&w.asha, &format!("{at}/edit")).await;
    let (s, _) = w.press(&ravi, &form, "Save", json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(w.tab(&ravi, "completed", "").await.is_empty());

    // Shared with him, he reads it and changes nothing.
    let people = Some(json!({ "emails": ["ravi@acme.com"] }));
    let (s, v) = w
        .call(
            &w.asha,
            Method::PUT,
            &nt(&format!("/meetings/{id}/sharing")),
            people,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let row = w.tab(&ravi, "completed", "&scope=shared").await[0].clone();
    assert!(row["meta"].to_string().contains("Shared with you"), "{row}");
    let page = w.screen(&ravi, &at).await;
    assert!(words(&page).contains("Send the plan"));
    for label in [
        "Edit the notes",
        "Delete",
        "Write again",
        "Approve the notes",
    ] {
        assert!(!words(&page).contains(label), "{label}: {page}");
    }
    let (s, _) = w.press(&ravi, &form, "Save", json!({})).await;
    assert!(s.is_client_error(), "{s}");
    let (s, _) = w.get(&w.asha, &nt("/screens/nowhere")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
