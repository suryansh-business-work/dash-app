//! Others who get the invite, and the one friendly word about a payment that was not finished.

use super::*;

#[tokio::test]
async fn guests_get_the_invite_and_hear_of_changes() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "link": "https://meet.test/1", "price": 0 }))
        .await;
    let more = json!({ "event": e, "guests": 3, "names": ["Nina", "Bo"], "invites": ["Bo@x.test, cy@x.test"] });
    let mine = ok(w.book("ann@x.test", more).await);
    assert_eq!(mine["invites"], json!(["bo@x.test", "cy@x.test"]));
    assert_eq!(mine["invitesMost"], 2);
    let mail = w.mails("invite", "bo@x.test").await.pop().unwrap();
    assert_eq!(mail.s("subject"), "You are invited: Pottery evening");
    assert!(mail.s("body").contains("Nina invites you"), "{mail:?}");
    assert!(mail.s("body").contains("https://meet.test/1"));
    assert!(!mail.s("body").contains("Price"), "{mail:?}");

    // Their link shows the visit and their own ticket, and opens nothing else.
    let k = key(&mail);
    let seen = ok(w.visit(Method::GET, "/invite", Value::Null, &k).await);
    assert_eq!(
        (&seen["by"], &seen["ticket"]["name"]),
        (&json!("Nina"), &json!("Bo"))
    );
    assert_eq!(seen["ticket"]["code"], mine["guests"][1]["code"]);
    assert_eq!(seen["price"], Value::Null);
    assert_eq!(w.visit(Method::GET, "/my", Value::Null, &k).await.0, 404);
    let of = w.visit(Method::GET, "/invite/calendar", Value::Null, &k);
    assert_eq!(of.await.0, 200);

    // A new time and a new list are told to whom they concern.
    let id = w.booked(&mine).await;
    let mk = mine["key"].as_str().unwrap();
    let new = json!({ "invites": ["bo@x.test", "di@x.test"] });
    let after = ok(w.my("/invites", new, mk).await);
    assert_eq!(after["invites"], json!(["bo@x.test", "di@x.test"]));
    let off = w.mails("invite", "cy@x.test").await.pop().unwrap();
    assert!(off.s("subject").starts_with("Cancelled"));
    assert_eq!(w.mails("invite", "di@x.test").await.len(), 1);
    assert_eq!(w.mails("invite", "bo@x.test").await.len(), 1);
    let other = w.open_event(json!({ "price": 0 })).await;
    ok(w.my("/move", json!({ "event": other }), mk).await);
    let moved = w.mails("invite", "bo@x.test").await.pop().unwrap();
    assert!(moved.s("subject").starts_with("Changed"));
    let link = json!({ "link": "https://meet.test/2" });
    let path = format!("bookings/bookings/{id}");
    ok(w.boss(Method::PUT, &path, link).await);
    let news = w.mails("invite", "bo@x.test").await.pop().unwrap();
    assert!(news.s("body").contains("https://meet.test/2"));
    ok(w.my("/cancel", json!({}), mk).await);
    assert!(
        w.mails("invite", "di@x.test")
            .await
            .pop()
            .unwrap()
            .s("subject")
            .starts_with("Cancelled")
    );
    assert_eq!(w.my("/invites", json!({}), mk).await.0, 409);
    assert_eq!(
        w.visit(Method::GET, "/invite", Value::Null, "nope").await.0,
        404
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_invite_waits_until_the_booking_is_sure() {
    let w = World::new().await;
    let call = json!({ "approval": true, "price": 0 });
    let call = w.service("Call", call, &[]).await;
    let start = w.at(&monday(), "10:00").await;
    let wish = json!({ "service": call, "start": start, "invites": ["bo@x.test"] });
    let mut many = wish.clone();
    many["invites"] = (0..11).map(|n| json!(format!("p{n}@x.test"))).collect();
    let said = w.book("ann@x.test", many).await;
    assert_eq!(field(&said, "invites"), "You can invite at most 10.");
    let mine = ok(w.book("ann@x.test", wish).await);
    assert!(w.mails("invite", "bo@x.test").await.is_empty());
    let id = w.booked(&mine).await;
    ok(w.act(&id, "confirm", json!({})).await);
    let mail = w.mails("invite", "bo@x.test").await.pop().unwrap();
    // One appointment is one place: who joins has no ticket of their own.
    let theirs = key(&mail);
    let seen = w.visit(Method::GET, "/invite", Value::Null, &theirs);
    assert_eq!(ok(seen.await)["ticket"], Value::Null);
    // Nobody writes to the whole world with one booking.
    let k = mine["key"].as_str().unwrap();
    let mut last = 0;
    for round in 0..7 {
        let all: Vec<String> = (0..10).map(|n| format!("r{round}n{n}@x.test")).collect();
        last = w
            .my("/invites", json!({ "invites": all }), k)
            .await
            .0
            .as_u16();
    }
    assert_eq!(last, 409);
    // What is over is no news.
    w.set("bookings", &id, doc! { "values.status": "completed" })
        .await;
    let before = w.mails("invite", "r0n0@x.test").await.len();
    let path = format!("bookings/bookings/{id}");
    ok(w.boss(Method::PUT, &path, json!({ "name": "Ann" })).await);
    assert_eq!(w.mails("invite", "r0n0@x.test").await.len(), before);
    w.h.drop().await;
}

#[tokio::test]
async fn others_are_invited_in_the_app() {
    let w = World::new().await;
    let e = w.open_event(json!({ "price": 0 })).await;
    let nina = w.signed("Nina", app::NINA).await;
    let omar = w.signed("Omar", app::OMAR).await;
    let wish = json!({ "event": e, "guests": "2", "email": "n@x.test", "accepted": true, "invites": "bo@x.test" });
    let made = ok(w.app(&nina, Method::POST, "/book", wish).await);
    let id = made["id"].as_str().unwrap();
    assert_eq!(w.mails("invite", "bo@x.test").await.len(), 1);
    let shown = w.screen(&nina, &format!("booking/{id}")).await;
    assert!(shown.contains(&format!("invite/{id}")), "{shown}");
    let form = w.screen(&nina, &format!("invite/{id}")).await;
    assert!(form.contains("bo@x.test"), "{form}");
    let path = format!("/bookings/{id}/invites");
    let new = json!({ "invites": "cy@x.test" });
    let theirs = w.app(&omar, Method::POST, &path, new.clone()).await;
    assert_eq!(theirs.0, 404);
    let after = ok(w.app(&nina, Method::POST, &path, new.clone()).await);
    assert_eq!(after["invites"], json!(["cy@x.test"]));
    let cancel = format!("/bookings/{id}/cancel");
    ok(w.app(&nina, Method::POST, &cancel, json!({})).await);
    assert_eq!(w.app(&nina, Method::POST, &path, new).await.0, 409);
    let path = format!("/screens/invite/{id}");
    let gone = w.app(&nina, Method::GET, &path, Value::Null).await;
    assert_eq!(gone.0, 404);
    w.h.drop().await;
}

#[tokio::test]
async fn an_unfinished_payment_gets_one_nudge() {
    let w = World::new().await;
    w.settings(json!({ "holdMinutes": 60 })).await;
    let e = w
        .open_event(json!({ "payment": "before", "seats": 9 }))
        .await;
    let mine = ok(w.book("ann@x.test", json!({ "event": e })).await);
    let id = w.booked(&mine).await;
    let ago = |m: i64| iso(now() - m * crate::cx::MINUTE);
    w.set("bookings", &id, doc! { "detail.held": ago(31) })
        .await;
    w.tick().await;
    let none = w.mails("nudge", "ann@x.test").await;
    assert!(none.is_empty(), "it is off until somebody sets a delay");

    w.settings(json!({ "nudgeMinutes": 30 })).await;
    let fresh = ok(w.book("bo@x.test", json!({ "event": e })).await);
    w.tick().await;
    w.tick().await;
    let mail = w.mails("nudge", "ann@x.test").await;
    assert_eq!(mail.len(), 1, "once");
    assert!(mail[0].s("body").contains("your place is still kept"));
    assert!(mail[0].s("body").contains("Please pay"));
    assert!(w.mails("nudge", "bo@x.test").await.is_empty(), "too early");

    // The same person starts again for the same event: no second word.
    ok(w.my("/cancel", json!({}), mine["key"].as_str().unwrap())
        .await);
    let again = ok(w.book("ann@x.test", json!({ "event": e })).await);
    let second = w.booked(&again).await;
    w.set("bookings", &second, doc! { "detail.held": ago(31) })
        .await;
    // Who paid hears nothing either.
    let paid = w.booked(&fresh).await;
    w.set("bookings", &paid, doc! { "detail.held": ago(31) })
        .await;
    ok(w.act(&paid, "pay", json!({ "amount": 30 })).await);
    w.tick().await;
    assert_eq!(w.mails("nudge", "ann@x.test").await.len(), 1);
    assert!(w.mails("nudge", "bo@x.test").await.is_empty());

    let mut s = w.get("bookings/settings").await;
    for extra in ["usedName", "usedZone", "address", "canEdit"] {
        s.as_object_mut().unwrap().remove(extra);
    }
    s["nudgeMinutes"] = json!(60);
    let said = w.boss(Method::PUT, "bookings/settings", s).await;
    assert!(field(&said, "nudgeMinutes").contains("0 to 59"));
    w.h.drop().await;
}
