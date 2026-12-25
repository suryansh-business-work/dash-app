//! The note taker of the AI portal at a booking's meeting, by events.

use super::*;
use portal_engine::events::Envelope;

const MEET: &str = "https://meet.google.com/abc-defg-hij";

impl World {
    async fn says(&self, kind: &str, id: &str, values: Value) {
        let data = json!({ "id": id, "title": "Consultation", "values": values, "changed": [], "source": null });
        self.h
            .send(Envelope::new(kind, "ai", ORG, "ai@events", 0, data))
            .await;
    }

    async fn made(&self, more: Value) -> String {
        let mut wish = json!({ "name": "Nina", "email": "nina@x.test", "guests": 1 });
        wish.as_object_mut().unwrap().extend(values(more));
        let made = self.post("bookings/book", wish).await;
        made["record"]["id"].as_str().unwrap().to_owned()
    }

    async fn note_asked(&self) -> Values {
        let all = self.h.told("bookings.meeting-requests.created").await;
        values(all.last().unwrap().clone())
    }
}

#[tokio::test]
async fn the_note_taker_goes_to_a_booking_and_its_notes_come_back() {
    let w = World::new().await;
    let call = w
        .service("Consultation", json!({ "online": true, "link": MEET }), &[])
        .await;
    let start = w.at(&monday(), "10:00").await;
    let id = w.made(json!({ "service": call, "start": start })).await;
    let path = format!("bookings/bookings/{id}/meetings");
    let send = |body: Value| w.hand(Method::POST, &path, body);
    assert!(field(&send(json!({})).await, "consent").contains("was told"));
    let odd = send(json!({ "consent": true, "use": "party" })).await;
    assert!(field(&odd, "use").contains("options"));
    let odd = send(json!({ "consent": true, "language": "xx" })).await;
    assert!(field(&odd, "language").contains("options"));

    let sent = ok(send(json!({ "consent": true, "use": "sales", "language": "en" })).await);
    assert_eq!(
        (&sent["requests"][0]["state"], &sent["requests"][0]["by"]),
        (&json!("sent"), &json!(HAND))
    );
    assert_eq!(send(json!({ "consent": true })).await.0, 409, "only one");
    let asked = w.note_asked().await;
    assert_eq!(
        (
            &asked["meetUrl"],
            &asked["scheduledAt"],
            &asked["use"],
            &asked["requestedBy"]
        ),
        (&json!(MEET), &json!(start), &json!("sales"), &json!(HAND))
    );
    let link = asked["link"].clone();
    assert_eq!(
        (&link["portal"], &link["module"], &link["id"]),
        (&json!("bookings"), &json!("bookings"), &json!(id))
    );
    let ask = sent["requests"][0]["id"].as_str().unwrap().to_owned();
    let yes = json!({ "requestId": ask, "ok": true, "meetingId": "m1" });
    w.says("ai.meeting-requests.answered", &ask, yes).await;
    assert_eq!(w.get(&path).await["requests"][0]["state"], "booked");

    let meeting = |of: &str, status: &str| {
        json!({
            "title": "Consultation", "status": status, "scheduledAt": start, "use": "sales", "linkedPortal": of,
            "linkedModule": "bookings", "linkedId": id, "linkedLabel": link["label"],
        })
    };
    w.says(
        "ai.meetings.created",
        "m1",
        meeting("bookings", "scheduled"),
    )
    .await;
    w.says("ai.meetings.created", "m2", meeting("crm", "scheduled"))
        .await;
    let all = w.get("bookings/meetings").await;
    assert_eq!(all["items"].as_array().unwrap().len(), 1, "not the CRM's");
    assert_eq!(all["requests"], json!([]), "it is a meeting now");
    assert_eq!(all["items"][0]["about"]["label"], link["label"]);
    assert_eq!(w.get("bookings/meetings/m1").await["notes"], Value::Null);

    let notes = |more: &str| {
        json!({
            "link": link, "summary": format!("They talked.{more}"), "decisions": ["Go on"], "reviewedBy": BOSS,
            "actionItems": [{ "text": "Send the offer", "owner": "Ana" }, { "text": format!("Call back{more}") }],
        })
    };
    w.says("ai.meeting-notes.created", "m1", notes("")).await;
    let tick = |text: &str, done: bool| {
        let body = json!({ "text": text, "done": done });
        async {
            w.hand(Method::POST, "bookings/meetings/m1/actions/0", body)
                .await
        }
    };
    let ticked = ok(tick("Send the offer", true).await);
    let first = &ticked["notes"]["actionItems"][0];
    assert_eq!(
        (&first["done"], &first["tickedBy"]),
        (&json!(true), &json!(HAND))
    );
    assert_eq!(ticked["meeting"]["openItems"], 1);
    assert_eq!(tick("Something else", true).await.0, 409);
    w.says("ai.meeting-notes.created", "m1", notes(" Again."))
        .await;
    let page = w.get("bookings/meetings/m1").await;
    assert_eq!(
        page["notes"]["actionItems"][0]["done"], true,
        "still ticked"
    );
    assert_eq!(page["notes"]["summary"], "They talked. Again.");
    assert_eq!(w.get(&path).await["items"][0]["hasNotes"], true);
    assert_eq!(
        ok(tick("Send the offer", false).await)["meeting"]["openItems"],
        2
    );

    // Another organization sees none of it.
    let other = sso("x@other.test", false);
    let there = "/api/o/other/bookings/meetings";
    let list = w.h.call(Method::GET, there, None, Some(&other)).await;
    assert_eq!(ok(list)["items"], json!([]));
    let one = format!("{there}/m1");
    assert_eq!(w.h.call(Method::GET, &one, None, Some(&other)).await.0, 404);

    w.says("ai.meetings.deleted", "m1", json!({})).await;
    assert_eq!(w.get("bookings/meetings").await["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn everybody_at_an_event_shares_its_meeting() {
    let w = World::new().await;
    let e = w.open_event(json!({ "link": MEET })).await;
    let one = w.made(json!({ "event": e })).await;
    let two = w
        .made(json!({ "event": e, "email": "bo@x.test", "name": "Bo" }))
        .await;
    let path = |id: &str| format!("bookings/bookings/{id}/meetings");
    let yes = json!({ "consent": true });
    w.post(&path(&one), yes.clone()).await;
    assert_eq!(w.boss(Method::POST, &path(&two), yes.clone()).await.0, 409);
    let asked = w.note_asked().await;
    assert_eq!(asked["link"]["module"], "events");
    let seen = w.get(&path(&two)).await["requests"][0].clone();
    let no = json!({ "requestId": seen["id"], "ok": false, "error": "It is full." });
    w.says("ai.meeting-requests.answered", "", no).await;
    let seen = w.get(&path(&two)).await["requests"][0].clone();
    assert_eq!(
        (&seen["state"], &seen["error"]),
        (&json!("refused"), &json!("It is full."))
    );
    w.post(&path(&two), yes.clone()).await;
    let seen = w.note_asked().await;
    let id = w.h.told("bookings.meeting-requests.created").await.len();
    assert_eq!((id, &seen["link"]["id"]), (2, &json!(e)));

    // Neither a link of another kind nor a booking that is off.
    let hall = w.service("Hall", json!({}), &[]).await;
    let start = w.at(&monday(), "10:00").await;
    let hall = w
        .made(json!({ "service": hall, "start": start, "email": "c@x.test" }))
        .await;
    let no = w.boss(Method::POST, &path(&hall), yes.clone()).await;
    assert!(no.1["error"].as_str().unwrap().contains("Google Meet"));
    w.post(&format!("bookings/bookings/{two}/cancel"), json!({}))
        .await;
    let no = w.boss(Method::POST, &path(&two), yes).await;
    assert!(no.1["error"].as_str().unwrap().contains("confirmed"));
    w.h.drop().await;
}
