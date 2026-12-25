//! Meetings a note taker joined (see `tests.rs`). Asha and Ravi report to Meera. What the AI portal says arrives as
//! its events, with the shapes of the meeting contract.

use crate::tests::{ORG, World, world, world_that};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::sso;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const CLASH: StatusCode = StatusCode::CONFLICT;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const NEVER: StatusCode = StatusCode::FORBIDDEN;
const ASHA: &str = "asha@acme.com";
const RAVI: &str = "ravi@acme.com";
const MEERA: &str = "meera@acme.com";
const MEET: &str = "https://meet.google.com/abc-defg-hij";

impl World {
    async fn profile(&self, email: &str) -> String {
        self.only("profiles", "email", email).await.id
    }

    /// What the Note Taker says about a meeting; `about` is the profile it is linked to.
    async fn meeting(
        &self,
        kind: &str,
        id: &str,
        owner: &str,
        about: Option<(&str, &str)>,
        extra: Value,
    ) {
        let (portal, module, link, label) = match about {
            Some((profile, name)) => ("employee", "profiles", profile, name),
            None => ("crm", "leads", "l1", "A lead"),
        };
        let mut values = json!({
            "title": "Weekly sync", "status": "scheduled", "scheduledAt": "2999-01-01T10:00:00Z", "use": "general",
            "owner": owner, "linkedPortal": portal, "linkedModule": module, "linkedId": link, "linkedLabel": label,
        });
        for (k, v) in extra.as_object().unwrap() {
            values[k] = v.clone();
        }
        let data = json!({ "id": id, "title": values["title"], "changed": [], "source": null, "values": values });
        self.h
            .send(Envelope::new(kind, "ai", ORG, owner, 0, data))
            .await;
    }

    async fn notes(&self, id: &str, about: Value, extra: Value) {
        let mut values = json!({
            "meetingAt": "2999-01-01T10:00:00Z", "reviewedBy": ASHA, "link": about,
            "summary": "We agreed the plan.", "decisions": ["Ship on Friday"],
            "actionItems": [
                { "text": "Write the notes", "owner": "Asha", "due": "Friday", "done": false },
                { "text": "Book the room", "owner": "Ravi", "due": "", "done": false },
                { "text": "Check the numbers", "owner": "", "due": "", "done": false },
            ],
            "followUps": ["Meet again"], "blockers": ["Waiting for the design"],
        });
        for (k, v) in extra.as_object().unwrap() {
            values[k] = v.clone();
        }
        let data = json!({ "id": id, "title": "Weekly sync", "values": values, "changed": [], "source": "ai.meetings:m1" });
        self.h
            .send(Envelope::new(
                "ai.meeting-notes.created",
                "ai",
                ORG,
                ASHA,
                0,
                data,
            ))
            .await;
    }

    async fn link_to(&self, email: &str, name: &str) -> Value {
        let id = self.profile(email).await;
        json!({ "portal": "employee", "module": "profiles", "id": id, "label": name })
    }

    /// What the person (by email) sees at `/me/meetings`.
    async fn list(&self, email: &str, query: &str) -> Value {
        self.see(&sso(email, false), &format!("/me/meetings{query}"))
            .await
    }

    async fn ids(&self, who: &str) -> Vec<String> {
        let all = self.list(who, "").await;
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect()
    }

    /// A meeting about Asha with reviewed notes.
    async fn meeting_with_notes(&self, id: &str, owner: &str, use_: &str) {
        let asha = self.profile(ASHA).await;
        self.meeting(
            "ai.meetings.created",
            id,
            owner,
            Some((&asha, "Asha Rao")),
            json!({ "use": use_ }),
        )
        .await;
        self.notes(id, self.link_to(ASHA, "Asha Rao").await, json!({}))
            .await;
    }
}

fn ask(over: Value) -> Value {
    let mut body = json!({ "title": "Planning", "meetUrl": MEET, "consent": true });
    for (k, v) in over.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

#[tokio::test]
async fn a_note_taker_is_asked_for_with_the_contracts_event() {
    let w = world_that(true).await;
    let (s, sent) = w.post(&w.asha, "/me/meetings", ask(json!({ "meetUrl": format!("{MEET}?authuser=1"), "language": "en", "use": "standup", "scheduledAt": "2999-01-01T09:30:00+05:30" }))).await;
    assert_eq!(s, MADE, "{sent}");
    assert_eq!(sent["request"]["status"], "sent");
    let told = w.h.told("employee.meeting-requests.created").await;
    assert_eq!(told.len(), 1);
    let asha = w.profile(ASHA).await;
    let v = &told[0];
    assert_eq!(v["title"], "Planning");
    assert_eq!(v["meetUrl"], MEET, "what follows ? is left out");
    assert_eq!(v["scheduledAt"], "2999-01-01T04:00:00Z");
    assert_eq!(
        (
            v["language"].as_str(),
            v["use"].as_str(),
            v["consent"].as_bool()
        ),
        (Some("en"), Some("standup"), Some(true))
    );
    assert_eq!(v["requestedBy"], ASHA);
    assert_eq!(
        v["link"],
        json!({ "portal": "employee", "module": "profiles", "id": asha, "label": "Asha Rao" })
    );
    let (s, again) = w
        .post(
            &w.asha,
            "/me/meetings",
            ask(json!({ "meetUrl": MEET, "scheduledAt": "2999-01-01T04:00:00Z" })),
        )
        .await;
    assert_eq!(
        (s, again["error"].as_str().is_some()),
        (CLASH, true),
        "{again}"
    );
    // Without a time the note taker joins now, and without a language the organization's default is used.
    let (s, _) = w.post(&w.asha, "/me/meetings", ask(json!({}))).await;
    assert_eq!(s, MADE);
    let told = w.h.told("employee.meeting-requests.created").await;
    assert_eq!(
        (
            told[1]["scheduledAt"].clone(),
            told[1]["language"].clone(),
            told[1]["use"].clone()
        ),
        (Value::Null, Value::Null, json!("general"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_request_is_checked_before_it_is_sent() {
    let w = world_that(true).await;
    let wrong = |over: Value, field: &'static str| {
        let w = &w;
        async move {
            let (s, v) = w.post(&w.asha, "/me/meetings", ask(over)).await;
            assert_eq!(s, WRONG, "{v}");
            assert!(v["fields"][field].is_string(), "{field}: {v}");
        }
    };
    wrong(json!({ "title": " " }), "title").await;
    wrong(json!({ "title": "x".repeat(121) }), "title").await;
    wrong(json!({ "meetUrl": "https://zoom.us/j/123" }), "meetUrl").await;
    wrong(
        json!({ "meetUrl": "https://meet.google.com/abc-defg" }),
        "meetUrl",
    )
    .await;
    wrong(
        json!({ "meetUrl": "https://meet.google.com/ABC-defg-hij" }),
        "meetUrl",
    )
    .await;
    wrong(json!({ "consent": false }), "consent").await;
    wrong(json!({ "scheduledAt": "tomorrow" }), "scheduledAt").await;
    wrong(
        json!({ "scheduledAt": "2020-01-01T10:00:00Z" }),
        "scheduledAt",
    )
    .await;
    wrong(json!({ "use": "party" }), "use").await;
    wrong(json!({ "language": "a-very-long-language" }), "language").await;
    wrong(json!({ "about": RAVI }), "about").await;
    let (s, v) = w
        .post(
            &w.asha,
            "/me/meetings",
            json!({ "title": "No consent", "meetUrl": MEET }),
        )
        .await;
    assert_eq!(s, WRONG);
    assert!(v["fields"]["consent"].is_string());
    assert!(
        w.h.told("employee.meeting-requests.created")
            .await
            .is_empty(),
        "nothing was sent"
    );
    // Somebody HR has not added yet has no record to link the meeting to.
    w.h.send(portal_engine::testing::member_event(
        ORG,
        "new@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    let (s, v) = w
        .call(
            &sso("new@acme.com", false),
            Method::POST,
            "/me/meetings",
            Some(ask(json!({}))),
        )
        .await;
    assert_eq!(s, GONE, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_manager_sends_a_note_taker_for_a_report_and_sees_only_that() {
    let w = world_that(true).await;
    let (s, v) = w
        .post(
            &w.meera,
            "/me/meetings",
            ask(json!({ "about": RAVI, "use": "interview" })),
        )
        .await;
    assert_eq!(s, MADE, "{v}");
    let told = w.h.told("employee.meeting-requests.created").await;
    assert_eq!(told[0]["requestedBy"], MEERA);
    assert_eq!(told[0]["link"]["label"], "Ravi Kumar");
    assert_eq!(told[0]["link"]["id"], json!(w.profile(RAVI).await));
    // A report cannot send one about the manager, a colleague about anyone.
    let (s, _) = w
        .post(
            &w.asha,
            "/me/meetings",
            ask(json!({ "about": MEERA, "meetUrl": "https://meet.google.com/aaa-bbbb-ccc" })),
        )
        .await;
    assert_eq!(s, WRONG);
    w.h.drop().await;
}

#[tokio::test]
async fn the_answer_shows_whether_it_was_booked() {
    let w = world().await;
    let (_, sent) = w.post(&w.asha, "/me/meetings", ask(json!({}))).await;
    let id = sent["request"]["id"].as_str().unwrap().to_owned();
    let (_, other) = w
        .post(
            &w.asha,
            "/me/meetings",
            ask(json!({ "meetUrl": "https://meet.google.com/aaa-bbbb-ccc" })),
        )
        .await;
    let other = other["request"]["id"].as_str().unwrap().to_owned();
    let answer = |id: &str, values: Value| {
        let data = json!({ "id": id, "title": "x", "values": values });
        Envelope::new(
            "ai.meeting-requests.answered",
            "ai",
            ORG,
            "ai@events",
            0,
            data,
        )
    };
    let list = w.list(ASHA, "").await;
    assert_eq!(list["requests"][0]["status"], "sent");
    w.h.send(answer(
        &id,
        json!({ "requestId": id, "ok": true, "meetingId": "m9", "error": "" }),
    ))
    .await;
    // An answer is taken once, and one about a request nobody here made is ignored.
    w.h.send(answer(
        &id,
        json!({ "requestId": id, "ok": false, "error": "Late" }),
    ))
    .await;
    w.h.send(answer(
        "nobody",
        json!({ "requestId": "nobody", "ok": false, "error": "Late" }),
    ))
    .await;
    w.h.send(answer(&other, json!({ "ok": false, "error": "" })))
        .await;
    let list = w.list(ASHA, "").await;
    let by_id = |id: &str| {
        list["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(by_id(&id)["status"], "booked");
    assert!(
        by_id(&id)["url"]
            .as_str()
            .unwrap()
            .ends_with("/o/acme/notetaker?meeting=m9")
    );
    assert_eq!(by_id(&other)["status"], "refused");
    assert_eq!(
        by_id(&other)["error"],
        "The note taker could not be booked."
    );
    assert!(by_id(&other)["url"].is_null());
    // A refused request does not stop a new one.
    let (s, _) = w
        .post(
            &w.asha,
            "/me/meetings",
            ask(json!({ "meetUrl": "https://meet.google.com/aaa-bbbb-ccc" })),
        )
        .await;
    assert_eq!(s, MADE);
    // Only the person who asked sees the requests.
    assert_eq!(w.list(RAVI, "").await["requests"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_sees_their_meetings_the_one_about_them_and_a_manager_those_about_reports() {
    let w = world().await;
    let (asha, ravi, meera) = (
        w.profile(ASHA).await,
        w.profile(RAVI).await,
        w.profile(MEERA).await,
    );
    // Asha sent one about herself; Meera one about Ravi; Ravi one about a lead of the CRM; Meera one about herself.
    w.meeting(
        "ai.meetings.created",
        "m1",
        ASHA,
        Some((&asha, "Asha Rao")),
        json!({}),
    )
    .await;
    w.meeting(
        "ai.meetings.created",
        "m2",
        MEERA,
        Some((&ravi, "Ravi Kumar")),
        json!({ "title": "One to one" }),
    )
    .await;
    w.meeting("ai.meetings.created", "m3", RAVI, None, json!({}))
        .await;
    w.meeting(
        "ai.meetings.created",
        "m4",
        MEERA,
        Some((&meera, "Meera Iyer")),
        json!({}),
    )
    .await;
    w.meeting(
        "ai.meetings.created",
        "m5",
        "hr@acme.com",
        Some((&asha, "Asha Rao")),
        json!({ "title": "Asha's review" }),
    )
    .await;
    let mut asha_sees = w.ids(ASHA).await;
    asha_sees.sort();
    assert_eq!(asha_sees, ["m1", "m5"], "her own, and the one about her");
    assert_eq!(
        w.ids(RAVI).await,
        ["m2"],
        "the CRM's meeting is not shown, the one about Ravi is"
    );
    let mut meera_sees = w.ids(MEERA).await;
    meera_sees.sort();
    assert_eq!(
        meera_sees,
        ["m1", "m2", "m4", "m5"],
        "hers and every one about her reports; not Ravi's about a lead"
    );
    // Nobody else, not even an admin; and not another organization's.
    let boss = w.boss().await;
    assert_eq!(w.see(&boss, "/me/meetings").await["items"], json!([]));
    let (s, _) = w.call(&boss, Method::GET, "/me/meetings/m1", None).await;
    assert_eq!(s, GONE);
    let (s, _) = w.call(&w.ravi, Method::GET, "/me/meetings/m1", None).await;
    assert_eq!(s, GONE, "Ravi cannot read Asha's meeting");
    let (s, _) = w.elsewhere("/me/meetings").await;
    assert_eq!(s, OK, "in the other organization it is an empty list");
    let rows = w.list(ASHA, "").await;
    let first = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "m1")
        .unwrap()
        .clone();
    assert_eq!(
        (
            first["mine"].as_bool(),
            first["aboutMe"].as_bool(),
            first["about"].as_str()
        ),
        (Some(true), Some(true), Some("Asha Rao"))
    );
    assert!(
        first["url"]
            .as_str()
            .unwrap()
            .ends_with("/o/acme/notetaker?meeting=m1")
    );
    let theirs = w.list(MEERA, "").await;
    let one = theirs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "m2")
        .unwrap()
        .clone();
    assert_eq!(
        (one["mine"].as_bool(), one["aboutMe"].as_bool()),
        (Some(true), Some(false))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn updates_follow_the_note_taker_and_a_meeting_that_moves_away_is_forgotten() {
    let w = world().await;
    let asha = w.profile(ASHA).await;
    w.meeting(
        "ai.meetings.created",
        "m1",
        ASHA,
        Some((&asha, "Asha Rao")),
        json!({}),
    )
    .await;
    w.meeting(
        "ai.meetings.updated",
        "m1",
        ASHA,
        Some((&asha, "Asha Rao")),
        json!({ "status": "recording", "title": "Renamed" }),
    )
    .await;
    let page = w.see(&w.asha, "/me/meetings/m1").await;
    assert_eq!(
        (
            page["meeting"]["status"].as_str(),
            page["meeting"]["title"].as_str()
        ),
        (Some("recording"), Some("Renamed"))
    );
    assert!(page["notes"].is_null() && page["standup"].is_null());
    // Linked to another portal now: this portal keeps nothing.
    w.meeting("ai.meetings.updated", "m1", ASHA, None, json!({}))
        .await;
    assert!(w.ids(ASHA).await.is_empty());
    w.meeting(
        "ai.meetings.updated",
        "m1",
        ASHA,
        Some((&asha, "Asha Rao")),
        json!({}),
    )
    .await;
    assert_eq!(w.ids(ASHA).await, ["m1"]);
    w.meeting(
        "ai.meetings.deleted",
        "m1",
        ASHA,
        Some((&asha, "Asha Rao")),
        json!({}),
    )
    .await;
    assert!(w.ids(ASHA).await.is_empty());
    // An event without an id, and one of another organization, change nothing.
    w.meeting(
        "ai.meetings.created",
        "",
        ASHA,
        Some((&asha, "Asha Rao")),
        json!({}),
    )
    .await;
    assert!(w.ids(ASHA).await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn reviewed_notes_show_their_parts_and_what_is_given_to_the_person() {
    let w = world().await;
    w.meeting_with_notes("m1", ASHA, "general").await;
    let page = w.see(&w.asha, "/me/meetings/m1").await;
    let notes = &page["notes"];
    assert_eq!(notes["summary"], "We agreed the plan.");
    assert_eq!(notes["decisions"], json!(["Ship on Friday"]));
    assert_eq!(notes["followUps"], json!(["Meet again"]));
    assert_eq!(notes["blockers"], json!(["Waiting for the design"]));
    assert_eq!(notes["reviewedBy"], ASHA);
    let items = notes["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    let flags = |i: usize| {
        (
            items[i]["mine"].as_bool().unwrap(),
            items[i]["canTick"].as_bool().unwrap(),
        )
    };
    assert_eq!(
        (flags(0), flags(1), flags(2)),
        ((true, true), (false, true), (false, true)),
        "Asha sent it, so she can tick them all"
    );
    assert_eq!(page["meeting"]["openItems"], 1, "one is given to her");
    // Meera is the manager: she reads them and may tick only what is hers.
    let manager = w.see(&w.meera, "/me/meetings/m1").await;
    assert_eq!(manager["notes"]["items"][0]["canTick"], false);
    assert_eq!(manager["meeting"]["openItems"], 0);
    assert!(manager["standup"].is_null(), "it is no standup");
    // The names are told as they were said: an email, the first name, a full name.
    w.notes("m1", w.link_to(ASHA, "Asha Rao").await, json!({ "actionItems": [
        { "text": "A", "owner": "asha@acme.com" }, { "text": "B", "owner": "ASHA RAO" }, { "text": "C", "owner": "asha" }, { "text": "D", "owner": "Ravi Kumar" },
        { "text": " ", "owner": "Asha" },
    ] })).await;
    let page = w.see(&w.asha, "/me/meetings/m1").await;
    assert_eq!(page["meeting"]["openItems"], 3);
    assert_eq!(
        page["notes"]["items"].as_array().unwrap().len(),
        4,
        "a blank item is left out"
    );
    // Notes of a meeting of another portal are not ours.
    w.notes(
        "m7",
        json!({ "portal": "crm", "module": "leads", "id": "l1", "label": "A lead" }),
        json!({}),
    )
    .await;
    let (s, _) = w.call(&w.asha, Method::GET, "/me/meetings/m7", None).await;
    assert_eq!(s, GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn notes_that_arrive_before_the_meeting_make_one_and_keep_the_ticks() {
    let w = world().await;
    w.notes("m1", w.link_to(ASHA, "Asha Rao").await, json!({}))
        .await;
    assert_eq!(
        w.ids(ASHA).await,
        ["m1"],
        "the reviewer owns it until the meeting arrives"
    );
    let ticked = w
        .post(&w.asha, "/me/meetings/m1/items/0", json!({ "done": true }))
        .await;
    assert_eq!(ticked.0, OK, "{}", ticked.1);
    // The notes are written again after an edit: the tick stays, new items are open.
    w.notes(
        "m1",
        w.link_to(ASHA, "Asha Rao").await,
        json!({ "summary": "Better words" }),
    )
    .await;
    let page = w.see(&w.asha, "/me/meetings/m1").await;
    assert_eq!(page["notes"]["summary"], "Better words");
    assert_eq!(page["notes"]["items"][0]["done"], true);
    assert_eq!(page["notes"]["items"][0]["doneBy"], ASHA);
    assert_eq!(page["notes"]["items"][1]["done"], false);
    w.meeting(
        "ai.meetings.created",
        "m1",
        ASHA,
        Some((&w.profile(ASHA).await, "Asha Rao")),
        json!({ "title": "Weekly sync", "status": "completed" }),
    )
    .await;
    let page = w.see(&w.asha, "/me/meetings/m1").await;
    assert_eq!(page["meeting"]["status"], "completed");
    assert_eq!(
        page["notes"]["summary"], "Better words",
        "the meeting's update does not drop the notes"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn action_items_are_ticked_by_who_they_were_given_to_and_who_sent_the_note_taker() {
    let w = world().await;
    w.meeting_with_notes("m1", MEERA, "general").await;
    // The item is Asha's: she ticks it and takes the tick back; Ravi, who may not even see the meeting, cannot.
    let (s, v) = w
        .post(&w.asha, "/me/meetings/m1/items/0", json!({ "done": true }))
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["notes"]["items"][0]["done"], true);
    assert_eq!(v["meeting"]["openItems"], 0);
    let (s, v) = w
        .post(&w.asha, "/me/meetings/m1/items/0", json!({ "done": false }))
        .await;
    assert_eq!(
        (s, v["notes"]["items"][0]["done"].as_bool()),
        (OK, Some(false))
    );
    assert_eq!(v["notes"]["items"][0]["doneBy"], "");
    let (s, _) = w
        .post(&w.ravi, "/me/meetings/m1/items/0", json!({ "done": true }))
        .await;
    assert_eq!(s, GONE);
    // Asha cannot tick Ravi's item, but Meera, who sent the note taker, can tick any.
    let (s, _) = w
        .post(&w.asha, "/me/meetings/m1/items/1", json!({ "done": true }))
        .await;
    assert_eq!(s, NEVER);
    let (s, v) = w
        .post(&w.meera, "/me/meetings/m1/items/1", json!({ "done": true }))
        .await;
    assert_eq!(
        (s, v["notes"]["items"][1]["doneBy"].as_str()),
        (OK, Some(MEERA))
    );
    let (s, _) = w
        .post(&w.meera, "/me/meetings/m1/items/9", json!({ "done": true }))
        .await;
    assert_eq!(s, GONE);
    let (s, _) = w
        .post(&w.meera, "/me/meetings/zz/items/0", json!({ "done": true }))
        .await;
    assert_eq!(s, GONE);
    // A meeting without notes has no items.
    let asha = w.profile(ASHA).await;
    w.meeting(
        "ai.meetings.created",
        "m2",
        MEERA,
        Some((&asha, "Asha Rao")),
        json!({}),
    )
    .await;
    let (s, _) = w
        .post(&w.meera, "/me/meetings/m2/items/0", json!({ "done": true }))
        .await;
    assert_eq!(s, GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn a_standup_says_what_was_done_what_comes_next_and_what_blocks() {
    let w = world().await;
    w.meeting_with_notes("s1", ASHA, "standup").await;
    w.meeting_with_notes("g1", ASHA, "general").await;
    let list = w.list(ASHA, "?kind=standup").await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    let stand = &list["items"][0]["standup"];
    assert_eq!(
        stand["yesterday"],
        json!(["We agreed the plan."]),
        "the summary stands in until work is named"
    );
    assert_eq!(
        stand["today"],
        json!(["Write the notes"]),
        "what is given to her"
    );
    assert_eq!(stand["blockers"], json!(["Waiting for the design"]));
    // The notes name what was done: that is yesterday.
    let link = w.link_to(ASHA, "Asha Rao").await;
    w.notes(
        "s1",
        link.clone(),
        json!({ "completedWork": ["Fixed the login", " "] }),
    )
    .await;
    let stand = w.see(&w.asha, "/me/meetings/s1").await["standup"].clone();
    assert_eq!(stand["yesterday"], json!(["Fixed the login"]));
    // Items that are ticked count as done when no work is named; as the manager of Asha, Meera reads them.
    w.notes("s1", link, json!({ "actionItems": [{ "text": "Deploy", "owner": "Meera", "done": true }, { "text": "Test", "owner": "Meera" }] })).await;
    let stand = w.see(&w.meera, "/me/meetings/s1").await["standup"].clone();
    assert_eq!(stand["yesterday"], json!(["Deploy"]));
    assert_eq!(stand["today"], json!(["Test"]));
    // An empty standup note has nothing to say.
    w.notes(
        "s1",
        w.link_to(ASHA, "Asha Rao").await,
        json!({ "summary": "", "actionItems": [], "blockers": [] }),
    )
    .await;
    let stand = w.see(&w.asha, "/me/meetings/s1").await["standup"].clone();
    assert_eq!(
        (stand["yesterday"].clone(), stand["today"].clone()),
        (json!([]), json!([]))
    );
    assert_eq!(
        w.list(ASHA, "?kind=").await["items"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "an empty kind means all"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_apps_tools_follow_the_same_rules() {
    let w = world_that(true).await;
    w.ai_for_everyone().await;
    w.meeting_with_notes("m1", ASHA, "standup").await;
    let mut asha = w.h.mcp_as(ORG, ASHA, true).await;
    let mut ravi = w.h.mcp_as(ORG, RAVI, true).await;
    let why = "She asked me to";
    let mine = asha.call("list_my_meetings", json!({})).await.unwrap();
    assert_eq!(mine["items"][0]["id"], "m1");
    assert_eq!(
        ravi.call("list_my_meetings", json!({})).await.unwrap()["items"],
        json!([])
    );
    let stands = asha.call("list_my_standups", json!({})).await.unwrap();
    assert_eq!(
        stands["items"][0]["standup"]["blockers"],
        json!(["Waiting for the design"])
    );
    assert!(
        ravi.call("get_my_meeting", json!({ "id": "m1" }))
            .await
            .is_err(),
        "not his"
    );
    let page = asha
        .call("get_my_meeting", json!({ "id": "m1" }))
        .await
        .unwrap();
    assert_eq!(page["notes"]["items"][0]["text"], "Write the notes");
    let tick = json!({ "id": "m1", "index": 0, "done": true, "reason": why });
    let done = asha.call("tick_meeting_action", tick).await.unwrap();
    assert_eq!(done["notes"]["items"][0]["done"], true);
    let send = json!({ "title": "Planning", "meetUrl": MEET, "consent": true, "use": "standup", "reason": why });
    assert!(
        asha.call("send_note_taker", send.clone()).await.is_err(),
        "it asks first"
    );
    let mut sure = send;
    sure["confirm"] = json!(true);
    let sent = asha.call("send_note_taker", sure.clone()).await.unwrap();
    assert_eq!(sent["status"], "sent");
    assert!(
        asha.call("send_note_taker", sure.clone()).await.is_err(),
        "twice is refused"
    );
    sure["consent"] = json!(false);
    sure["meetUrl"] = json!("https://meet.google.com/aaa-bbbb-ccc");
    assert!(
        asha.call("send_note_taker", sure).await.is_err(),
        "no consent, no note taker"
    );
    assert_eq!(w.h.told("employee.meeting-requests.created").await.len(), 1);
    let sent = asha.call("list_my_meetings", json!({})).await.unwrap();
    assert_eq!(sent["requests"][0]["title"], "Planning");
    w.h.drop().await;
}
