//! A WhatsApp flow of the AI portal asks for free times and books one, by events.

use super::*;
use portal_engine::events::Envelope;

impl World {
    /// Asks as a flow would; what Bookings answered.
    async fn ask(&self, data: Value) -> Value {
        let ev = Envelope::new(crate::chat::ASKED, "ai", ORG, "owner@aurora.test", 0, data);
        self.h.send(ev).await;
        let outbox = self.h.records.db.collection::<Document>("_outbox");
        let last = outbox
            .find_one(doc! { "routingKey": "bookings.booking-answers.created" })
            .sort(doc! { "createdAt": -1, "_id": -1 });
        let last = last.await.unwrap().expect("an answer");
        let e: Value = serde_json::from_str(last.get_str("body").unwrap()).unwrap();
        e["data"].clone()
    }
}

#[tokio::test]
async fn a_chat_gets_free_times_and_books_one() {
    let w = World::new().await;
    let ana = w.person("Ana").await;
    w.service(
        "Intro call",
        json!({ "public": true, "active": true }),
        &[&ana],
    )
    .await;
    w.service(
        "Hidden",
        json!({ "public": false, "active": true }),
        &[&ana],
    )
    .await;

    let none = w
        .ask(json!({ "ask": "a0", "run": "r0", "kind": "slots", "service": "Hidden" }))
        .await;
    assert_eq!(
        none["error"], "No service called \"Hidden\" is on the booking page.",
        "{none}"
    );
    let odd = w
        .ask(json!({ "ask": "a1", "run": "r1", "kind": "dance", "service": "intro CALL" }))
        .await;
    assert_eq!(odd["error"], "Ask for slots or for a booking.");

    let offer = w.ask(json!({ "ask": "a2", "run": "r2", "kind": "slots", "service": "intro call", "days": 14, "count": 3 })).await;
    assert_eq!(
        (&offer["ask"], &offer["run"], &offer["service"]),
        (&json!("a2"), &json!("r2"), &json!("Intro call")),
        "{offer}"
    );
    let slots = offer["slots"].as_array().unwrap();
    assert_eq!(slots.len(), 3);
    let label = slots[0]["label"].as_str().unwrap();
    assert!(label.contains(", ") && label.len() > 10, "{label}");

    let start = slots[1]["start"].clone();
    let wish = json!({ "ask": "a3", "run": "r2", "kind": "book", "service": "Intro call", "start": start, "name": "Ravi", "phone": "+919876543210", "email": "" });
    let refused = w.ask(wish.clone()).await;
    assert_eq!(
        refused["error"],
        "Enter an email address like name@example.com."
    );
    let mut wish = wish;
    wish["email"] = json!("ravi@x.test");
    let booked = w.ask(wish.clone()).await;
    assert!(booked["error"].is_null(), "{booked}");
    assert_eq!(booked["service"], "Intro call");
    let id = booked["booking"].as_str().unwrap();
    let v = w.values("bookings", id).await;
    assert_eq!(
        (v.s("channel"), v.s("phone"), v.s("email")),
        ("ai", "+919876543210", "ravi@x.test")
    );
    assert!(
        !w.mails("booked", "ravi@x.test").await.is_empty()
            || !w.mails("pending", "ravi@x.test").await.is_empty()
    );

    // The same time cannot be booked again by somebody else.
    wish["ask"] = json!("a4");
    wish["email"] = json!("other@x.test");
    let taken = w.ask(wish).await;
    assert!(
        !taken["error"].as_str().unwrap_or_default().is_empty(),
        "{taken}"
    );
    let missing = w.ask(json!({ "ask": "a5", "kind": "book", "service": "Intro call", "email": "a@x.test", "name": "A" })).await;
    assert_eq!(missing["error"], "The time to book is missing.");
    w.h.drop().await;
}
