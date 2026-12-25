//! Paying by UPI: the guest gives a reference, and only the team's look at the bank account makes it money.

use super::*;

const REF: &str = "412345678901";

impl World {
    async fn upi(&self) -> String {
        self.settings(json!({ "upiId": "aurora@okbank" })).await;
        self.open_event(json!({ "payment": "before", "seats": 9 }))
            .await
    }
}

#[tokio::test]
async fn a_upi_payment_counts_once_the_team_found_it() {
    let w = World::new().await;
    let e = w.upi().await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let (id, k) = (w.booked(&mine).await, mine["key"].as_str().unwrap());
    let number = mine["number"].as_str().unwrap();
    assert_eq!(
        mine["upi"]["code"],
        format!("upi://pay?pa=aurora@okbank&pn=Aurora%20Studio&am=30.00&cu=INR&tn={number}")
    );
    let mail = w.mails("pending", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("aurora@okbank"));

    let bad = w.my("/upi", json!({ "reference": "123" }), k).await;
    assert!(field(&bad, "reference").contains("8 to 35"));
    let said = json!({ "reference": "4123 4567 8901" });
    let after = ok(w.my("/upi", said.clone(), k).await);
    // It proves nothing yet: no money, no ticket; but the place is kept and nobody pays twice.
    assert_eq!(
        (&after["status"], &after["paid"], &after["upi"]["waiting"]),
        (&json!("pending"), &json!(0.0), &json!(REF))
    );
    assert_eq!(after["guests"][0]["code"], "");
    assert_eq!(after["payPage"]["on"], false);
    assert_eq!(after["upi"]["code"], "");
    ok(w.my("/upi", said.clone(), k).await);
    let other = json!({ "reference": "999999999999" });
    assert_eq!(w.my("/upi", other, k).await.0, 409, "one at a time");
    w.tick().await;
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.s("upiReference")), ("pending", REF));
    let today = w.get("bookings/today").await;
    assert_eq!(today["upi"][0]["id"], id.as_str());

    // The same reference pays no second booking.
    let two = ok(w.book("b@x.test", json!({ "event": e })).await);
    let k2 = two["key"].as_str().unwrap();
    let again = w.my("/upi", said.clone(), k2).await;
    assert!(field(&again, "reference").contains("given already"));

    let full = ok(w.act(&id, "upi-confirm", json!({})).await);
    assert_eq!(full["record"]["values"]["status"], "confirmed");
    assert_eq!(
        (
            &full["payments"][0]["method"],
            &full["payments"][0]["reference"]
        ),
        (&json!("wallet"), &json!(REF))
    );
    assert_eq!(full["claims"][0]["status"], "confirmed");
    assert_eq!(w.act(&id, "upi-confirm", json!({})).await.0, 409);
    assert_eq!(w.values("bookings", &id).await.cents("paid"), 3000);
    let again = w.my("/upi", said, k2).await;
    assert!(field(&again, "reference").contains("given already"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_reference_that_is_not_found_is_rejected() {
    let w = World::new().await;
    let e = w.upi().await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let (id, k) = (w.booked(&mine).await, mine["key"].as_str().unwrap());
    for n in 1..=3 {
        let said = json!({ "reference": format!("41234567890{n}") });
        ok(w.my("/upi", said, k).await);
        ok(w.act(&id, "upi-reject", json!({ "note": "Nothing came." }))
            .await);
    }
    let v = w.values("bookings", &id).await;
    assert!(v.at("holdUntil") > now(), "they can pay again");
    let mail = w.mails("pending", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("did not find") && mail.s("body").contains("Nothing came."));
    let seen = ok(w.visit(Method::GET, "/my", Value::Null, k).await);
    assert_eq!(seen["upi"]["rejected"]["note"], "Nothing came.");
    let said = json!({ "reference": "412345678909" });
    assert_eq!(w.my("/upi", said, k).await.0, 409, "three tries");
    // Without the money the place goes back like any other.
    w.set(
        "bookings",
        &id,
        doc! { "values.holdUntil": iso(now() - DAY) },
    )
    .await;
    w.tick().await;
    assert_eq!(w.values("bookings", &id).await.s("status"), "cancelled");
    assert_eq!(w.values("events", &e).await.n("booked"), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn upi_money_a_booking_does_not_need_goes_back() {
    let w = World::new().await;
    let e = w.upi().await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let (id, k) = (w.booked(&mine).await, mine["key"].as_str().unwrap());
    ok(w.my("/upi", json!({ "reference": REF }), k).await);
    ok(w.my("/cancel", json!({}), k).await);
    let mail = w.mails("cancelled", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("If your UPI payment reached us"));
    ok(w.act(&id, "upi-confirm", json!({})).await);
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.cents("refundDue")), ("cancelled", 3000));

    // Paid at the desk and by UPI too: the second one is to give back.
    let two = ok(w.book("b@x.test", json!({ "event": e })).await);
    let (id, k) = (w.booked(&two).await, two["key"].as_str().unwrap());
    ok(w.my("/upi", json!({ "reference": "ab12345678" }), k).await);
    ok(w.act(&id, "pay", json!({ "amount": 30 })).await);
    ok(w.act(&id, "upi-confirm", json!({})).await);
    assert_eq!(w.values("bookings", &id).await.cents("refundDue"), 3000);

    // Too little arrived: it waits for the rest.
    let three = ok(w.book("c@x.test", json!({ "event": e })).await);
    let (id, k) = (w.booked(&three).await, three["key"].as_str().unwrap());
    ok(w.my("/upi", json!({ "reference": "part12345678" }), k)
        .await);
    ok(w.act(&id, "upi-confirm", json!({ "amount": 10 })).await);
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.cents("paid")), ("pending", 1000));
    assert!(v.at("holdUntil") > now());
    // Somebody wrote it down by hand before they answered: it is counted once.
    ok(w.my("/upi", json!({ "reference": "rest12345678" }), k)
        .await);
    let hand = json!({ "amount": 20, "reference": "REST12345678" });
    ok(w.act(&id, "pay", hand).await);
    ok(w.act(&id, "upi-confirm", json!({})).await);
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.cents("paid")), ("confirmed", 3000));

    // One that is not found on a booking that is paid already is only a message.
    let four = ok(w.book("d@x.test", json!({ "event": e })).await);
    let (id, k) = (w.booked(&four).await, four["key"].as_str().unwrap());
    ok(w.my("/upi", json!({ "reference": "cd12345678" }), k).await);
    ok(w.act(&id, "pay", json!({ "amount": 30 })).await);
    ok(w.act(&id, "upi-reject", json!({})).await);
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.cents("refundDue")), ("confirmed", 0));
    assert_eq!(w.mails("message", "d@x.test").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_payment_by_upi_in_the_app() {
    let w = World::new().await;
    let e = w.upi().await;
    let nina = w.signed("Nina", app::NINA).await;
    let omar = w.signed("Omar", app::OMAR).await;
    let wish = json!({ "event": e, "email": "n@x.test", "accepted": true });
    let made = ok(w.app(&nina, Method::POST, "/book", wish).await);
    let id = made["id"].as_str().unwrap();
    let route = format!("booking/{id}");
    assert!(w.screen(&nina, &route).await.contains("Pay by UPI"));
    let shown = w.screen(&nina, &format!("upi/{id}")).await;
    assert!(shown.contains("upi://pay?pa=aurora@okbank"), "{shown}");
    let path = format!("/bookings/{id}/upi");
    let said = json!({ "reference": REF });
    let theirs = w.app(&omar, Method::POST, &path, said.clone()).await;
    assert_eq!(theirs.0, 404);
    let sent = ok(w.app(&nina, Method::POST, &path, said).await);
    assert_eq!(sent["route"], route.as_str());
    let shown = w.screen(&nina, &route).await;
    assert!(shown.contains("We look for your UPI payment"), "{shown}");
    assert!(shown.contains("We check your payment"), "{shown}");
    let form = format!("/screens/upi/{id}");
    let gone = w.app(&nina, Method::GET, &form, Value::Null).await;
    assert_eq!(gone.0, 404);
    ok(w.act(id, "upi-reject", json!({})).await);
    let shown = w.screen(&nina, &route).await;
    assert!(shown.contains("We did not find your UPI payment"));

    // The team takes the money at the desk while a reference waits, and then says no to it.
    let said = json!({ "reference": "777712345678" });
    ok(w.app(&nina, Method::POST, &path, said).await);
    ok(w.act(id, "pay", json!({ "amount": 30 })).await);
    ok(w.act(id, "upi-reject", json!({})).await);
    assert_eq!(w.mails("message", "n@x.test").await.len(), 1);
    assert_eq!(w.values("bookings", id).await.s("status"), "confirmed");
    w.h.drop().await;
}
