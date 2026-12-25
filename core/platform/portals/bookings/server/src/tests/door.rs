//! Going in without a ticket, with a code that was sent, and being counted by opening the link to join.

use super::*;

impl World {
    async fn at_door(&self, path: &str, body: Value) -> Said {
        self.hand(Method::POST, &format!("bookings/check-in/{path}"), body)
            .await
    }

    /// Lets the time come: the event is on in a few minutes.
    async fn soon(&self, event: &str, booking: &str, minutes: i64) {
        let from = now() + minutes * crate::cx::MINUTE;
        let set = doc! { "values.startsAt": iso(from), "values.endsAt": iso(from + DAY / 24) };
        self.set("events", event, set.clone()).await;
        self.set("bookings", booking, set).await;
    }

    async fn code_for(&self, to: &str) -> String {
        let mail = self.mails("door", to).await.pop().unwrap();
        mail.s("subject").chars().take(6).collect()
    }
}

#[tokio::test]
async fn a_code_lets_in_who_has_no_ticket() {
    let w = World::new().await;
    w.settings(json!({ "whatsapp": true })).await;
    let e = w.open_event(json!({ "price": 0 })).await;
    let more = json!({ "event": e, "guests": 3, "phone": "+351912345678" });
    let mine = ok(w.book("ann@x.test", more).await);
    let id = w.booked(&mine).await;
    let find = |q: &str, event: &str| {
        let path = format!("bookings/check-in/find?q={q}&event={event}");
        let w = &w;
        async move { w.hand(Method::GET, &path, Value::Null).await }
    };
    assert_eq!(
        ok(find("nina", "").await)["bookings"],
        json!([]),
        "it is in three days"
    );
    assert_eq!(w.at_door("code", json!({ "booking": id })).await.0, 409);
    w.soon(&e, &id, 60).await;
    assert!(!field(&find("n", "").await, "q").is_empty());
    assert_eq!(ok(find("nina", "elsewhere").await)["bookings"], json!([]));
    let found = ok(find("nina", &e).await)["bookings"][0].clone();
    assert_eq!(
        (&found["id"], &found["of"], &found["came"]),
        (&json!(id), &json!(3), &json!(0))
    );
    assert_eq!(found["to"], json!(["a…@x.test", "WhatsApp …678"]));

    let sent = ok(w.at_door("code", json!({ "booking": id })).await);
    let ticket = sent["ticket"].clone();
    let code = w.code_for("ann@x.test").await;
    let all = w.h.told("bookings.notices.created").await;
    let on_phone = all
        .iter()
        .any(|v| v["kind"] == "door" && v["channel"] == "whatsapp" && v["secret"] == true);
    assert!(on_phone);
    // It proves nothing on the booking page, and a wrong one lets nobody in.
    let there = json!({ "ticket": ticket, "code": code });
    assert_eq!(
        w.visit(Method::POST, "/verify", there.clone(), "").await.0,
        409
    );
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let bad = json!({ "ticket": ticket, "code": wrong });
    assert!(!field(&w.at_door("enter", bad).await, "code").is_empty());
    let two = json!({ "ticket": ticket, "code": code, "people": 2, "event": e });
    let done = ok(w.at_door("enter", two.clone()).await);
    assert_eq!(
        (&done["name"], &done["came"], &done["of"]),
        (&json!("Nina"), &json!(2), &json!(3))
    );
    assert_eq!(w.at_door("enter", two).await.0, 409, "it works once");
    assert_eq!(w.values("events", &e).await.n("attended"), 2);

    // Tries run out, and so does the patience for new codes.
    let ticket = ok(w.at_door("code", json!({ "booking": id })).await)["ticket"].clone();
    let code = w.code_for("ann@x.test").await;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..5 {
        let bad = json!({ "ticket": ticket, "code": wrong });
        assert_eq!(w.at_door("enter", bad).await.0, 422);
    }
    let late = json!({ "ticket": ticket, "code": code });
    assert_eq!(w.at_door("enter", late).await.0, 409);
    let ticket = ok(w.at_door("code", json!({ "booking": id })).await)["ticket"].clone();
    let code = w.code_for("ann@x.test").await;
    let last = json!({ "ticket": ticket, "code": code, "people": 9 });
    assert_eq!(ok(w.at_door("enter", last).await)["came"], 3);
    let ticket = ok(w.at_door("code", json!({ "booking": id })).await)["ticket"].clone();
    let code = w.code_for("ann@x.test").await;
    let none = w
        .at_door("enter", json!({ "ticket": ticket, "code": code }))
        .await;
    assert_eq!(
        none.1["error"],
        "Everybody of this booking is here already."
    );
    ok(w.at_door("code", json!({ "booking": id })).await);
    assert_eq!(w.at_door("code", json!({ "booking": id })).await.0, 429);
    w.set(
        "bookings",
        &id,
        doc! { "values.email": "", "values.phone": "" },
    )
    .await;
    assert_eq!(w.at_door("code", json!({ "booking": id })).await.0, 409);
    w.h.drop().await;
}

#[tokio::test]
async fn opening_the_link_to_join_counts_near_the_time() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "price": 0, "link": "https://meet.test/1" }))
        .await;
    let more = json!({ "event": e, "guests": 2, "invites": ["bo@x.test"] });
    let mine = ok(w.book("ann@x.test", more).await);
    let other = ok(w.book("cy@x.test", json!({ "event": e })).await);
    let (id, late) = (w.booked(&mine).await, w.booked(&other).await);
    let k = mine["key"].as_str().unwrap();
    let guest = key(&w.mails("invite", "bo@x.test").await.pop().unwrap());
    let join = |path: &'static str, key: &str| {
        let key = key.to_owned();
        let w = &w;
        async move { ok(w.visit(Method::POST, path, json!({}), &key).await)["here"].clone() }
    };
    assert_eq!(join("/my/join", k).await, false, "three days before");
    w.soon(&e, &id, 60).await;
    assert_eq!(join("/my/join", k).await, false, "an hour before");
    w.soon(&e, &id, 20).await;
    assert_eq!(join("/my/join", k).await, true);
    assert_eq!(join("/my/join", k).await, true, "again");
    assert_eq!(join("/invite/join", &guest).await, true);
    assert_eq!(w.values("events", &e).await.n("attended"), 2);
    assert_eq!(w.values("bookings", &id).await.n("attended"), 2);

    // Who comes in person all the same can, once.
    let code = mine["guests"][0]["code"].clone();
    let show = || w.hand(Method::POST, "bookings/check-in", json!({ "code": code }));
    assert_eq!(ok(show().await)["came"], 2);
    assert_eq!(show().await.0, 409);
    let off = |guest: usize| {
        w.act(
            &id,
            "came",
            if guest == 0 {
                json!({ "guest": 0, "came": false })
            } else {
                json!({ "guest": 1, "came": false })
            },
        )
    };
    ok(off(0).await);
    ok(off(1).await);
    assert_eq!(w.values("events", &e).await.n("attended"), 0);

    // The link in the email counts nobody, so nobody is said to have missed it.
    assert_eq!(join("/my/join", k).await, true);
    w.soon(&e, &late, -300).await;
    w.tick().await;
    assert_eq!(w.values("bookings", &late).await.s("status"), "completed");
    // An appointment without a link to join counts nobody.
    let call = w.service("Call", json!({ "price": 0 }), &[]).await;
    let start = w.at(&monday(), "10:00").await;
    let b = ok(w
        .book("di@x.test", json!({ "service": call, "start": start }))
        .await);
    let of = w.booked(&b).await;
    w.soon("", &of, 5).await;
    assert_eq!(join("/my/join", b["key"].as_str().unwrap()).await, false);
    w.h.drop().await;
}
