//! Events where the team accepts each person, and the kinds of questions a form asks.

use super::*;

impl World {
    /// The id of the booking with this number.
    pub async fn booked(&self, mine: &Value) -> String {
        let of = doc! { "values.number": mine["number"].as_str().unwrap() };
        let found = self.h.records.coll("bookings").find_one(of).await.unwrap();
        found.unwrap().get_str("_id").unwrap().to_owned()
    }

    pub async fn act(&self, id: &str, step: &str, body: Value) -> Said {
        let path = format!("bookings/bookings/{id}/{step}");
        self.hand(Method::POST, &path, body).await
    }

    pub async fn my(&self, path: &str, body: Value, key: &str) -> Said {
        self.visit(Method::POST, &format!("/my{path}"), body, key)
            .await
    }
}

#[tokio::test]
async fn the_team_accepts_or_declines_each_person() {
    let w = World::new().await;
    let more = json!({ "approval": true, "seats": 2, "maxGuests": 2, "payment": "before" });
    let e = w.open_event(more).await;
    assert_eq!(w.see(&format!("/events/{e}")).await["approval"], true);
    let ann = ok(w.book("ann@x.test", json!({ "event": e })).await);
    let bo = ok(w.book("bo@x.test", json!({ "event": e })).await);
    assert_eq!(
        (&ann["status"], &ann["waitTeam"]),
        (&json!("pending"), &json!(true))
    );
    let mail = w.mails("pending", "ann@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("We look at it"), "{mail:?}");
    // A request holds its place, so nobody is accepted who then does not fit.
    assert_eq!(w.values("events", &e).await.n("booked"), 2);
    assert_eq!(w.book("cy@x.test", json!({ "event": e })).await.0, 409);
    let wait = json!({ "event": e, "name": "Cy", "proof": w.proof("cy@x.test").await });
    ok(w.visit(Method::POST, "/wait", wait, "").await);

    // The hold for the money starts with the yes, however long that took.
    let (a, b) = (w.booked(&ann).await, w.booked(&bo).await);
    w.set(
        "bookings",
        &a,
        doc! { "values.holdUntil": iso(now() - DAY) },
    )
    .await;
    w.tick().await;
    assert_eq!(w.values("bookings", &a).await.s("status"), "pending");
    let page = w.get(&format!("bookings/events/{e}")).await;
    assert_eq!(page["bookings"][0]["waitTeam"], true);
    let yes = ok(w.act(&a, "confirm", json!({})).await);
    assert_eq!(
        (&yes["waitTeam"], &yes["owed"]),
        (&json!(false), &json!(30.0))
    );
    assert!(w.values("bookings", &a).await.at("holdUntil") > now());
    assert_eq!(w.act(&a, "decline", json!({})).await.0, 409, "it had a yes");
    ok(w.act(&a, "pay", json!({ "amount": 30 })).await);
    assert_eq!(w.values("bookings", &a).await.s("status"), "confirmed");

    // Money that came meanwhile goes back, and the place goes to whoever waits.
    ok(w.act(&b, "pay", json!({ "amount": 30 })).await);
    assert_eq!(w.values("bookings", &b).await.s("status"), "pending");
    ok(
        w.act(&b, "decline", json!({ "note": "It is for members." }))
            .await,
    );
    let v = w.values("bookings", &b).await;
    assert_eq!(
        (v.s("status"), v.cents("refundDue"), v.s("cancelledBy")),
        ("cancelled", 3000, "team")
    );
    let mail = w.mails("cancelled", "bo@x.test").await.pop().unwrap();
    assert!(mail.s("subject").starts_with("Not accepted"));
    assert!(mail.s("body").contains("It is for members."));
    assert_eq!(w.values("events", &e).await.n("booked"), 1);
    assert_eq!(w.mails("waitlist", "cy@x.test").await.len(), 2);

    // The team books for somebody: that is a yes already.
    let e2 = w.open_event(json!({ "approval": true })).await;
    let made = w
        .post(
            "bookings/book",
            json!({ "event": e2, "name": "Di", "email": "di@x.test" }),
        )
        .await;
    assert_eq!(made["record"]["values"]["status"], "confirmed");
    w.h.drop().await;
}

#[tokio::test]
async fn a_declined_ticket_can_be_booked_again() {
    let w = World::new().await;
    let tax = json!({ "on": true, "rate": 18 });
    w.settings(json!({ "tax": tax })).await;
    let types = json!([{ "name": "VIP", "price": 100, "seats": 1, "on": true }, { "name": "Regular", "price": 10, "seats": 5, "on": true }]);
    let more = json!({ "approval": true, "payment": "before", "types": types });
    let e = w.open_event(more).await;
    let page = w.see(&format!("/events/{e}")).await;
    let mut all = page["types"].as_array().unwrap().iter();
    let vip = all.find(|t| t["name"] == "VIP").unwrap()["id"].clone();
    let wish = json!({ "event": e, "ticketType": vip });
    let ann = ok(w.book("ann@x.test", wish.clone()).await);
    assert_eq!((&ann["price"], &ann["tax"]), (&json!(118.0), &json!(18.0)));
    // The request has the only one of its kind until the answer.
    assert_eq!(w.book("bo@x.test", wish.clone()).await.0, 409);
    ok(w.act(&w.booked(&ann).await, "decline", json!({})).await);
    ok(w.book("bo@x.test", wish).await);
    assert_eq!(w.values("events", &e).await.n("booked"), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn moving_asks_the_team_again_where_it_has_to() {
    let w = World::new().await;
    let free = w.open_event(json!({ "price": 0 })).await;
    let asks = json!({ "approval": true, "price": 0 });
    let strict = w.open_event(asks).await;
    let mine = ok(w.book("ann@x.test", json!({ "event": free })).await);
    let (id, k) = (w.booked(&mine).await, mine["key"].as_str().unwrap());
    assert_eq!(mine["status"], "confirmed");
    let there = ok(w.my("/move", json!({ "event": strict }), k).await);
    assert_eq!(
        (&there["status"], &there["waitTeam"]),
        (&json!("pending"), &json!(true))
    );
    let mail = w.mails("moved", "ann@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("We look at it"));
    // Back where nobody has to say yes, it is sure.
    let back = ok(w.my("/move", json!({ "event": free }), k).await);
    assert_eq!(back["status"], "confirmed");
    // The team moves somebody: that is a yes.
    let to = json!({ "event": strict });
    ok(w.act(&id, "move", to).await);
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.s("event")), ("confirmed", &*strict));

    // A yes for one date of a series is one for the others; a request goes on waiting.
    let start = format!("{}T18:00", &iso(now() + 3 * DAY)[..10]);
    let plan = json!({ "title": "Circle", "start": start, "minutes": 60, "seats": 5, "approval": true, "payment": "before", "price": 10 });
    let rule = json!({ "every": "day", "interval": 1 });
    let s = json!({ "plan": plan, "rule": rule, "publish": true });
    let s = w.post("bookings/series", s).await;
    let s = s["record"]["id"].as_str().unwrap();
    let ahead = w.get(&format!("bookings/series/{s}")).await["ahead"].clone();
    let date = |i: usize| ahead[i]["id"].as_str().unwrap().to_owned();
    let one = ok(w.book("bo@x.test", json!({ "event": date(0) })).await);
    let k = one["key"].as_str().unwrap();
    let next = ok(w.my("/move", json!({ "event": date(1) }), k).await);
    assert_eq!(next["waitTeam"], true);
    ok(w.act(&w.booked(&one).await, "confirm", json!({})).await);
    let next = ok(w.my("/move", json!({ "event": date(2) }), k).await);
    assert_eq!(
        (&next["waitTeam"], &next["owed"]),
        (&json!(false), &json!(10.0))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_event_asks_questions_of_a_kind() {
    let w = World::new().await;
    let asks = json!([
        { "text": "Shirt", "kind": "choice", "options": ["S", "M"], "needed": true },
        { "text": "I can swim", "kind": "tick", "needed": true },
        { "text": "About you", "kind": "long" },
    ]);
    let e = w
        .open_event(json!({ "questions": "Any injury?*", "asks": asks }))
        .await;
    let seen = w.see(&format!("/events/{e}")).await["questions"].clone();
    assert_eq!(
        seen[0],
        json!({ "question": "Any injury?", "needed": true, "kind": "text", "options": [] })
    );
    assert_eq!(
        (&seen[1]["options"], &seen[2]["kind"]),
        (&json!(["S", "M"]), &json!("tick"))
    );
    let say = |a: Value| json!({ "event": e, "answers": a });
    let said = w.book("a@x.test", say(json!(["No", "XL", "yes"]))).await;
    assert_eq!(field(&said, "answers.1"), "Choose one of the options.");
    let said = w.book("a@x.test", say(json!(["No", "M", ""]))).await;
    assert_eq!(field(&said, "answers.2"), "Please tick this.");
    let mine = ok(w.book("a@x.test", say(json!(["No", "M", "yes"]))).await);
    let id = w.booked(&mine).await;
    let full = w.get(&format!("bookings/bookings/{id}")).await;
    assert_eq!(
        full["answers"][2],
        json!({ "question": "I can swim", "answer": "Yes" })
    );
    assert_eq!(
        full["answers"][3],
        json!({ "question": "About you", "answer": "" })
    );
    let path = "bookings/events";
    let wrong = json!({ "title": "X", "start": "2030-01-01T10:00", "minutes": 60, "seats": 2, "asks": [{ "text": "Q", "kind": "choice" }] });
    let said = w.boss(Method::POST, path, wrong).await;
    assert!(field(&said, "asks.0.options").contains("2 to 30"));

    let nina = w.signed("Nina", app::NINA).await;
    let shown = w.screen(&nina, &format!("event/{e}")).await;
    for part in ["Shirt", "\"M\"", "I can swim", "\"multiline\":true"] {
        assert!(shown.contains(part), "{part} in {shown}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn the_app_says_that_the_team_accepts_people() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "approval": true, "payment": "before" }))
        .await;
    let nina = w.signed("Nina", app::NINA).await;
    let shown = w.screen(&nina, &format!("event/{e}")).await;
    assert!(shown.contains("Accept the rules and ask"), "{shown}");
    let wish = json!({ "event": e, "email": "n@x.test", "accepted": true });
    let made = ok(w.app(&nina, Method::POST, "/book", wish).await);
    let route = made["route"].as_str().unwrap();
    let shown = w.screen(&nina, route).await;
    assert!(shown.contains("The team accepts each person"), "{shown}");
    assert!(shown.contains("Waiting for an answer"), "{shown}");
    let id = route.trim_start_matches("booking/");
    ok(w.act(id, "decline", json!({ "note": "Full of members" }))
        .await);
    assert!(w.screen(&nina, route).await.contains("Full of members"));
    w.h.drop().await;
}
