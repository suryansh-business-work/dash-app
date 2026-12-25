//! Several ticket types in one event, each with its own price and number.

use super::app::{NINA, OMAR};
use super::*;
use futures::future::join_all;

/// Regular (3, 20 each), VIP (1, 50) and a free one that is switched off.
fn kinds() -> Value {
    json!([
        { "name": "Regular", "price": 20, "seats": 3 },
        { "name": "VIP", "note": "Front row", "price": 50, "seats": 1 },
        { "name": "Crew", "price": 0, "seats": 2, "on": false },
    ])
}

impl World {
    /// An open event with these ticket types; its id and the ids of the types.
    async fn sale(&self, types: Value, more: Value) -> (String, Vec<String>) {
        let mut plan = json!({ "seats": 5, "types": types });
        plan.as_object_mut().unwrap().extend(values(more));
        let e = self.open_event(plan).await;
        let page = self.get(&format!("bookings/events/{e}")).await;
        let types = page["plan"]["types"].as_array().unwrap().iter();
        let ids = types.map(|t| t["id"].as_str().unwrap().to_owned());
        (e, ids.collect())
    }

    async fn sold(&self, event: &str, ticket: &str) -> i64 {
        let page = self.get(&format!("bookings/events/{event}")).await;
        page["sold"][ticket].as_i64().unwrap_or(0)
    }
}

fn wish(event: &str, ticket: &str) -> Value {
    json!({ "event": event, "ticketType": ticket })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_ticket_of_a_type_goes_to_one() {
    let w = World::new().await;
    let (e, t) = w.sale(kinds(), json!({})).await;
    let page = w.see(&format!("/events/{e}")).await;
    // The one that is off is not shown, and lists show the lowest price that can be booked.
    assert_eq!(page["types"].as_array().unwrap().len(), 2, "{page}");
    assert_eq!((&page["price"], &page["left"]), (&json!(20.0), &json!(4)));
    let vip = &page["types"][1];
    assert_eq!(
        (&vip["left"], &vip["note"]),
        (&json!(1), &json!("Front row"))
    );
    let mut proofs = Vec::new();
    for i in 0..6 {
        proofs.push(w.proof(&format!("v{i}@x.test")).await);
    }
    let all = join_all(proofs.iter().map(|proof| {
        let wish = json!({ "event": e, "ticketType": t[1], "name": "V", "guests": 1, "accepted": true, "proof": proof });
        w.visit(Method::POST, "/book", wish, "")
    }))
    .await;
    let won: Vec<&Value> = all.iter().filter(|a| a.0 == 200).map(|a| &a.1).collect();
    assert_eq!(won.len(), 1, "{all:?}");
    assert_eq!(
        (&won[0]["price"], &won[0]["ticketType"]),
        (&json!(50.0), &json!("VIP"))
    );
    let lost = all.iter().find(|a| a.0 != 200).unwrap();
    assert_eq!(lost.1["error"], "There are no VIP tickets left.");
    assert_eq!(w.sold(&e, &t[1]).await, 1);

    // The others are still there, each within its own number and that of the event.
    let four = w
        .book(
            "a@x.test",
            json!({ "event": e, "ticketType": t[0], "guests": 4 }),
        )
        .await;
    assert_eq!(four.1["error"], "Only 3 Regular tickets are left.");
    assert_eq!(
        field(
            &w.book("a@x.test", json!({ "event": e })).await,
            "ticketType"
        ),
        "Choose a ticket."
    );
    let off = w.book("a@x.test", wish(&e, &t[2])).await;
    assert_eq!(field(&off, "ticketType"), "This ticket is not on sale.");
    let gone = w.book("a@x.test", wish(&e, "nope")).await;
    assert!(field(&gone, "ticketType").contains("Choose again"));
    let quote = json!({ "event": e, "ticketType": t[0], "guests": 2 });
    let quote = ok(w.visit(Method::POST, "/quote", quote, "").await);
    assert_eq!(quote["total"], json!(40.0));
    let two = ok(w
        .book(
            "a@x.test",
            json!({ "event": e, "ticketType": t[0], "guests": 2 }),
        )
        .await);
    assert_eq!(two["price"], json!(40.0));
    // The team gives away what visitors do not see, but not more than the event has places for.
    let crew =
        json!({ "event": e, "ticketType": t[2], "name": "Cleo", "email": "c@x.test", "guests": 2 });
    let made = w.post("bookings/book", crew.clone()).await;
    assert_eq!(made["record"]["values"]["payment"], "free");
    let over = w.boss(Method::POST, "bookings/book", crew).await;
    assert_eq!(over.0, 409, "{}", over.1);
    let one = w.book("b@x.test", wish(&e, &t[0])).await;
    assert_eq!(one.0, 409, "every place of the event is taken: {}", one.1);
    let mail = w.mails("booked", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("Regular"));

    // Whoever cancels gives back a place of their own type.
    let k = two["key"].as_str().unwrap();
    ok(w.visit(Method::POST, "/my/cancel", json!({}), k).await);
    assert_eq!((w.sold(&e, &t[0]).await, w.sold(&e, &t[2]).await), (0, 2));
    assert_eq!(w.values("events", &e).await.n("booked"), 3);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn people_wait_for_one_type() {
    let w = World::new().await;
    let (e, t) = w.sale(kinds(), json!({})).await;
    let first = ok(w.book("vip@x.test", wish(&e, &t[1])).await);
    let join = async |email: &str, ticket: &str, guests: i64| {
        let proof = w.proof(email).await;
        let body = json!({ "event": e, "ticketType": ticket, "name": "W", "guests": guests, "proof": proof });
        w.visit(Method::POST, "/wait", body, "").await
    };
    assert_eq!(join("w@x.test", &t[0], 1).await.0, 409, "there is room");
    let many = join("w@x.test", &t[1], 2).await;
    assert_eq!(field(&many, "guests"), "There are only 1 of them.");
    assert_eq!(ok(join("w@x.test", &t[1], 1).await)["place"], 1);
    assert_eq!(ok(join("w@x.test", &t[1], 1).await)["place"], 1, "once");
    ok(w.book(
        "r@x.test",
        json!({ "event": e, "ticketType": t[0], "guests": 3 }),
    )
    .await);
    assert_eq!(ok(join("r2@x.test", &t[0], 1).await)["place"], 1);

    // A VIP ticket comes back: it is kept for who waits for one, and it does not make a regular one.
    let k = first["key"].as_str().unwrap();
    ok(w.visit(Method::POST, "/my/cancel", json!({}), k).await);
    let offer = w.mails("waitlist", "w@x.test").await.pop().unwrap();
    assert!(offer.s("body").contains("VIP"), "{}", offer.s("body"));
    let last = w.mails("waitlist", "r2@x.test").await.pop().unwrap();
    assert!(last.s("subject").starts_with("You are on the waiting list"));
    let page = w.see(&format!("/events/{e}")).await;
    assert_eq!(page["types"][1]["left"], 0, "kept: {page}");
    let k = key(&offer);
    let kept = ok(w.visit(Method::GET, "/offer", Value::Null, &k).await);
    assert_eq!(kept["ticketType"], json!(t[1]));
    // The team stops selling them meanwhile; what was offered can still be taken up.
    let page = w.get(&format!("bookings/events/{e}")).await;
    let mut plan = page["plan"].clone();
    plan["types"][1]["on"] = json!(false);
    let save = async |plan: &Value| {
        let now = w.get(&format!("bookings/events/{e}")).await;
        let body = json!({ "version": now["record"]["version"], "plan": plan });
        w.boss(Method::PUT, &format!("bookings/events/{e}"), body)
            .await
    };
    ok(save(&plan).await);
    let taken = json!({ "event": e, "name": "W", "guests": 1, "accepted": true, "offer": k });
    let made = ok(w.visit(Method::POST, "/book", taken, "").await);
    assert_eq!(
        (&made["ticketType"], &made["price"]),
        (&json!("VIP"), &json!(50.0))
    );

    // Tickets people have cannot be taken away, nor made fewer than are booked.
    let mut less = plan.clone();
    less["types"].as_array_mut().unwrap().remove(1);
    assert!(field(&save(&less).await, "types").contains("Switch it off"));
    let mut less = plan.clone();
    less["types"][0]["seats"] = json!(2);
    let few = save(&less).await;
    assert_eq!(field(&few, "types.0.seats"), "3 are booked already.");
    // More regular ones: the next in line gets one.
    let mut more = plan.clone();
    more["seats"] = json!(8);
    more["types"][0]["seats"] = json!(5);
    ok(save(&more).await);
    let offer = w.mails("waitlist", "r2@x.test").await.pop().unwrap();
    assert!(offer.s("subject").starts_with("A place is free"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_booking_keeps_its_ticket_when_it_moves() {
    let w = World::new().await;
    let (from, t) = w.sale(kinds(), json!({})).await;
    let later = format!("{}T18:00", &iso(now() + 9 * DAY)[..10]);
    // The same names under other ids, the VIP dearer; and one with a single price.
    let types = json!([{ "name": "VIP", "price": 70, "seats": 2 }, { "name": "regular", "price": 20, "seats": 2 }]);
    let (to, there) = w.sale(types, json!({ "start": later })).await;
    let plain = w.open_event(json!({ "start": later, "price": 20 })).await;
    let regular = ok(w.book("a@x.test", wish(&from, &t[0])).await);
    let vip = ok(w.book("b@x.test", wish(&from, &t[1])).await);
    let go = async |b: &Value, event: &str| {
        let k = b["key"].as_str().unwrap();
        w.visit(Method::POST, "/my/move", json!({ "event": event }), k)
            .await
    };
    assert!(field(&go(&vip, &to).await, "event").contains("another price"));
    let moved = ok(go(&regular, &to).await);
    assert_eq!(moved["ticketType"], "regular");
    assert_eq!(
        (w.sold(&from, &t[0]).await, w.sold(&to, &there[1]).await),
        (0, 1)
    );
    // The standard rules allow more than one move.
    let id =
        w.h.records
            .all(ORG, "bookings", &Values::new())
            .await
            .unwrap();
    let id = id.iter().find(|b| b.values["number"] == vip["number"]);
    let id = id.unwrap().id.clone();
    let other = json!({ "event": to, "ticketType": there[1] });
    let step = format!("bookings/bookings/{id}/move");
    let moved = w.post(&step, other).await;
    let v = &moved["record"]["values"];
    assert_eq!(
        (&v["ticketType"], &v["price"]),
        (&json!("regular"), &json!(50.0))
    );
    w.post(&step, json!({ "event": plain })).await;
    assert!(w.values("bookings", &id).await.s("ticketType").is_empty());
    assert_eq!(w.sold(&to, &there[1]).await, 1);
    let unclear = w.boss(Method::POST, &step, json!({ "event": from })).await;
    assert_eq!(unclear.0, 200, "the one that costs the same: {}", unclear.1);
    assert_eq!(w.sold(&from, &t[0]).await, 1);
    w.h.drop().await;
}

#[tokio::test]
async fn every_date_of_a_series_has_the_same_tickets() {
    let w = World::new().await;
    let first = monday();
    let plan = json!({ "title": "Yoga", "start": format!("{first}T18:00"), "minutes": 60, "seats": 8, "types": kinds() });
    let rule = json!({ "every": "week", "interval": 1, "until": add_days(&first, 7) });
    let made = w
        .post(
            "bookings/series",
            json!({ "plan": plan, "rule": rule, "publish": true }),
        )
        .await;
    let id = made["record"]["id"].as_str().unwrap();
    let series = w.get(&format!("bookings/series/{id}")).await;
    let regular = series["plan"]["types"][0]["id"].as_str().unwrap();
    let dates = series["ahead"].as_array().unwrap();
    assert_eq!(dates.len(), 2);
    let nina = w.signed("Nina", NINA).await;
    let order = json!({ "event": dates[0]["id"], "ticketType": regular, "email": "nina@x.test", "accepted": true });
    let b = ok(w.app(&nina, Method::POST, "/book", order).await);
    // The same plan without the ids, as an assistant may write it, with a new price.
    let mut dearer = plan.clone();
    dearer["types"][0]["price"] = json!(25);
    let changed = w
        .boss(Method::PUT, &format!("bookings/series/{id}"), dearer)
        .await;
    assert_eq!(ok(changed)["changed"], 2);
    let path = format!("/events/{}", dates[1]["id"].as_str().unwrap());
    let page = w.see(&path).await;
    assert_eq!(page["types"][0]["id"], json!(regular));
    assert_eq!(page["price"], json!(25.0));
    // The other date is offered to move to, with what is left of that ticket.
    let screen = format!("move/{}", b["id"].as_str().unwrap());
    let shown = w.screen(&nina, &screen).await;
    assert!(shown.contains("3 places left"), "{shown}");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_app_sells_each_type() {
    let w = World::new().await;
    let (e, t) = w.sale(kinds(), json!({ "payment": "before" })).await;
    let (nina, omar) = (w.signed("Nina", NINA).await, w.signed("Omar", OMAR).await);
    let route = format!("event/{e}");
    assert!(w.screen(&nina, "home").await.contains("From "));
    let shown = w.screen(&nina, &route).await;
    for part in ["Front row", "1 left", "3 left", "book.ticketType"] {
        assert!(shown.contains(part), "{part} in {shown}");
    }
    assert!(!shown.contains("Crew"), "{shown}");
    let order = |ticket: &str, email: &str| json!({ "event": e, "ticketType": ticket, "guests": "1", "email": email, "accepted": true });
    let b = ok(w
        .app(&nina, Method::POST, "/book", order(&t[1], "nina@x.test"))
        .await);
    assert_eq!(
        (&b["ticketType"], &b["owed"]),
        (&json!("VIP"), &json!(50.0))
    );
    assert!(
        w.screen(&nina, b["route"].as_str().unwrap())
            .await
            .contains("VIP")
    );
    let shown = w.screen(&omar, &route).await;
    assert!(shown.contains("Sold out"), "{shown}");
    assert!(shown.contains("Join the waiting list"), "{shown}");
    let (ticket, code) = w.mail_code(&omar, "wait", &e, "omar@x.test").await;
    let form = w.screen(&omar, &format!("wait/{e}/{ticket}")).await;
    assert!(form.contains(&t[1]) && !form.contains(&t[2]), "{form}");
    let on =
        json!({ "event": e, "ticket": ticket, "code": code, "guests": "1", "ticketType": t[1] });
    ok(w.app(&omar, Method::POST, "/wait", on).await);
    let shown = w.screen(&omar, &route).await;
    assert!(shown.contains("waiting list for VIP"), "{shown}");
    let off = format!("/bookings/{}/cancel", b["id"].as_str().unwrap());
    ok(w.app(&nina, Method::POST, &off, json!({})).await);
    // Kept for Omar: his form has that ticket only, and it uses his offer up.
    let shown = w.screen(&omar, &route).await;
    assert!(shown.contains("A place is kept for you"), "{shown}");
    assert!(!shown.contains(&t[0]), "{shown}");
    let mine = ok(w
        .app(&omar, Method::POST, "/book", order(&t[1], "omar@x.test"))
        .await);
    assert_eq!(mine["ticketType"], "VIP");
    let list = w.get(&format!("bookings/events/{e}")).await["waitlist"].clone();
    assert_eq!(
        (&list[0]["status"], &list[0]["ticketType"]),
        (&json!("booked"), &json!("VIP"))
    );

    // With every type switched off nothing can be booked.
    let page = w.get(&format!("bookings/events/{e}")).await;
    let mut plan = page["plan"].clone();
    for t in plan["types"].as_array_mut().unwrap() {
        t["on"] = json!(false);
    }
    let body = json!({ "version": page["record"]["version"], "plan": plan });
    ok(w.boss(Method::PUT, &format!("bookings/events/{e}"), body)
        .await);
    assert_eq!(w.see(&format!("/events/{e}")).await["open"], false);
    assert!(w.screen(&nina, &route).await.contains("has closed"));
    w.h.drop().await;
}
