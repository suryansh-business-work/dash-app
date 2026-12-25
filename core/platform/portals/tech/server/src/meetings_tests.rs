//! The team's meetings with the note taker end to end (see `tests.rs`). What the AI portal says arrives as its
//! events, with the shapes of the meeting contract.

use crate::Tech;
use crate::people_tests::{plus, why};
use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::sso;
use serde_json::{Value, json};

const GET: Method = Method::GET;
const POST: Method = Method::POST;
const MADE: StatusCode = StatusCode::CREATED;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const CLASH: StatusCode = StatusCode::CONFLICT;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const MEET: &str = "https://meet.google.com/abc-defg-hij";

impl World {
    async fn about(&self, module: &str, values: Value) -> Value {
        let id = self.seed(module, values).await;
        json!({ "module": module, "id": id })
    }

    /// What the Note Taker says of a meeting about `module`/`id` of Tech.
    async fn said(&self, kind: &str, id: &str, about: (&str, &str, &str), extra: Value) {
        let (module, record, label) = about;
        let values = plus(
            json!({
                "title": "Post-mortem", "status": "scheduled", "scheduledAt": "2999-01-01T10:00:00Z", "use": "general", "owner": "dev@acme.com",
                "linkedPortal": "tech", "linkedModule": module, "linkedId": record, "linkedLabel": label,
            }),
            &extra,
        );
        let data = json!({ "id": id, "title": values["title"], "changed": [], "source": null, "values": values });
        self.h
            .send(Envelope::new(kind, "ai", ORG, "dev@acme.com", 0, data))
            .await;
    }

    async fn reviewed(&self, id: &str, link: Value, extra: Value) {
        let values = plus(
            json!({
                "meetingAt": "2999-01-01T10:00:00Z", "reviewedBy": "dev@acme.com", "link": link, "summary": "The cache filled up.",
                "decisions": ["Add an alert"],
                "actionItems": [
                    { "text": "Add the alert", "owner": "Dev", "due": "Friday", "done": false },
                    { "text": "Write the timeline", "owner": "", "due": "", "done": false },
                ],
                "followUps": ["Review in a week"], "blockers": [],
            }),
            &extra,
        );
        let data = json!({ "id": id, "title": "Post-mortem", "values": values, "changed": [], "source": null });
        self.h
            .send(Envelope::new(
                "ai.meeting-notes.created",
                "ai",
                ORG,
                "dev@acme.com",
                0,
                data,
            ))
            .await;
    }

    async fn meetings(&self, query: &str) -> Value {
        let (s, v) = self
            .call(&self.dev, GET, &format!("/meetings{query}"), None)
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn request(&self, who: &str, over: Value) -> (StatusCode, Value) {
        let body = plus(
            json!({ "title": "Post-mortem", "meetUrl": MEET, "consent": true }),
            &over,
        );
        self.call(who, POST, "/meetings", Some(body)).await
    }
}

fn link(module: &str, id: &str, label: &str) -> Value {
    json!({ "portal": "tech", "module": module, "id": id, "label": label })
}

#[tokio::test]
async fn a_note_taker_is_asked_for_about_an_incident_with_the_contracts_event() {
    let w = world_with(Tech::default(), true).await;
    let incident = w
        .about(
            "incidents",
            json!({ "title": "Checkout down", "severity": "sev2", "status": "investigating" }),
        )
        .await;
    let (s, sent) = w.request(&w.dev, json!({ "about": incident, "use": "interview", "language": "en", "scheduledAt": "2999-01-01T09:30:00+05:30", "meetUrl": format!("{MEET}?authuser=2") })).await;
    assert_eq!(s, MADE, "{sent}");
    assert_eq!(
        (
            sent["request"]["state"].as_str(),
            sent["request"]["label"].as_str()
        ),
        (Some("sent"), Some("Checkout down"))
    );
    let told = w.h.told("tech.meeting-requests.created").await;
    let v = &told[0];
    assert_eq!(
        (
            v["title"].as_str(),
            v["meetUrl"].as_str(),
            v["use"].as_str()
        ),
        (Some("Post-mortem"), Some(MEET), Some("interview"))
    );
    assert_eq!(
        (
            v["scheduledAt"].as_str(),
            v["language"].as_str(),
            v["consent"].as_bool()
        ),
        (Some("2999-01-01T04:00:00Z"), Some("en"), Some(true))
    );
    assert_eq!(v["requestedBy"], "dev@acme.com");
    assert_eq!(
        v["link"],
        link(
            "incidents",
            incident["id"].as_str().unwrap(),
            "Checkout down"
        )
    );
    // The same meeting twice is refused; without a time, a language or a record it is a team meeting.
    let (s, _) = w
        .request(&w.owner, json!({ "scheduledAt": "2999-01-01T04:00:00Z" }))
        .await;
    assert_eq!(s, CLASH);
    let (s, _) = w
        .request(
            &w.owner,
            json!({ "meetUrl": "https://meet.google.com/aaa-bbbb-ccc" }),
        )
        .await;
    assert_eq!(s, MADE);
    let team = &w.h.told("tech.meeting-requests.created").await[1];
    assert_eq!(
        (team["scheduledAt"].clone(), team["language"].clone()),
        (Value::Null, Value::Null)
    );
    assert_eq!(team["link"]["module"], "meetings");
    assert_eq!(team["link"]["label"], "Post-mortem");
    assert_eq!(
        team["link"]["id"],
        w.meetings("").await["requests"][0]["id"]
    );
    // About a release and an issue too.
    let release = w
        .about(
            "releases",
            json!({ "release": "1.4.0", "status": "planned", "environment": "production" }),
        )
        .await;
    let issue = w
        .about(
            "issues",
            json!({ "title": "Slow search", "type": "bug", "priority": "high", "status": "to-do" }),
        )
        .await;
    for (i, about) in [release, issue].into_iter().enumerate() {
        let url = [
            "https://meet.google.com/ccc-dddd-eee",
            "https://meet.google.com/fff-gggg-hhh",
        ][i];
        let (s, v) = w
            .request(&w.dev, json!({ "about": about, "meetUrl": url }))
            .await;
        assert_eq!(s, MADE, "{v}");
    }
    let labels: Vec<String> =
        w.h.told("tech.meeting-requests.created")
            .await
            .iter()
            .map(|v| v["link"]["label"].as_str().unwrap().to_owned())
            .collect();
    assert_eq!(&labels[2..], ["1.4.0", "Slow search"]);
    w.h.drop().await;
}

#[tokio::test]
async fn a_request_is_checked_before_it_is_sent() {
    let w = world_with(Tech::default(), true).await;
    let wrong = |over: Value, field: &'static str| {
        let w = &w;
        async move {
            let (s, v) = w.request(&w.dev, over).await;
            assert_eq!(s, WRONG, "{v}");
            assert!(v["fields"][field].is_string(), "{field}: {v}");
        }
    };
    wrong(json!({ "title": " " }), "title").await;
    wrong(json!({ "title": "x".repeat(121) }), "title").await;
    wrong(json!({ "meetUrl": "https://zoom.us/j/1" }), "meetUrl").await;
    wrong(
        json!({ "meetUrl": "https://meet.google.com/abc-def-hij" }),
        "meetUrl",
    )
    .await;
    wrong(
        json!({ "meetUrl": "https://meet.google.com/abc-defg-hij-k" }),
        "meetUrl",
    )
    .await;
    wrong(
        json!({ "meetUrl": "https://meet.google.com/ABC-defg-hij" }),
        "meetUrl",
    )
    .await;
    wrong(json!({ "consent": false }), "consent").await;
    wrong(json!({ "scheduledAt": "soon" }), "scheduledAt").await;
    wrong(
        json!({ "scheduledAt": "2020-01-01T10:00:00Z" }),
        "scheduledAt",
    )
    .await;
    wrong(json!({ "use": "party" }), "use").await;
    wrong(json!({ "language": "a-very-long-language" }), "language").await;
    wrong(
        json!({ "about": { "module": "domains", "id": "x" } }),
        "about",
    )
    .await;
    wrong(
        json!({ "about": { "module": "incidents", "id": "nothing" } }),
        "about",
    )
    .await;
    let (s, v) = w
        .call(
            &w.dev,
            POST,
            "/meetings",
            Some(json!({ "title": "No consent", "meetUrl": MEET })),
        )
        .await;
    assert_eq!(s, WRONG);
    assert!(v["fields"]["consent"].is_string());
    assert!(w.h.told("tech.meeting-requests.created").await.is_empty());
    // Only members of the portal.
    let stranger = sso("x@other.com", false);
    let (s, _) = w.request(&stranger, json!({})).await;
    assert!(s == StatusCode::FORBIDDEN || s == GONE, "{s}");
    let (s, _) = w.call(&stranger, GET, "/meetings", None).await;
    assert!(s == StatusCode::FORBIDDEN || s == GONE, "{s}");
    w.h.drop().await;
}

#[tokio::test]
async fn the_answer_shows_whether_it_was_booked() {
    let w = world_with(Tech::default(), false).await;
    let ask = |over: Value| w.request(&w.dev, over);
    let first = ask(json!({})).await.1["request"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = ask(json!({ "meetUrl": "https://meet.google.com/aaa-bbbb-ccc" }))
        .await
        .1["request"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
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
    w.h.send(answer(
        &first,
        json!({ "requestId": first, "ok": true, "meetingId": "m9", "error": "" }),
    ))
    .await;
    // An answer counts once, and one about a request nobody made here changes nothing.
    w.h.send(answer(
        &first,
        json!({ "requestId": first, "ok": false, "error": "Late" }),
    ))
    .await;
    w.h.send(answer(
        "nobody",
        json!({ "requestId": "nobody", "ok": false, "error": "Late" }),
    ))
    .await;
    w.h.send(answer(&second, json!({ "ok": false }))).await;
    let list = w.meetings("").await;
    let by = |id: &str| {
        list["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(by(&first)["state"], "booked");
    assert!(
        by(&first)["url"]
            .as_str()
            .unwrap()
            .ends_with("/o/acme/notetaker?meeting=m9")
    );
    assert_eq!(
        (by(&second)["state"].as_str(), by(&second)["error"].as_str()),
        (Some("refused"), Some("The note taker could not be booked."))
    );
    assert!(by(&second)["url"].is_null());
    // A refused one does not block a new one for the same meeting.
    let (s, _) = ask(json!({ "meetUrl": "https://meet.google.com/aaa-bbbb-ccc" })).await;
    assert_eq!(s, MADE);
    // The whole team sees the requests.
    let (s, seen) = w.call(&w.owner, GET, "/meetings", None).await;
    assert_eq!(
        (s, seen["requests"].as_array().unwrap().len()),
        (StatusCode::OK, 3)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_sees_the_meetings_about_tech_and_nothing_else() {
    let w = world_with(Tech::default(), false).await;
    let ours = |id: &'static str| {
        w.said(
            "ai.meetings.created",
            id,
            ("incidents", "i1", "Checkout down"),
            json!({}),
        )
    };
    ours("m1").await;
    ours("m2").await;
    // A meeting about a lead of the CRM is not ours; one that moves away is forgotten.
    let data = json!({ "id": "m3", "title": "Lead", "values": { "title": "Lead", "linkedPortal": "crm", "linkedModule": "leads", "linkedId": "l1" } });
    w.h.send(Envelope::new(
        "ai.meetings.created",
        "ai",
        ORG,
        "dev@acme.com",
        0,
        data,
    ))
    .await;
    let ids = |v: &Value| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let mut all = ids(&w.meetings("").await);
    all.sort();
    assert_eq!(all, ["m1", "m2"], "the whole team reads them");
    let (s, theirs) = w.call(&w.owner, GET, "/meetings", None).await;
    assert_eq!((s, ids(&theirs).len()), (StatusCode::OK, 2));
    w.said(
        "ai.meetings.updated",
        "m1",
        ("incidents", "i1", "Checkout down"),
        json!({ "status": "recording", "title": "Renamed", "owner": "Olga@Acme.com" }),
    )
    .await;
    let one = w.call(&w.dev, GET, "/meetings/m1", None).await.1;
    assert_eq!(
        (
            one["meeting"]["status"].as_str(),
            one["meeting"]["title"].as_str(),
            one["meeting"]["by"].as_str()
        ),
        (Some("recording"), Some("Renamed"), Some("olga@acme.com"))
    );
    assert!(one["notes"].is_null());
    assert_eq!(
        one["meeting"]["about"],
        json!({ "module": "incidents", "id": "i1", "label": "Checkout down" })
    );
    let data = json!({ "id": "m1", "title": "x", "values": { "linkedPortal": "crm", "linkedModule": "leads", "linkedId": "l1" } });
    w.h.send(Envelope::new(
        "ai.meetings.updated",
        "ai",
        ORG,
        "dev@acme.com",
        0,
        data,
    ))
    .await;
    assert_eq!(ids(&w.meetings("").await), ["m2"]);
    w.said(
        "ai.meetings.deleted",
        "m2",
        ("incidents", "i1", "Checkout down"),
        json!({}),
    )
    .await;
    assert!(ids(&w.meetings("").await).is_empty());
    w.said(
        "ai.meetings.created",
        "",
        ("incidents", "i1", "x"),
        json!({}),
    )
    .await;
    assert!(ids(&w.meetings("").await).is_empty(), "no id, no meeting");
    let (s, _) = w.call(&w.dev, GET, "/meetings/m1", None).await;
    assert_eq!(s, GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn an_incidents_post_mortem_shows_its_notes_and_ticks_stay_through_new_notes() {
    let w = world_with(Tech::default(), false).await;
    let incident = w
        .about(
            "incidents",
            json!({ "title": "Checkout down", "severity": "sev1", "status": "resolved" }),
        )
        .await;
    let id = incident["id"].as_str().unwrap();
    w.said(
        "ai.meetings.created",
        "m1",
        ("incidents", id, "Checkout down"),
        json!({}),
    )
    .await;
    w.said(
        "ai.meetings.created",
        "m2",
        ("incidents", "other", "Another"),
        json!({}),
    )
    .await;
    w.reviewed("m1", link("incidents", id, "Checkout down"), json!({}))
        .await;
    let about = format!("?about=incidents:{id}");
    let list = w.meetings(&about).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        (
            list["items"][0]["hasNotes"].as_bool(),
            list["items"][0]["openItems"].as_i64()
        ),
        (Some(true), Some(2))
    );
    assert_eq!(w.meetings("").await["openItems"], 2);
    let page = w.call(&w.dev, GET, "/meetings/m1", None).await.1;
    let notes = &page["notes"];
    assert_eq!(
        (
            notes["summary"].as_str(),
            notes["decisions"].clone(),
            notes["followUps"].clone()
        ),
        (
            Some("The cache filled up."),
            json!(["Add an alert"]),
            json!(["Review in a week"])
        )
    );
    assert_eq!(
        notes["actionItems"][0],
        json!({ "index": 0, "text": "Add the alert", "owner": "Dev", "due": "Friday", "done": false, "tickedBy": "", "issue": null })
    );
    // Any member ticks, and takes it back.
    let (s, v) = w
        .call(
            &w.owner,
            POST,
            "/meetings/m1/actions/0",
            Some(json!({ "done": true })),
        )
        .await;
    assert_eq!(
        (
            s,
            v["notes"]["actionItems"][0]["done"].as_bool(),
            v["notes"]["actionItems"][0]["tickedBy"].as_str()
        ),
        (StatusCode::OK, Some(true), Some("olga@acme.com")),
        "{v}"
    );
    assert_eq!(v["meeting"]["openItems"], 1);
    // The notes are written again: the tick stays.
    w.reviewed("m1", link("incidents", id, "Checkout down"), json!({ "summary": "Better words", "actionItems": [
        { "text": "Add the alert", "owner": "Dev" }, { "text": "Add a runbook" }, { "text": "  " } ] })).await;
    let page = w.call(&w.dev, GET, "/meetings/m1", None).await.1;
    assert_eq!(page["notes"]["summary"], "Better words");
    assert_eq!(page["notes"]["actionItems"].as_array().unwrap().len(), 2);
    assert_eq!(page["notes"]["actionItems"][0]["done"], true);
    assert_eq!(page["notes"]["actionItems"][1]["done"], false);
    let (s, v) = w
        .call(
            &w.dev,
            POST,
            "/meetings/m1/actions/0",
            Some(json!({ "done": false })),
        )
        .await;
    assert_eq!(
        (s, v["notes"]["actionItems"][0]["tickedBy"].as_str()),
        (StatusCode::OK, Some(""))
    );
    for (path, status) in [
        ("/meetings/m1/actions/9", GONE),
        ("/meetings/zz/actions/0", GONE),
        ("/meetings/m2/actions/0", GONE),
    ] {
        let (s, _) = w
            .call(&w.dev, POST, path, Some(json!({ "done": true })))
            .await;
        assert_eq!(s, status, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn notes_that_arrive_first_make_the_meeting_and_the_meetings_update_keeps_them() {
    let w = world_with(Tech::default(), false).await;
    w.reviewed("m1", link("releases", "r1", "1.4.0"), json!({}))
        .await;
    let page = w.call(&w.dev, GET, "/meetings/m1", None).await.1;
    assert_eq!(
        (
            page["meeting"]["by"].as_str(),
            page["meeting"]["status"].as_str()
        ),
        (Some("dev@acme.com"), Some("completed"))
    );
    w.said(
        "ai.meetings.updated",
        "m1",
        ("releases", "r1", "1.4.0"),
        json!({ "status": "completed", "title": "Release review" }),
    )
    .await;
    let page = w.call(&w.dev, GET, "/meetings/m1", None).await.1;
    assert_eq!(page["meeting"]["title"], "Release review");
    assert_eq!(page["notes"]["summary"], "The cache filled up.");
    // Notes of a meeting of another portal, or without an id, are not kept.
    w.reviewed(
        "m2",
        json!({ "portal": "crm", "module": "leads", "id": "l1", "label": "x" }),
        json!({}),
    )
    .await;
    let data =
        json!({ "id": "", "title": "x", "values": { "link": link("incidents", "i1", "x") } });
    w.h.send(Envelope::new(
        "ai.meeting-notes.created",
        "ai",
        ORG,
        "dev@acme.com",
        0,
        data,
    ))
    .await;
    assert_eq!(w.meetings("").await["items"].as_array().unwrap().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn an_action_item_becomes_an_issue_once() {
    let w = world_with(Tech::default(), false).await;
    let incident = w
        .about(
            "incidents",
            json!({ "title": "Checkout down", "severity": "sev1", "status": "resolved" }),
        )
        .await;
    let id = incident["id"].as_str().unwrap();
    w.said(
        "ai.meetings.created",
        "m1",
        ("incidents", id, "Checkout down"),
        json!({ "title": "Post-mortem" }),
    )
    .await;
    w.reviewed("m1", link("incidents", id, "Checkout down"), json!({}))
        .await;
    let (s, v) = w
        .call(&w.dev, POST, "/meetings/m1/actions/0/issue", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let issue = v["issue"].as_str().unwrap().to_owned();
    assert_eq!(v["notes"]["actionItems"][0]["issue"], json!(issue));
    let made = w.rows("issues").await;
    assert_eq!(made.len(), 1);
    let values = &made[0].values;
    assert_eq!(
        (
            values["title"].as_str(),
            values["type"].as_str(),
            values["status"].as_str(),
            values["reportedBy"].as_str()
        ),
        (
            Some("Add the alert"),
            Some("task"),
            Some("to-do"),
            Some("dev@acme.com")
        )
    );
    let said = values["description"].as_str().unwrap();
    assert!(
        said.contains("Post-mortem")
            && said.contains("Given to: Dev")
            && said.contains("Due: Friday"),
        "{said}"
    );
    let (s, _) = w
        .call(&w.owner, POST, "/meetings/m1/actions/0/issue", None)
        .await;
    assert_eq!(s, CLASH, "one item, one issue");
    assert_eq!(w.rows("issues").await.len(), 1);
    // An item with no owner and no day says only what it is, and a tick and new notes do not lose the link.
    let (s, v) = w
        .call(&w.dev, POST, "/meetings/m1/actions/1/issue", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let plain = w
        .rows("issues")
        .await
        .into_iter()
        .find(|r| r.values["title"] == "Write the timeline")
        .unwrap();
    assert!(
        !plain.values["description"]
            .as_str()
            .unwrap()
            .contains("Given to")
    );
    w.reviewed(
        "m1",
        link("incidents", id, "Checkout down"),
        json!({ "summary": "Again" }),
    )
    .await;
    let page = w.call(&w.dev, GET, "/meetings/m1", None).await.1;
    assert_eq!(page["notes"]["actionItems"][0]["issue"], json!(issue));
    let (s, _) = w
        .call(&w.dev, POST, "/meetings/m1/actions/7/issue", None)
        .await;
    assert_eq!(s, GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_apps_tools_follow_the_same_rules() {
    let w = world_with(Tech::default(), true).await;
    let incident = w
        .about(
            "incidents",
            json!({ "title": "Checkout down", "severity": "sev1", "status": "resolved" }),
        )
        .await;
    let id = incident["id"].as_str().unwrap().to_owned();
    w.said(
        "ai.meetings.created",
        "m1",
        ("incidents", &id, "Checkout down"),
        json!({}),
    )
    .await;
    w.reviewed("m1", link("incidents", &id, "Checkout down"), json!({}))
        .await;
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let read = |more: Value| plus(more, &json!({ "org": ORG }));
    let all = mcp
        .call("list_tech_meetings", read(json!({})))
        .await
        .unwrap();
    assert_eq!(all["items"][0]["id"], "m1");
    let about = mcp
        .call(
            "list_tech_meetings",
            read(json!({ "about": format!("incidents:{id}") })),
        )
        .await
        .unwrap();
    assert_eq!(about["items"].as_array().unwrap().len(), 1);
    let none = mcp
        .call(
            "list_tech_meetings",
            read(json!({ "about": "incidents:nothing" })),
        )
        .await
        .unwrap();
    assert_eq!(none["items"], json!([]));
    let page = mcp
        .call("get_tech_meeting", read(json!({ "id": "m1" })))
        .await
        .unwrap();
    assert_eq!(page["notes"]["actionItems"][0]["text"], "Add the alert");
    let ticked = mcp
        .call(
            "tick_tech_meeting_action",
            why(json!({ "id": "m1", "index": 0, "done": true })),
        )
        .await
        .unwrap();
    assert_eq!(ticked["notes"]["actionItems"][0]["done"], true);
    let issue = mcp
        .call(
            "make_issue_from_meeting_action",
            why(json!({ "id": "m1", "index": 1 })),
        )
        .await
        .unwrap();
    assert!(issue["issue"].is_string());
    let send = why(
        json!({ "title": "Review", "meetUrl": MEET, "consent": true, "use": "general", "about": { "module": "incidents", "id": id } }),
    );
    assert!(
        mcp.call("send_tech_note_taker", send.clone())
            .await
            .is_err(),
        "it asks first"
    );
    let sent = mcp
        .call(
            "send_tech_note_taker",
            plus(send.clone(), &json!({ "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(sent["state"], "sent");
    let twice = mcp
        .call(
            "send_tech_note_taker",
            plus(send.clone(), &json!({ "confirm": true })),
        )
        .await;
    assert!(twice.is_err(), "twice is refused");
    let nobody = plus(
        send,
        &json!({ "confirm": true, "consent": false, "meetUrl": "https://meet.google.com/aaa-bbbb-ccc" }),
    );
    assert!(
        mcp.call("send_tech_note_taker", nobody).await.is_err(),
        "no consent, no note taker"
    );
    assert_eq!(w.h.told("tech.meeting-requests.created").await.len(), 1);
    w.h.drop().await;
}
