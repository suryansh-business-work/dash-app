//! The Meetings tab and the Note Taker page end to end against MongoDB (`TEST_MONGODB_URI`): asking for a note
//! taker, the answer, the AI portal's events about meetings and their reviewed notes, keeping what was said on the
//! lead, and the MCP tools. The AI portal itself is played by events the tests deliver.

use super::meetings::{ASKED, COPIES, REQUEST};
use super::tab_tests::{Lead, ORG, World, world};
use crate::store;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::sso;
use serde_json::{Value, json};

/// What the AI portal says of a meeting about `lead`.
fn meeting(lead: &str, label: &str, title: &str, status: &str, at: &str) -> Value {
    json!({
        "title": title, "status": status, "scheduledAt": at, "use": "sales", "owner": "sam@acme.com", "notesStatus": "none",
        "linkedPortal": "crm", "linkedModule": "leads", "linkedId": lead, "linkedLabel": label,
    })
}

/// What it says when a person reviewed the notes.
fn reviewed(lead: &str, summary: &str) -> Value {
    json!({
        "meetingAt": "2026-12-30T10:00:00Z", "reviewedBy": "sam@acme.com",
        "link": { "portal": "crm", "module": "leads", "id": lead, "label": "Blue Cafe" },
        "summary": summary, "decisions": ["Start with 40 lunches"], "followUps": ["Send the menu"], "blockers": [],
        "actionItems": [
            { "text": "Send the menu", "owner": "Sam", "due": "2026-12-31" },
            { "text": "Call the supplier", "owner": "Ravi", "due": "Monday" },
        ],
    })
}

impl World {
    async fn asked(&self, lead: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/leads/{lead}/meetings");
        self.call(&self.member, Method::POST, &path, Some(body))
            .await
    }

    async fn meetings(&self, lead: &str) -> Value {
        let path = format!("/leads/{lead}/meetings");
        self.ok(&self.member, Method::GET, &path, None).await
    }
}

const MEET: &str = "https://meet.google.com/abc-defg-hij";

#[tokio::test]
async fn a_note_taker_is_asked_for_and_the_answer_shows() {
    let w = world(true).await;
    let lead = w.lead(json!({})).await;
    let wrong = [
        (
            json!({ "meetUrl": "https://zoom.us/j/1", "consent": true }),
            "meetUrl",
        ),
        (json!({ "meetUrl": MEET, "consent": false }), "consent"),
        (
            json!({ "meetUrl": MEET, "consent": true, "use": "party" }),
            "use",
        ),
        (
            json!({ "meetUrl": MEET, "consent": true, "language": "xx" }),
            "language",
        ),
        (
            json!({ "meetUrl": MEET, "consent": true, "scheduledAt": "soon" }),
            "scheduledAt",
        ),
        (
            json!({ "meetUrl": MEET, "consent": true, "title": "t".repeat(201) }),
            "title",
        ),
    ];
    for (body, field) in wrong {
        let (s, e) = w.asked(&lead, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {e}");
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    assert!(w.h.told(REQUEST).await.is_empty());

    let ask = json!({ "meetUrl": format!("{MEET}?authuser=1"), "consent": true, "scheduledAt": "2026-12-30T15:30:00+05:30", "language": "en" });
    let (s, item) = w.asked(&lead, ask.clone()).await;
    assert_eq!(s, StatusCode::OK, "{item}");
    assert_eq!(
        (
            &item["kind"],
            &item["status"],
            &item["title"],
            &item["lead"]["name"],
            &item["askedBy"]
        ),
        (
            &json!("request"),
            &json!("waiting"),
            &json!("Call with Blue Cafe"),
            &json!("Blue Cafe"),
            &json!("sam@acme.com")
        )
    );
    let told = w.h.told(REQUEST).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0],
        json!({
            "title": "Call with Blue Cafe", "meetUrl": MEET, "scheduledAt": "2026-12-30T10:00:00Z", "use": "sales",
            "consent": true, "requestedBy": "sam@acme.com", "language": "en",
            "link": { "portal": "crm", "module": "leads", "id": lead, "label": "Blue Cafe" },
        })
    );
    // The same meeting again, while the first has no answer, is one request.
    let (s, e) = w.asked(&lead, ask).await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    let waiting = w.meetings(&lead).await;
    assert_eq!(waiting["items"].as_array().unwrap().len(), 1);
    let view = w
        .ok(&w.member, Method::GET, &format!("/leads/{lead}/view"), None)
        .await;
    assert_eq!(view["counts"]["meetings"], 1);
    assert_eq!(waiting["counts"]["upcoming"], 1);

    // The AI portal accepts: the meeting shows at once, in place of the request.
    let request = item["id"].as_str().unwrap();
    let answer = json!({ "requestId": request, "ok": true, "meetingId": "m1", "error": "", "link": { "portal": "crm", "id": lead } });
    w.hear("ai.meeting-requests.answered", request, answer)
        .await;
    let shown = w.meetings(&lead).await;
    let items = shown["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{shown}");
    assert_eq!(
        (
            &items[0]["kind"],
            &items[0]["id"],
            &items[0]["status"],
            &items[0]["askedBy"],
            &items[0]["bucket"]
        ),
        (
            &json!("meeting"),
            &json!("m1"),
            &json!("scheduled"),
            &json!("sam@acme.com"),
            &json!("upcoming")
        )
    );
    assert!(
        items[0]["url"]
            .as_str()
            .unwrap()
            .ends_with("/o/acme/notetaker?meeting=m1")
    );
    // An answer heard again, or about a request nobody made, changes nothing.
    let again = json!({ "requestId": request, "ok": false, "error": "No", "meetingId": "" });
    w.hear("ai.meeting-requests.answered", request, again).await;
    w.hear(
        "ai.meeting-requests.answered",
        "nobody",
        json!({ "requestId": "nobody", "ok": true, "meetingId": "m9" }),
    )
    .await;
    w.hear("ai.meeting-requests.answered", "x", json!({})).await;
    assert_eq!(
        w.meetings(&lead).await["items"].as_array().unwrap().len(),
        1
    );

    // A refusal shows its reason; with none, a plain one. Dismissing takes it off.
    let other = "https://meet.google.com/xyz-abcd-efg";
    let (_, one) = w
        .asked(
            &lead,
            json!({ "meetUrl": other, "consent": true, "title": "Second" }),
        )
        .await;
    let id = one["id"].as_str().unwrap().to_owned();
    let (s, e) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/meeting-requests/{id}"),
            None,
        )
        .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "a request still waiting stays: {e}"
    );
    let no = json!({ "requestId": id, "ok": false, "error": "The note taker is switched off for this organization." });
    w.hear("ai.meeting-requests.answered", &id, no).await;
    let failed = w.meetings(&lead).await;
    let refused = failed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(
        (&refused["status"], &refused["bucket"], &refused["error"]),
        (
            &json!("failed"),
            &json!("failed"),
            &json!("The note taker is switched off for this organization.")
        )
    );
    w.ok(
        &w.member,
        Method::DELETE,
        &format!("/meeting-requests/{id}"),
        None,
    )
    .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/meeting-requests/{id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, three) = w
        .asked(&lead, json!({ "meetUrl": other, "consent": true }))
        .await;
    let third = three["id"].as_str().unwrap().to_owned();
    w.hear(
        "ai.meeting-requests.answered",
        &third,
        json!({ "requestId": third, "ok": false }),
    )
    .await;
    let plain = w.meetings(&lead).await;
    let text = plain["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == third.as_str())
        .unwrap()["error"]
        .clone();
    assert_eq!(text, "The note taker could not take this meeting.");

    // One request nobody answered for ten minutes can be dismissed.
    let (_, four) = w
        .asked(
            &lead,
            json!({ "meetUrl": "https://meet.google.com/aaa-bbbb-ccc", "consent": true }),
        )
        .await;
    let fourth = four["id"].as_str().unwrap().to_owned();
    let old = DateTime::from_millis(DateTime::now().timestamp_millis() - 20 * 60_000);
    let key = doc! { "_id": format!("{ORG}:{fourth}") };
    store::coll(&w.h.records.db, ASKED)
        .update_one(key, doc! { "$set": { "at": old } })
        .await
        .unwrap();
    let stale = w.meetings(&lead).await;
    assert_eq!(
        stale["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == fourth.as_str())
            .unwrap()["stale"],
        true
    );
    w.ok(
        &w.member,
        Method::DELETE,
        &format!("/meeting-requests/{fourth}"),
        None,
    )
    .await;

    // Nobody outside the organization, and no other lead, is served.
    let stranger = sso("olga@other.com", false);
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/crm/leads/{lead}/meetings"),
            None,
            Some(&stranger),
        )
        .await;
    assert_ne!(s, StatusCode::OK);
    let (s, _) = w
        .asked("nobody", json!({ "meetUrl": MEET, "consent": true }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_meetings_of_a_lead_follow_the_ai_portals_events() {
    let w = world(true).await;
    let lead = w.lead(json!({})).await;
    let at = "2026-12-30T10:00:00Z";
    w.hear(
        "ai.meetings.created",
        "m1",
        meeting(&lead, "Blue Cafe", "Kickoff", "scheduled", at),
    )
    .await;
    // The contract's own shape: a `link` object.
    let mut by_link = meeting(&lead, "Blue Cafe", "Review", "queued", at);
    by_link["link"] =
        json!({ "portal": "crm", "module": "leads", "id": lead, "label": "Blue Cafe" });
    for k in ["linkedPortal", "linkedModule", "linkedId", "linkedLabel"] {
        by_link.as_object_mut().unwrap().remove(k);
    }
    w.hear("ai.meetings.created", "m2", by_link).await;
    // About another portal's record, a lead that is not here, or another organization: not kept.
    let mut hr = meeting(&lead, "Blue Cafe", "Interview", "scheduled", at);
    hr["linkedPortal"] = json!("hr");
    w.hear("ai.meetings.created", "m3", hr).await;
    w.hear(
        "ai.meetings.created",
        "m4",
        meeting("ghost", "Ghost", "Ghost", "scheduled", at),
    )
    .await;
    let data =
        json!({ "id": "m5", "values": meeting(&lead, "Blue Cafe", "Elsewhere", "scheduled", at) });
    w.h.send(Envelope::new(
        "ai.meetings.created",
        "ai",
        "other",
        "x",
        0,
        data,
    ))
    .await;
    w.hear(
        "ai.meetings.created",
        "",
        meeting(&lead, "Blue Cafe", "No id", "scheduled", at),
    )
    .await;
    w.hear("ai.meetings.created", "m6", json!("text")).await;
    let shown = w.meetings(&lead).await;
    let ids: Vec<&str> = shown["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{shown}");
    assert!(ids.contains(&"m1") && ids.contains(&"m2"));

    // Its status moves, with the reason when it fails; an older event that comes late changes nothing.
    let mut failing = meeting(&lead, "Blue Cafe", "Kickoff", "failed", at);
    failing["failureReason"] = json!("The host did not let the note taker in.");
    w.hear("ai.meetings.updated", "m1", failing).await;
    let mut old = Envelope::new(
        "ai.meetings.updated",
        "ai",
        ORG,
        "x",
        0,
        json!({ "id": "m1", "values": meeting(&lead, "Blue Cafe", "Kickoff", "recording", at) }),
    );
    old.occurred_at = "2020-01-01T00:00:00.000Z".into();
    w.h.send(old).await;
    let m1 = w.ok(&w.member, Method::GET, "/meetings/m1", None).await;
    assert_eq!(
        (&m1["status"], &m1["bucket"], &m1["error"], &m1["notes"]),
        (
            &json!("failed"),
            &json!("failed"),
            &json!("The host did not let the note taker in."),
            &Value::Null
        )
    );
    // A meeting that is no longer about this lead, or is deleted, goes.
    let mut moved = meeting(&lead, "Blue Cafe", "Review", "queued", at);
    moved["linkedPortal"] = json!("hr");
    w.hear("ai.meetings.updated", "m2", moved).await;
    w.hear("ai.meetings.deleted", "m1", json!({})).await;
    w.h.send(Envelope::new(
        "ai.meetings.deleted",
        "ai",
        ORG,
        "x",
        0,
        json!({}),
    ))
    .await;
    assert_eq!(
        w.meetings(&lead).await["items"].as_array().unwrap().len(),
        0
    );
    let (s, _) = w.call(&w.member, Method::GET, "/meetings/m1", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A lead that is deleted takes its meetings along.
    w.hear(
        "ai.meetings.created",
        "m7",
        meeting(&lead, "Blue Cafe", "Again", "scheduled", at),
    )
    .await;
    super::service::delete(&w.h.records, ORG, &lead, None, "sam@acme.com")
        .await
        .unwrap();
    let left = store::coll(&w.h.records.db, COPIES)
        .count_documents(doc! { "org": ORG })
        .await
        .unwrap();
    assert_eq!(left, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn reviewed_notes_are_kept_on_the_lead_by_choice_and_once() {
    let w = world(true).await;
    let lead = w.lead(json!({})).await;
    let stage = |v: &Value| v["lead"]["values"]["pipelineStage"].clone();
    let before = stage(
        &w.ok(&w.member, Method::GET, &format!("/leads/{lead}/view"), None)
            .await,
    );
    let keep = format!("/leads/{lead}/meetings/m1/keep");
    w.hear(
        "ai.meetings.created",
        "m1",
        meeting(
            &lead,
            "Blue Cafe",
            "Kickoff",
            "completed",
            "2026-12-30T10:00:00Z",
        ),
    )
    .await;
    // Nothing can be kept before a person reviewed the notes in the Note Taker.
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &keep,
            Some(json!({ "note": true })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    let pending = w.meetings(&lead).await;
    assert_eq!(pending["counts"]["toReview"], 1);
    assert_eq!(pending["items"][0]["hasNotes"], false);

    w.hear_titled(
        "ai.meeting-notes.created",
        "m1",
        "Kickoff",
        reviewed(&lead, "We will start with lunches."),
    )
    .await;
    let shown = w.meetings(&lead).await;
    let item = &shown["items"][0];
    assert_eq!(
        (&item["reviewed"], &item["hasNotes"], &item["reviewedBy"]),
        (&json!(true), &json!(true), &json!("sam@acme.com"))
    );
    assert_eq!(
        item["notes"]["actionItems"][1],
        json!({ "text": "Call the supplier", "owner": "Ravi", "due": "Monday" })
    );
    assert_eq!(shown["counts"]["toReview"], 0);

    // The rules: something to keep, only action items of these notes, a date for each task.
    for (body, why) in [
        (json!({}), "nothing picked"),
        (
            json!({ "tasks": [{ "text": "Take over the world" }] }),
            "not an action item",
        ),
        (
            json!({ "tasks": [{ "text": "Call the supplier" }] }),
            "no date in the notes",
        ),
        (
            json!({ "tasks": [{ "text": "Send the menu", "dueAt": "never" }] }),
            "a bad date",
        ),
        (
            json!({ "tasks": [{ "text": "Send the menu", "dueAt": "2026-12-31", "assignedTo": "who@else.com" }] }),
            "not in the team",
        ),
    ] {
        let (s, e) = w.call(&w.member, Method::POST, &keep, Some(body)).await;
        assert!(
            s == StatusCode::UNPROCESSABLE_ENTITY || s == StatusCode::BAD_REQUEST,
            "{why}: {s} {e}"
        );
    }
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{lead}/meetings/zz/keep"),
            Some(json!({ "note": true })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let pick = json!({ "note": true, "tasks": [
        { "text": " send the  MENU ", "assignedTo": "sam@acme.com" }, { "text": "Call the supplier", "dueAt": "2027-01-04" },
    ] });
    let done = w
        .ok(&w.member, Method::POST, &keep, Some(pick.clone()))
        .await;
    assert!(done["note"]["id"].is_string(), "{done}");
    assert_eq!(done["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(
        (
            &done["meeting"]["kept"]["note"],
            done["meeting"]["kept"]["tasks"].as_array().unwrap().len()
        ),
        (&json!(true), 2)
    );
    let logs = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{lead}/notes"),
            None,
        )
        .await;
    let log = &logs["logs"][0];
    assert_eq!(log["summary"], "Meeting notes: Kickoff");
    let text = log["bodyText"].as_str().unwrap();
    assert!(
        text.contains("We will start with lunches.")
            && text.contains("Start with 40 lunches")
            && text.contains("Send the menu"),
        "{text}"
    );
    let tasks = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/reminders?lead={lead}"),
            None,
        )
        .await;
    let titles: Vec<&str> = tasks["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles.len(), 2, "{tasks}");
    assert!(titles.contains(&"Send the menu") && titles.contains(&"Call the supplier"));
    // The lead's stage is never moved by keeping notes.
    assert_eq!(
        stage(
            &w.ok(&w.member, Method::GET, &format!("/leads/{lead}/view"), None)
                .await
        ),
        before
    );

    // Keeping the same again does nothing twice.
    let (s, e) = w.call(&w.member, Method::POST, &keep, Some(pick)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    assert_eq!(
        w.ok(
            &w.member,
            Method::GET,
            &format!("/leads/{lead}/notes"),
            None
        )
        .await["logs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // The same notes heard again are not new; notes reviewed again with changes may be kept once more.
    w.hear_titled(
        "ai.meeting-notes.created",
        "m1",
        "Kickoff",
        reviewed(&lead, "We will start with lunches."),
    )
    .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &keep,
            Some(json!({ "note": true })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.hear_titled(
        "ai.meeting-notes.updated",
        "m1",
        "Kickoff",
        reviewed(&lead, "We will start with lunches and dinners."),
    )
    .await;
    let again = w
        .ok(
            &w.member,
            Method::POST,
            &keep,
            Some(json!({ "note": true })),
        )
        .await;
    assert!(again["note"]["id"].is_string());
    assert_eq!(
        w.ok(
            &w.member,
            Method::GET,
            &format!("/leads/{lead}/notes"),
            None
        )
        .await["logs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_note_taker_page_lists_every_meeting_of_every_lead() {
    let w = world(true).await;
    let blue = w.lead(json!({})).await;
    let red = w.lead(json!({ "name": "Red Studio", "contacts": [{ "name": "Ravi", "role": "", "phone": "+91 98765 43299", "whatsapp": "", "email": "ravi@red.in" }] })).await;
    let at = |d: u32| format!("2026-12-{d:02}T10:00:00Z");
    w.hear(
        "ai.meetings.created",
        "a",
        meeting(&blue, "Blue Cafe", "Kickoff", "scheduled", &at(30)),
    )
    .await;
    w.hear(
        "ai.meetings.created",
        "b",
        meeting(&blue, "Blue Cafe", "Pricing", "scheduled", &at(28)),
    )
    .await;
    w.hear(
        "ai.meetings.created",
        "c",
        meeting(&red, "Red Studio", "Demo", "recording", &at(24)),
    )
    .await;
    w.hear(
        "ai.meetings.created",
        "d",
        meeting(&red, "Red Studio", "Review", "completed", &at(20)),
    )
    .await;
    w.hear(
        "ai.meetings.created",
        "e",
        meeting(&blue, "Blue Cafe", "Intro", "completed", &at(21)),
    )
    .await;
    w.hear(
        "ai.meetings.created",
        "f",
        meeting(&red, "Red Studio", "Lost", "cancelled", &at(22)),
    )
    .await;
    let mut other = meeting(&red, "Red Studio", "Ravi's call", "scheduled", &at(29));
    other["owner"] = json!("ravi@acme.com");
    w.hear("ai.meetings.created", "g", other).await;
    w.hear("ai.meeting-notes.created", "d", reviewed(&red, "Good."))
        .await;
    let crew = &w;
    let list = |q: &str| {
        let path = format!("/meetings{q}");
        async move { crew.ok(&crew.member, Method::GET, &path, None).await }
    };
    let ids = |v: &Value| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };

    let tab = list("").await;
    assert_eq!(
        tab["counts"],
        json!({ "upcoming": 3, "live": 1, "completed": 2, "failed": 1 })
    );
    // What is to come goes soonest first; the rest, latest first.
    assert_eq!(ids(&tab), ["b", "g", "a"]);
    assert_eq!(ids(&list("?bucket=completed").await), ["e", "d"]);
    assert_eq!(ids(&list("?bucket=live").await), ["c"]);
    assert_eq!(ids(&list("?bucket=failed").await), ["f"]);
    assert_eq!(ids(&list("?bucket=nonsense").await), ["b", "g", "a"]);
    assert_eq!(
        ids(&list(&format!("?bucket=completed&lead={red}")).await),
        ["d"]
    );
    assert_eq!(ids(&list("?q=ravi").await), ["g"]);
    assert_eq!(ids(&list("?q=blue").await), ["b", "a"]);
    assert_eq!(ids(&list("?mine=true").await), ["b", "a"]);
    assert_eq!(ids(&list("?bucket=completed&notes=reviewed").await), ["d"]);
    assert_eq!(ids(&list("?bucket=completed&notes=pending").await), ["e"]);
    let paged = list("?pageSize=10&page=2").await;
    assert_eq!(
        (
            paged["total"].clone(),
            paged["page"].clone(),
            paged["pageSize"].clone(),
            ids(&paged).len()
        ),
        (json!(3), json!(2), json!(10), 0)
    );
    assert_eq!(list("?pageSize=7").await["pageSize"], 25);
    let (s, _) = w
        .call(&w.member, Method::GET, "/meetings?lead=ghost", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_note_taker_is_reached_by_mcp_tools() {
    let w = world(true).await;
    let lead = w.lead(json!({})).await;
    let mut mcp = w.h.mcp().await;
    let ask = json!({ "org": ORG, "reason": "The user asked", "lead": lead, "meetUrl": MEET, "consent": true, "use": "support" });
    let err = mcp
        .call("crm_send_note_taker", ask.clone())
        .await
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let mut yes = ask;
    yes["confirm"] = json!(true);
    let sent = mcp.call("crm_send_note_taker", yes).await.unwrap();
    assert_eq!(sent["status"], "waiting");
    assert_eq!(w.h.told(REQUEST).await[0]["use"], "support");

    w.hear(
        "ai.meetings.created",
        "m1",
        meeting(
            &lead,
            "Blue Cafe",
            "Kickoff",
            "completed",
            "2026-12-30T10:00:00Z",
        ),
    )
    .await;
    w.hear(
        "ai.meeting-notes.created",
        "m1",
        reviewed(&lead, "Summary."),
    )
    .await;
    let read = mcp
        .call("crm_lead_meetings", json!({ "org": ORG, "id": lead }))
        .await
        .unwrap();
    assert_eq!(read["items"].as_array().unwrap().len(), 2);
    let all = mcp
        .call(
            "crm_list_meetings",
            json!({ "org": ORG, "bucket": "completed" }),
        )
        .await
        .unwrap();
    assert_eq!(all["total"], 1);
    let notes = mcp
        .call("crm_get_meeting_notes", json!({ "org": ORG, "id": "m1" }))
        .await
        .unwrap();
    assert_eq!(notes["notes"]["summary"], "Summary.");
    let keep = json!({ "org": ORG, "reason": "The user chose", "lead": lead, "meeting": "m1", "note": true, "tasks": [{ "text": "Send the menu" }] });
    let kept = mcp.call("crm_keep_meeting_notes", keep).await.unwrap();
    assert_eq!(
        (
            kept["note"]["id"].is_string(),
            kept["tasks"].as_array().unwrap().len()
        ),
        (true, 1)
    );
    let request = sent["id"].as_str().unwrap();
    let err = mcp
        .call(
            "crm_dismiss_note_taker_request",
            json!({ "org": ORG, "reason": "Tidy", "id": request }),
        )
        .await
        .unwrap_err();
    assert!(err.contains("waiting"), "{err}");
    w.hear(
        "ai.meeting-requests.answered",
        request,
        json!({ "requestId": request, "ok": false, "error": "Off" }),
    )
    .await;
    let gone = mcp
        .call(
            "crm_dismiss_note_taker_request",
            json!({ "org": ORG, "reason": "Tidy", "id": request }),
        )
        .await
        .unwrap();
    assert_eq!(gone["ok"], true);
    w.h.drop().await;
}
