//! Closing an event for a while, events only its link opens, and a booking in the phone's calendar and on a map.

use super::app::{NINA, OMAR};
use super::*;

impl World {
    async fn event_step(&self, event: &str, step: &str) -> (StatusCode, Value) {
        let path = format!("bookings/events/{event}/{step}");
        self.boss(Method::POST, &path, json!({})).await
    }

    async fn titles(&self) -> Vec<String> {
        let all = self.see("/events").await["events"].clone();
        let all = all.as_array().unwrap().iter();
        all.map(|e| e["title"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn booking_is_closed_and_opened_by_a_switch() {
    let w = World::new().await;
    let e = w.open_event(json!({ "seats": 1 })).await;
    let page = format!("/events/{e}");
    let nina = w.signed("Nina", NINA).await;
    let first = ok(w.book("a@x.test", json!({ "event": e })).await);
    let proof = w.proof("w@x.test").await;
    let wait = json!({ "event": e, "name": "W", "guests": 1, "proof": proof });
    ok(w.visit(Method::POST, "/wait", wait.clone(), "").await);

    let closed = ok(w.event_step(&e, "close-booking").await);
    assert_eq!(closed["record"]["values"]["closed"], true);
    let shown = w.see(&page).await;
    assert_eq!(
        (&shown["open"], &shown["status"]),
        (&json!(false), &json!("published"))
    );
    let k = first["key"].as_str().unwrap();
    ok(w.visit(Method::POST, "/my/cancel", json!({}), k).await);
    assert_eq!(
        w.mails("waitlist", "w@x.test").await.len(),
        1,
        "no offer now"
    );
    let no = w.book("b@x.test", json!({ "event": e })).await;
    assert_eq!(no.1["error"], "Booking for this event has closed.");
    assert_eq!(w.visit(Method::POST, "/wait", wait, "").await.0, 409);
    let screen = w.screen(&nina, &format!("event/{e}")).await;
    assert!(screen.contains("has closed"), "{screen}");
    assert!(!w.screen(&nina, "home").await.contains(&e));
    // Changing the event does not open it, and the team still books.
    let now = w.get(&format!("bookings/events/{e}")).await;
    let mut plan = now["plan"].clone();
    plan["seats"] = json!(2);
    let body = json!({ "version": now["record"]["version"], "plan": plan });
    ok(w.boss(Method::PUT, &format!("bookings/events/{e}"), body)
        .await);
    assert_eq!(w.see(&page).await["open"], false);
    let by_team = json!({ "event": e, "name": "T", "email": "t@x.test", "guests": 1 });
    w.post("bookings/book", by_team).await;

    ok(w.event_step(&e, "open-booking").await);
    assert_eq!(w.see(&page).await["open"], true);
    let offer = w.mails("waitlist", "w@x.test").await.pop().unwrap();
    assert!(offer.s("subject").starts_with("A place is free"));
    // Who was offered a place before it closed may still take it.
    ok(w.event_step(&e, "close-booking").await);
    let taken =
        json!({ "event": e, "name": "W", "guests": 1, "accepted": true, "offer": key(&offer) });
    ok(w.visit(Method::POST, "/book", taken, "").await);

    let plan = json!({ "title": "Draft", "start": format!("{}T18:00", monday()), "minutes": 60, "seats": 3 });
    let draft = w.post("bookings/events", plan).await;
    let draft = draft["record"]["id"].as_str().unwrap();
    assert_eq!(w.event_step(draft, "close-booking").await.0, 409);
    // Called off and opened again it takes bookings.
    let off = json!({ "reason": "weather" });
    w.post(&format!("bookings/events/{e}/cancel"), off).await;
    ok(w.event_step(&e, "publish").await);
    assert_eq!(w.see(&page).await["open"], true);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_only_its_link_opens() {
    let w = World::new().await;
    let secret = json!({ "title": "Launch", "unlisted": true, "linkName": "launch-party", "category": "class" });
    let proof = w.proof("fan@x.test").await;
    ok(
        w.visit(Method::POST, "/follow", json!({ "proof": proof }), "")
            .await,
    );
    let e = w.open_event(secret.clone()).await;
    let open = w.open_event(json!({ "title": "Yoga" })).await;
    assert_eq!(w.titles().await, ["Yoga"]);
    assert_eq!(w.mails("interest", "fan@x.test").await.len(), 1, "of yoga");
    for name in ["launch-party", e.as_str()] {
        let page = w.see(&format!("/events/{name}")).await;
        assert_eq!((&page["id"], &page["open"]), (&json!(e), &json!(true)));
    }
    let none = w
        .visit(Method::GET, "/events/launch-partys", Value::Null, "")
        .await;
    assert_eq!(none.0, 404);
    let team = w.get(&format!("bookings/events/{e}")).await;
    assert!(team["page"].as_str().unwrap().ends_with("/e/launch-party"));
    let nina = w.signed("Nina", NINA).await;
    let home = w.screen(&nina, "home").await;
    assert!(home.contains(&open) && !home.contains(&e), "{home}");
    let shown = w.screen(&nina, "event/launch-party").await;
    assert!(shown.contains(&format!("follow/{e}")), "{shown}");
    ok(w.book("a@x.test", json!({ "event": e })).await);

    // One name is for one event, however many ask for it at once.
    let plan = |name: &str| json!({ "title": "P", "start": format!("{}T18:00", monday()), "minutes": 60, "seats": 3, "linkName": name });
    let taken = w
        .boss(Method::POST, "bookings/events", plan("launch-party"))
        .await;
    assert!(field(&taken, "linkName").contains("Another event"));
    let both = futures::future::join_all(
        (0..4).map(|_| w.boss(Method::POST, "bookings/events", plan("fair"))),
    )
    .await;
    assert_eq!(both.iter().filter(|r| r.0 == 200).count(), 1, "{both:?}");
    for wrong in ["Fair", "a", "-fair", "fair-", "a b c", e.as_str()] {
        let said = w.boss(Method::POST, "bookings/events", plan(wrong)).await;
        assert!(
            field(&said, "linkName").contains("small letters"),
            "{wrong}"
        );
    }
    // A copy has the usual address, and the name can be given up.
    let start = json!({ "start": format!("{}T18:00", add_days(&monday(), 7)) });
    let copy = w.post(&format!("bookings/events/{e}/copy"), start).await;
    assert_eq!(
        (&copy["plan"]["linkName"], &copy["plan"]["unlisted"]),
        (&json!(""), &json!(true))
    );
    let now = w.get(&format!("bookings/events/{e}")).await;
    let mut plain = now["plan"].clone();
    plain["linkName"] = json!("");
    let body = json!({ "version": now["record"]["version"], "plan": plain });
    ok(w.boss(Method::PUT, &format!("bookings/events/{e}"), body)
        .await);
    let gone = w
        .visit(Method::GET, "/events/launch-party", Value::Null, "")
        .await;
    assert_eq!(gone.0, 404);
    w.h.drop().await;
}

#[tokio::test]
async fn one_date_of_a_series_may_have_its_own_name() {
    let w = World::new().await;
    let first = monday();
    let mut plan = json!({ "title": "Yoga", "start": format!("{first}T18:00"), "minutes": 60, "seats": 8, "linkName": "yoga" });
    let rule = json!({ "every": "week", "interval": 1, "until": add_days(&first, 14) });
    let all = |plan: &Value| json!({ "plan": plan, "rule": rule, "publish": true });
    let no = w.boss(Method::POST, "bookings/series", all(&plan)).await;
    assert!(field(&no, "linkName").contains("each date"));
    plan["linkName"] = json!("");
    let made = w.post("bookings/series", all(&plan)).await;
    let series = format!("bookings/series/{}", made["record"]["id"].as_str().unwrap());
    let dates = w.get(&series).await["ahead"].clone();
    let one = dates[0]["id"].as_str().unwrap();
    let path = format!("bookings/events/{one}");
    let now = w.get(&path).await;
    let mut own = now["plan"].clone();
    own["linkName"] = json!("first-yoga");
    own["unlisted"] = json!(true);
    let body = json!({ "version": now["record"]["version"], "plan": own });
    ok(w.boss(Method::PUT, &path, body).await);
    let last = dates[2]["id"].as_str().unwrap();
    let others = w.see(&format!("/events/{last}")).await["otherDates"].clone();
    assert_eq!(others.as_array().unwrap().len(), 1, "{others}");
    // Changing all of them keeps the name of that one.
    plan["title"] = json!("Morning yoga");
    ok(w.boss(Method::PUT, &series, plan).await);
    assert_eq!(w.see("/events/first-yoga").await["title"], "Morning yoga");
    w.h.drop().await;
}

#[tokio::test]
async fn a_booking_goes_into_the_calendar_and_onto_a_map() {
    let w = World::new().await;
    let map = "https://maps.example.com/hall";
    let place = json!({ "values": { "name": "Hall", "address": "1 Main Street", "map": map } });
    let place = w.post("m/places", place).await["id"].clone();
    let e = w.open_event(json!({ "place": place })).await;
    let later = format!("{}T18:00", &iso(now() + 9 * DAY)[..10]);
    let plain = w
        .open_event(json!({ "title": "Outside", "start": later }))
        .await;
    let (nina, omar) = (w.signed("Nina", NINA).await, w.signed("Omar", OMAR).await);
    let order = |event: &str| json!({ "event": event, "email": "nina@x.test", "accepted": true, "guests": "1" });
    let b = ok(w.app(&nina, Method::POST, "/book", order(&e)).await);
    let id = b["id"].as_str().unwrap();
    let shown = w.screen(&nina, &format!("booking/{id}")).await;
    let file = format!("/bookings/{id}/calendar.ics");
    assert!(shown.contains(&file) && shown.contains(map), "{shown}");
    let got = w.app(&nina, Method::GET, &file, Value::Null).await;
    assert_eq!(got.0, 200);
    assert_eq!(w.app(&omar, Method::GET, &file, Value::Null).await.0, 404);
    let other = ok(w.app(&nina, Method::POST, "/book", order(&plain)).await);
    let other = other["id"].as_str().unwrap();
    let shown = w.screen(&nina, &format!("booking/{other}")).await;
    assert!(shown.contains("Add to calendar") && !shown.contains("Show on a map"));
    let off = format!("/bookings/{id}/cancel");
    ok(w.app(&nina, Method::POST, &off, json!({})).await);
    let shown = w.screen(&nina, &format!("booking/{id}")).await;
    assert!(!shown.contains("calendar.ics"), "{shown}");
    w.h.drop().await;
}
