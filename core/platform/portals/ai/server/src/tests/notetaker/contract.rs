//! Other portals asking for a note taker: the request they send, the answer they get, and what the portal tells them
//! about the meeting and its notes afterwards.

use super::*;
use portal_engine::events::OUTBOX;

const ASKED: &str = "ai.meeting-requests.answered";

/// Every event of this kind the portal queued, whole, oldest first.
async fn queued(w: &World, kind: &str) -> Vec<Envelope> {
    let outbox = w.h.records.db.collection::<Document>(OUTBOX);
    let mut rows = outbox
        .find(doc! { "routingKey": kind })
        .sort(doc! { "createdAt": 1 })
        .await
        .unwrap();
    let mut out = Vec::new();
    while rows.advance().await.unwrap() {
        let row: Document = rows.deserialize_current().unwrap();
        out.push(serde_json::from_str(row.get_str("body").unwrap()).unwrap());
    }
    out
}

fn link(from: &str) -> Value {
    json!({ "portal": from, "module": "leads", "id": "lead-1", "label": "Ravi Kumar" })
}

/// What a portal sends when a person asks it for a note taker; `change` replaces some of the values.
fn request(from: &str, id: &str, change: Value) -> Envelope {
    let mut values = json!({ "title": "Call with Ravi", "meetUrl": LINK, "use": "sales", "consent": true,
        "requestedBy": "asha@acme.com", "link": link(from) });
    values
        .as_object_mut()
        .unwrap()
        .extend(change.as_object().unwrap().clone());
    Envelope::new(
        &format!("{from}.meeting-requests.created"),
        from,
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": id, "title": "Call with Ravi", "values": values, "changed": [], "source": "" }),
    )
}

/// Sends the request and returns the answer to it.
async fn ask(w: &World, ev: Envelope) -> Value {
    let id = ev.data["id"].clone();
    w.h.send(ev).await;
    queued(w, ASKED)
        .await
        .into_iter()
        .rfind(|e| e.data["id"] == id)
        .map(|e| e.data["values"].clone())
        .expect("an answer")
}

/// What the answer says went wrong.
fn refusal(said: &Value) -> String {
    assert_eq!(
        (&said["ok"], &said["meetingId"]),
        (&json!(false), &Value::Null),
        "{said}"
    );
    said["error"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn books_the_meeting_another_portal_asks_for_and_answers_it() {
    let w = world_with_events().await;
    let said = ask(&w, request("crm", "req-1", json!({}))).await;
    let id = said["meetingId"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            &said["requestId"],
            &said["ok"],
            &said["error"],
            &said["link"]
        ),
        (&json!("req-1"), &json!(true), &Value::Null, &link("crm"))
    );
    // The answer is the portal's own event about the asking portal's record, one step further along.
    let answer = &queued(&w, ASKED).await[0];
    assert_eq!(
        (
            answer.source.as_str(),
            answer.org_id.as_str(),
            answer.actor.as_str(),
            answer.hops
        ),
        ("ai", ORG, "asha@acme.com", 1)
    );
    assert_eq!(
        (&answer.data["id"], &answer.data["source"]),
        (&json!("req-1"), &json!("crm.meeting-requests:req-1"))
    );

    // The meeting is Asha's, about the record that asked, with the consent the portal confirmed.
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(
        (
            &m["owner"],
            &m["status"],
            &m["use"],
            &m["consent"]["given"],
            &m["consent"]["by"],
            &m["linked"]
        ),
        (
            &json!("asha@acme.com"),
            &json!("queued"),
            &json!("sales"),
            &json!(true),
            &json!("asha@acme.com"),
            &link("crm")
        )
    );
    assert_eq!(w.get(&w.admin, &nt("/meetings")).await.1["total"], 1);

    // The same request told again books nothing new and gets the same answer.
    let again = ask(&w, request("crm", "req-1", json!({}))).await;
    assert_eq!(again, said);
    assert_eq!(w.get(&w.admin, &nt("/meetings")).await.1["total"], 1);
    assert_eq!(queued(&w, ASKED).await.len(), 2);

    // Any portal may ask. With no `requestedBy` the person who acted is the one asking; a later time is a scheduled one.
    let later = json!({ "requestedBy": null, "meetUrl": "https://meet.google.com/hhh-rrrr-aaa", "scheduledAt": iso(now_ms() + 2 * HOUR), "language": "en" });
    let said = ask(&w, request("hr", "req-2", later)).await;
    assert_eq!(said["ok"], true, "{said}");
    let m = w
        .meeting(&w.asha, said["meetingId"].as_str().unwrap())
        .await;
    assert_eq!(
        (&m["status"], &m["linked"]["portal"], &m["language"]),
        (&json!("scheduled"), &json!("hr"), &json!("en"))
    );

    // Nothing is answered to the portal's own events, nor to a request without an id.
    let before = queued(&w, ASKED).await.len();
    let own = Envelope::new(
        "ai.meeting-requests.created",
        "ai",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": "own", "values": {} }),
    );
    w.h.send(own).await;
    let mut nameless = request("crm", "x", json!({}));
    nameless.data["id"] = json!("");
    w.h.send(nameless).await;
    assert_eq!(queued(&w, ASKED).await.len(), before);
}

#[tokio::test]
async fn refuses_a_request_politely_and_says_why() {
    let w = world_with_events().await;
    w.h.send(member_event(ORG, "noai@acme.com", "member", &["crm"], 1))
        .await;
    for (who, pages, read_only) in [
        ("readonly@acme.com", None, true),
        ("pages@acme.com", Some(json!(["usage"])), false),
    ] {
        w.h.send(member_event(ORG, who, "member", &["ai"], 1)).await;
        let mut limits = doc! { "_id": format!("{ORG}|{who}"), "readOnly": read_only };
        if let Some(p) = pages {
            limits.insert("pages", mongodb::bson::to_bson(&p).unwrap());
        }
        w.h.records
            .db
            .collection::<Document>(portal_engine::access::ACCESS)
            .insert_one(limits)
            .await
            .unwrap();
    }

    let cases = [
        (
            json!({ "requestedBy": "stranger@x.com" }),
            "stranger@x.com is not a member of this organization.",
        ),
        (
            json!({ "requestedBy": "noai@acme.com" }),
            "cannot open the AI portal",
        ),
        (
            json!({ "requestedBy": "readonly@acme.com" }),
            "can only read in the AI portal",
        ),
        (
            json!({ "requestedBy": "pages@acme.com" }),
            "has no access to the Note Taker pages",
        ),
        (
            json!({ "consent": false }),
            "Confirm that everyone in the meeting has been told it is recorded.",
        ),
        (
            json!({ "consent": "yes" }),
            "Confirm that everyone in the meeting has been told it is recorded.",
        ),
        (
            json!({ "meetUrl": "https://zoom.us/j/123" }),
            "Use a Google Meet link",
        ),
        (json!({ "meetUrl": null }), "Paste the Google Meet link"),
        (
            json!({ "link": { "portal": "hr", "module": "leads", "id": "lead-1", "label": "Ravi" } }),
            "The link must name the portal that asks (crm), not \"hr\".",
        ),
        (
            json!({ "link": null }),
            "Say which record the meeting is about",
        ),
        (
            json!({ "use": "Not A Kind" }),
            "Choose a kind of meeting from the list.",
        ),
        (
            json!({ "scheduledAt": iso(now_ms() + 400 * DAY) }),
            "Choose a time within the next year.",
        ),
        (json!({ "scheduledAt": "tomorrow" }), "Use a date and time"),
    ];
    for (i, (change, why)) in cases.iter().enumerate() {
        let said = ask(&w, request("crm", &format!("no-{i}"), change.clone())).await;
        let error = refusal(&said);
        assert!(error.contains(why), "{change}: {error}");
        // A refused request names the record it was about, so the asking portal can show it.
        assert_eq!(said["requestId"], json!(format!("no-{i}")));
    }
    // Nobody is named at all: the event has neither a requestedBy nor a person who acted.
    let mut unknown = request("crm", "no-actor", json!({ "requestedBy": null }));
    unknown.actor = "system".into();
    assert_eq!(
        refusal(&ask(&w, unknown).await),
        "Say who asks: requestedBy is missing."
    );
    assert_eq!(w.get(&w.admin, &nt("/meetings")).await.1["total"], 0);

    // The same link twice is one meeting; the second request is told so.
    assert_eq!(ask(&w, request("crm", "a", json!({}))).await["ok"], true);
    let said = ask(&w, request("crm", "b", json!({}))).await;
    assert!(
        refusal(&said).contains("already booked for about the same time"),
        "{said}"
    );
    // A refusal is kept too: asking again gets the same words even when things changed.
    w.settings(json!({ "enabled": false })).await;
    let off = ask(
        &w,
        request(
            "crm",
            "c",
            json!({ "meetUrl": "https://meet.google.com/ccc-dddd-eee" }),
        ),
    )
    .await;
    assert_eq!(
        refusal(&off),
        "The note taker is switched off for this organization."
    );
    w.settings(json!({ "enabled": true })).await;
    let again = ask(
        &w,
        request(
            "crm",
            "c",
            json!({ "meetUrl": "https://meet.google.com/ccc-dddd-eee" }),
        ),
    )
    .await;
    assert_eq!(again, off);
    assert_eq!(w.get(&w.admin, &nt("/meetings")).await.1["total"], 1);
}

#[tokio::test]
async fn tells_the_asking_portal_how_its_meeting_goes() {
    let w = world_with_events().await;
    let said = ask(&w, request("crm", "req-1", json!({}))).await;
    let id = said["meetingId"].as_str().unwrap().to_owned();
    // The first word of the meeting has what a portal needs to show it: link, time, status and the record.
    let made = w.h.told("ai.meetings.created").await;
    assert_eq!(made.len(), 1, "{made:?}");
    for (field, value) in [
        ("title", json!("Call with Ravi")),
        ("meetUrl", json!(LINK)),
        ("status", json!("queued")),
        ("linkedPortal", json!("crm")),
        ("linkedModule", json!("leads")),
        ("linkedId", json!("lead-1")),
        ("linkedLabel", json!("Ravi Kumar")),
    ] {
        assert_eq!(made[0][field], value, "{field}: {}", made[0]);
    }
    assert!(made[0]["scheduledAt"].is_string(), "{}", made[0]);

    w.act(&w.asha, &id, "cancel").await;
    let told = w.h.told("ai.meetings.updated").await;
    let last = told.last().expect("an update");
    assert_eq!(
        (&last["status"], &last["meetUrl"], &last["linkedId"]),
        (&json!("cancelled"), &json!(LINK), &json!("lead-1"))
    );
}

#[tokio::test]
async fn tells_the_reviewed_notes_with_everything_the_other_portal_needs() {
    let w = world_with_events().await;
    // An odd millisecond: a time that ends in a zero is told back without it.
    let when = iso((now_ms() - HOUR) | 1);
    let (s, m) = tokio::join!(
        w.book(&w.asha, json!({ "title": "Call with Ravi", "use": "sales", "scheduledAt": when, "transcript": { "text": "Asha: We ship on Friday." }, "linked": link("crm") })),
        w.h.ai_reply(ORG, Ok(NOTES), 300)
    )
    .0;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let id = m["id"].as_str().unwrap().to_owned();
    assert!(w.h.told("ai.meeting-notes.created").await.is_empty());
    w.act(&w.asha, &id, "review").await;
    let told = w.h.told("ai.meeting-notes.created").await;
    assert_eq!(told.len(), 1, "{told:?}");
    let n = &told[0];
    assert_eq!(
        (&n["meetingId"], &n["title"], &n["use"], &n["reviewedBy"]),
        (
            &json!(id),
            &json!("Call with Ravi"),
            &json!("sales"),
            &json!("asha@acme.com")
        )
    );
    assert_eq!(n["meetingAt"], json!(when));
    assert_eq!(n["link"], link("crm"));
    assert_eq!(
        (
            &n["summary"],
            &n["decisions"],
            &n["followUps"],
            &n["blockers"]
        ),
        (
            &json!("The team agreed to ship on Friday."),
            &json!(["Ship on Friday"]),
            &json!(["Meet again next week"]),
            &json!([])
        )
    );
    assert_eq!(
        n["actionItems"],
        json!([
            { "text": "Send the plan", "owner": "Asha", "due": "Monday", "done": false },
            { "text": "Book the room", "owner": "", "due": "", "done": false }
        ])
    );
    // The event names the meeting as its own record, so a reaction in the other portal can follow it.
    let envelope = &queued(&w, "ai.meeting-notes.created").await[0];
    assert_eq!(
        (&envelope.data["source"], envelope.hops),
        (&json!(format!("ai.meetings:{id}")), 0)
    );
}
