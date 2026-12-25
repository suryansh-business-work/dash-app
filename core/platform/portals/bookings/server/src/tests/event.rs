use super::*;
use futures::future::join_all;

/// Checks in with a code from the tickets of a booking.
async fn codes(w: &World, booking: &str) -> Vec<String> {
    let full = w.get(&format!("bookings/bookings/{booking}")).await;
    let guests = full["guests"].as_array().unwrap();
    guests
        .iter()
        .map(|g| g["code"].as_str().unwrap().to_owned())
        .collect()
}

async fn booking_id(w: &World, number: &Value) -> String {
    let all =
        w.h.records
            .all(ORG, "bookings", &Values::new())
            .await
            .unwrap();
    all.into_iter()
        .find(|b| b.values["number"] == *number)
        .unwrap()
        .id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_place_goes_to_one_and_the_next_waits() {
    let w = World::new().await;
    let e = w.open_event(json!({ "seats": 3, "maxGuests": 2 })).await;
    let mut proofs = Vec::new();
    for i in 0..8 {
        proofs.push(w.proof(&format!("p{i}@x.test")).await);
    }
    let all = join_all(proofs.iter().map(|proof| {
        let wish =
            json!({ "event": e, "name": "P", "guests": 1, "accepted": true, "proof": proof });
        w.visit(Method::POST, "/book", wish, "")
    }))
    .await;
    let won: Vec<&Value> = all.iter().filter(|a| a.0 == 200).map(|a| &a.1).collect();
    assert_eq!(won.len(), 3, "{all:?}");
    assert_eq!(w.values("events", &e).await.n("booked"), 3);

    let proof = w.proof("late@x.test").await;
    let wish = json!({ "event": e, "name": "Late", "guests": 1, "proof": proof, "accepted": true });
    let full = w.visit(Method::POST, "/book", wish.clone(), "").await;
    assert_eq!((full.0.as_u16(), &full.1["left"]), (409, &json!(0)));
    assert_eq!(
        ok(w.visit(Method::POST, "/wait", wish.clone(), "").await)["place"],
        1
    );
    assert_eq!(
        ok(w.visit(Method::POST, "/wait", wish, "").await)["place"],
        1,
        "once is enough"
    );
    let second = json!({ "event": e, "name": "Second", "guests": 2, "proof": w.proof("second@x.test").await });
    assert_eq!(
        ok(w.visit(Method::POST, "/wait", second, "").await)["place"],
        2
    );

    // One goes: the first in line is offered the place, and nobody else can have it.
    ok(w.visit(
        Method::POST,
        "/my/cancel",
        json!({}),
        won[0]["key"].as_str().unwrap(),
    )
    .await);
    let offer = w.mails("waitlist", "late@x.test").await.pop().unwrap();
    assert!(offer.s("subject").starts_with("A place is free"));
    assert_eq!(w.see(&format!("/events/{e}")).await["left"], 0);
    let quick = w.book("quick@x.test", json!({ "event": e })).await;
    assert_eq!(quick.0, 409);
    let k = key(&offer);
    let shown = ok(w.visit(Method::GET, "/offer", Value::Null, &k).await);
    assert_eq!((&shown["event"], &shown["guests"]), (&json!(e), &json!(1)));
    let taken = json!({ "event": e, "name": "Late", "guests": 1, "offer": k, "accepted": true });
    assert_eq!(
        ok(w.visit(Method::POST, "/book", taken.clone(), "").await)["email"],
        "late@x.test"
    );
    assert_eq!(
        w.visit(Method::POST, "/book", taken, "").await.0,
        409,
        "an offer works once"
    );
    assert_eq!(w.values("events", &e).await.n("waiting"), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn an_offer_that_runs_out_goes_to_the_next() {
    let w = World::new().await;
    let e = w.open_event(json!({ "seats": 1, "maxGuests": 1 })).await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    for who in ["b@x.test", "c@x.test"] {
        let wish = json!({ "event": e, "name": "W", "guests": 1, "proof": w.proof(who).await });
        ok(w.visit(Method::POST, "/wait", wish, "").await);
    }
    ok(w.visit(
        Method::POST,
        "/my/cancel",
        json!({}),
        mine["key"].as_str().unwrap(),
    )
    .await);
    let list =
        w.h.records
            .all(ORG, "waitlist", &Values::new())
            .await
            .unwrap();
    assert_eq!(list[0].values.s("status"), "offered");
    w.set(
        "waitlist",
        &list[0].id,
        doc! { "values.offeredUntil": iso(now() - 1000) },
    )
    .await;
    w.tick().await;
    assert_eq!(
        w.values("waitlist", &list[0].id).await.s("status"),
        "expired"
    );
    assert_eq!(
        w.values("waitlist", &list[1].id).await.s("status"),
        "offered"
    );
    let late = key(&w.mails("waitlist", "b@x.test").await.pop().unwrap());
    let late = w.visit(Method::GET, "/offer", Value::Null, &late).await;
    assert!(late.1["error"].as_str().unwrap().contains("run out"));
    // The team takes the second one off the list: the place is free for everybody.
    w.post(
        &format!("bookings/waitlist/{}/leave", list[1].id),
        json!({}),
    )
    .await;
    assert_eq!(w.see(&format!("/events/{e}")).await["left"], 1);
    let free = json!({ "event": e, "name": "W", "guests": 1, "proof": w.proof("d@x.test").await });
    assert!(
        w.visit(Method::POST, "/wait", free, "").await.1["error"]
            .as_str()
            .unwrap()
            .contains("Book it now")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_event_takes_its_leader_and_room() {
    let w = World::new().await;
    let ana = w.person("Ana").await;
    let hall = w
        .add(
            "resources",
            json!({ "name": "Hall", "kind": "room", "seats": 10 }),
        )
        .await;
    let day = monday();
    let start = format!("{day}T10:00");
    let of = json!({ "start": start, "leader": ana, "room": hall, "seats": 10 });
    let e = w.open_event(of.clone()).await;
    let cut = w.service("Haircut", json!({}), &[&ana]).await;
    let free = w.free(&cut, &day).await;
    assert!(
        !free.contains(&"10:00".into())
            && !free.contains(&"11:00".into())
            && free.contains(&"12:00".into()),
        "{free:?}"
    );
    let same = w.event(of).await;
    let busy = w
        .boss(
            Method::POST,
            &format!("bookings/events/{same}/publish"),
            json!({}),
        )
        .await;
    assert!(
        busy.1["error"]
            .as_str()
            .unwrap()
            .contains("is already booked"),
        "{}",
        busy.1
    );
    let many = w
        .boss(
            Method::POST,
            "bookings/events",
            json!({ "title": "Big", "start": start, "minutes": 60, "seats": 11, "room": hall }),
        )
        .await;
    assert!(field(&many, "seats").contains("for 10 people"));
    let odd = w
        .boss(
            Method::POST,
            "bookings/events",
            json!({ "title": "Odd", "start": "soon", "minutes": 60, "seats": 1 }),
        )
        .await;
    assert!(field(&odd, "start").contains("2027-03-28T18:30"));
    let wrong = w
        .boss(
            Method::POST,
            "bookings/events",
            json!({ "title": "Odd", "start": start, "minutes": 60, "seats": 1, "leader": hall }),
        )
        .await;
    assert!(field(&wrong, "leader").contains("team"));
    let gone = w
        .boss(
            Method::POST,
            &format!("bookings/events/{e}/cancel"),
            json!({}),
        )
        .await;
    ok(gone);
    w.post(&format!("bookings/events/{same}/publish"), json!({}))
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_new_time_moves_everybody_and_lets_them_out_for_free() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "payment": "before", "price": 30 }))
        .await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let id = booking_id(&w, &mine["number"]).await;
    w.post(
        &format!("bookings/bookings/{id}/pay"),
        json!({ "amount": 30, "method": "cash" }),
    )
    .await;
    let shown = w.get(&format!("bookings/events/{e}")).await;
    let mut plan = shown["plan"].clone();
    let start = format!("{}T20:00", &iso(now() + 4 * DAY)[..10]);
    plan["start"] = json!(start);
    let version = shown["record"]["version"].as_i64().unwrap();
    let stale = w
        .boss(
            Method::PUT,
            &format!("bookings/events/{e}"),
            json!({ "version": version - 1, "plan": plan }),
        )
        .await;
    assert_eq!(stale.0, 409);
    ok(w.boss(
        Method::PUT,
        &format!("bookings/events/{e}"),
        json!({ "version": version, "plan": plan }),
    )
    .await);
    let news = w.mails("moved", "a@x.test").await.pop().unwrap();
    assert!(news.s("body").contains("all your money back"));
    let now_at = ok(w.visit(Method::GET, "/my", Value::Null, &key(&news)).await);
    assert_eq!(now_at["startsAt"], json!(w.at(&start[..10], "20:00").await));
    assert_eq!(now_at["back"], 30.0);
    let mut small = plan.clone();
    small["seats"] = json!(0);
    let small = w
        .boss(
            Method::PUT,
            &format!("bookings/events/{e}"),
            json!({ "version": version + 1, "plan": small }),
        )
        .await;
    assert_eq!(small.0, 422);
    w.h.drop().await;
}

#[tokio::test]
async fn too_few_people_call_it_off_by_itself() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "minGuests": 3, "closesHours": 24 }))
        .await;
    let fine = w
        .open_event(json!({ "title": "Full house", "minGuests": 1, "closesHours": 24 }))
        .await;
    ok(w.book("a@x.test", json!({ "event": e })).await);
    ok(w.book("b@x.test", json!({ "event": fine })).await);
    let risk = w.get("bookings/today").await;
    assert_eq!(risk["atRisk"][0]["id"], json!(e));
    assert_eq!(
        (&risk["atRisk"][0]["missing"], &risk["atRisk"][0]["held"]),
        (&json!(2), &json!(0.0))
    );
    for id in [&e, &fine] {
        w.set("events", id, doc! { "values.closesAt": iso(now() - 1000) })
            .await;
    }
    w.tick().await;
    let v = w.values("events", &e).await;
    assert_eq!(
        (v.s("status"), v.s("cancelReason"), v.n("booked")),
        ("cancelled", "too-few", 0)
    );
    assert_eq!(w.values("events", &fine).await.s("status"), "published");
    let told = w.mails("cancelled", "a@x.test").await.pop().unwrap();
    assert!(told.s("body").contains("Too few people"));
    // It can be opened again.
    w.set("events", &e, doc! { "values.closesAt": iso(now() + DAY) })
        .await;
    let again = w
        .post(&format!("bookings/events/{e}/publish"), json!({}))
        .await;
    assert_eq!(again["record"]["values"]["status"], "published");
    let closed = w
        .boss(
            Method::POST,
            &format!("bookings/events/{fine}/publish"),
            json!({}),
        )
        .await;
    assert_eq!(closed.0, 409);
    let late = w.book("c@x.test", json!({ "event": fine })).await;
    assert!(late.1["error"].as_str().unwrap().contains("has closed"));
    w.h.drop().await;
}

#[tokio::test]
async fn tickets_are_checked_at_the_door() {
    let w = World::new().await;
    let e = w.open_event(json!({})).await;
    let other = w.open_event(json!({ "title": "Other evening" })).await;
    let mine = ok(w
        .book(
            "a@x.test",
            json!({ "event": e, "guests": 2, "names": ["", "Omar"] }),
        )
        .await);
    let none = ok(w.book("b@x.test", json!({ "event": e })).await);
    let id = booking_id(&w, &mine["number"]).await;
    assert_eq!(mine["guests"][1]["name"], "Omar");
    assert_eq!(mine["guests"][0]["qr"].as_array().unwrap().len(), 21);
    let all = codes(&w, &id).await;
    let scan = |code: &str, event: &str| {
        let body = json!({ "code": code, "event": event });
        async { w.hand(Method::POST, "bookings/check-in", body).await }
    };
    assert_eq!(scan("ABC", "").await.0, 422);
    assert_eq!(scan("ABCDEFGHJKLMNPQR", "").await.0, 404);
    let early = scan(&all[0], &e).await;
    assert!(
        early.1["error"]
            .as_str()
            .unwrap()
            .starts_with("This ticket is for"),
        "{}",
        early.1
    );
    // Now it is today.
    let hour = crate::cx::HOUR;
    for (module, id) in [
        ("events", &e),
        ("bookings", &id),
        ("bookings", &booking_id(&w, &none["number"]).await),
    ] {
        w.set(
            module,
            id,
            doc! { "values.startsAt": iso(now() - 3 * hour), "values.endsAt": iso(now() + hour) },
        )
        .await;
    }
    let wrong = scan(&all[0], &other).await;
    assert!(
        wrong.1["error"]
            .as_str()
            .unwrap()
            .contains("Pottery evening")
    );
    let first = ok(scan(&all[0].to_lowercase(), &e).await);
    assert_eq!(
        (&first["came"], &first["of"], &first["name"]),
        (&json!(1), &json!(2), &json!("Nina"))
    );
    let twice = scan(&all[0], &e).await;
    assert!(twice.0 == 409 && twice.1["cameAt"].is_string());
    w.post(
        &format!("bookings/bookings/{id}/came"),
        json!({ "guest": 1, "came": true }),
    )
    .await;
    assert_eq!(w.values("events", &e).await.n("attended"), 2);
    w.post(
        &format!("bookings/bookings/{id}/came"),
        json!({ "guest": 1, "came": false }),
    )
    .await;
    assert_eq!(
        w.boss(
            Method::POST,
            &format!("bookings/bookings/{id}/came"),
            json!({ "guest": 7 })
        )
        .await
        .0,
        404
    );
    let done = w
        .post(&format!("bookings/events/{e}/complete"), json!({}))
        .await;
    assert_eq!(done["record"]["values"]["status"], "completed");
    let by = |n: &Value| {
        done["bookings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["number"] == *n)
            .unwrap()["status"]
            .clone()
    };
    assert_eq!(
        (by(&mine["number"]), by(&none["number"])),
        (json!("completed"), json!("no-show"))
    );
    let soon = w
        .boss(
            Method::POST,
            &format!("bookings/events/{other}/complete"),
            json!({}),
        )
        .await;
    assert_eq!(soon.0, 409);
    w.h.drop().await;
}

#[tokio::test]
async fn a_tick_while_booking_brings_news_of_new_events() {
    let w = World::new().await;
    let e = w.open_event(json!({ "seats": 5 })).await;
    ok(w.book("a@x.test", json!({ "event": e, "news": true }))
        .await);
    ok(w.book("b@x.test", json!({ "event": e })).await);
    w.open_event(json!({ "title": "Another" })).await;
    assert_eq!(w.mails("interest", "a@x.test").await.len(), 1);
    assert_eq!(w.mails("interest", "b@x.test").await.len(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn people_who_follow_hear_of_new_events_until_they_stop() {
    let w = World::new().await;
    let later = w.event(json!({ "category": "workshop" })).await;
    let proof = w.proof("fan@x.test").await;
    for wish in [
        json!({ "category": "workshop" }),
        json!({ "category": "workshop" }),
        json!({}),
    ] {
        let mut body = json!({ "proof": proof, "name": "Fan" });
        body.as_object_mut().unwrap().extend(values(wish));
        ok(w.visit(Method::POST, "/follow", body, "").await);
    }
    let odd = w
        .visit(
            Method::POST,
            "/follow",
            json!({ "proof": proof, "category": "nope" }),
            "",
        )
        .await;
    assert!(field(&odd, "category").contains("options"));
    let fans =
        w.h.records
            .all(ORG, "interests", &Values::new())
            .await
            .unwrap();
    assert_eq!(fans.len(), 2, "the same wish once");
    w.post(&format!("bookings/events/{later}/publish"), json!({}))
        .await;
    let news = w.mails("interest", "fan@x.test").await;
    assert_eq!(news.len(), 1, "one message although two wishes fit");
    ok(w.visit(
        Method::POST,
        "/follow",
        json!({ "proof": proof, "event": later }),
        "",
    )
    .await);
    assert_eq!(w.values("events", &later).await.n("interested"), 1);
    // The stop link ends all of it.
    let stop = news[0].s("body").split("stop#").nth(1).unwrap()[..48].to_owned();
    ok(w.visit(Method::POST, "/unfollow", json!({}), &stop).await);
    assert_eq!(
        w.visit(Method::POST, "/unfollow", json!({}), "nothing")
            .await
            .0,
        404
    );
    w.open_event(json!({ "title": "Another", "category": "workshop" }))
        .await;
    assert_eq!(w.mails("interest", "fan@x.test").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn events_are_copied_and_listed() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "category": "class", "description": "Clay and wine" }))
        .await;
    let start = format!("{}T18:00", &iso(now() + 30 * DAY)[..10]);
    let copy = w
        .post(
            &format!("bookings/events/{e}/copy"),
            json!({ "start": start }),
        )
        .await;
    assert_eq!(
        (&copy["record"]["values"]["status"], &copy["plan"]["seats"]),
        (&json!("draft"), &json!(5))
    );
    let copy = copy["record"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        w.visit(Method::GET, &format!("/events/{copy}"), Value::Null, "")
            .await
            .0,
        404,
        "a draft is nobody's business"
    );
    assert_eq!(w.see("/events").await["total"], 1);
    w.post(&format!("bookings/events/{copy}/publish"), json!({}))
        .await;
    assert_eq!(w.see("/events").await["total"], 2);
    for (q, n) in [
        ("q=CLAY", 2),
        ("q=beer", 0),
        ("category=class", 2),
        ("category=trip", 0),
        ("place=x", 0),
    ] {
        assert_eq!(w.see(&format!("/events?{q}")).await["total"], n, "{q}");
    }
    let from = &iso(now() + 20 * DAY)[..10];
    assert_eq!(w.see(&format!("/events?from={from}")).await["total"], 1);
    assert_eq!(w.see(&format!("/events?until={from}")).await["total"], 1);
    let hidden = w
        .open_event(json!({ "title": "Inside", "public": false }))
        .await;
    assert_eq!(
        w.visit(Method::GET, &format!("/events/{hidden}"), Value::Null, "")
            .await
            .0,
        404
    );
    // From one event to another of the same price.
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let k = mine["key"].as_str().unwrap();
    let moved = ok(w
        .visit(Method::POST, "/my/move", json!({ "event": copy }), k)
        .await);
    assert_eq!(moved["event"], json!(copy));
    assert_eq!(
        (
            w.values("events", &e).await.n("booked"),
            w.values("events", &copy).await.n("booked")
        ),
        (0, 1)
    );
    let dear = w.open_event(json!({ "title": "Dear", "price": 99 })).await;
    let no = w
        .visit(Method::POST, "/my/move", json!({ "event": dear }), k)
        .await;
    assert!(field(&no, "event").contains("another price"));
    assert_eq!(
        w.visit(Method::POST, "/my/move", json!({ "event": copy }), k)
            .await
            .0,
        422
    );
    w.h.drop().await;
}

#[tokio::test]
async fn repeating_events_are_added_ahead() {
    let w = World::new().await;
    let first = monday();
    w.add(
        "holidays",
        json!({ "name": "Closed", "from": add_days(&first, 7) }),
    )
    .await;
    let ana = w.person("Ana").await;
    let plan = json!({ "title": "Monday yoga", "start": format!("{first}T18:00"), "minutes": 60, "seats": 8, "leader": ana });
    let new = |plan: &Value, rule: Value| json!({ "plan": plan, "rule": rule, "publish": true });
    let weekly = json!({ "every": "week", "interval": 1, "weekdays": ["mon"], "until": add_days(&first, 21) });
    let made = w.post("bookings/series", new(&plan, weekly.clone())).await;
    assert_eq!(made["record"]["values"]["made"], 3, "{made}");
    assert_eq!(
        made["skipped"],
        json!([format!("{}: holiday", add_days(&first, 7))])
    );
    assert_eq!(
        made["record"]["values"]["active"], false,
        "its last day is in reach"
    );
    let id = made["record"]["id"].as_str().unwrap().to_owned();
    let all =
        w.h.records
            .all(ORG, "events", &Values::new())
            .await
            .unwrap();
    assert!(
        all.iter()
            .all(|e| e.values.s("status") == "published" && e.values.s("series") == id)
    );
    let one = w.see(&format!("/events/{}", all[0].id)).await;
    assert_eq!(one["otherDates"].as_array().unwrap().len(), 2);
    // Somebody who booked one of them hears of the new hour.
    ok(w.book("a@x.test", json!({ "event": all[1].id })).await);
    let mut later = plan.clone();
    later["start"] = json!(format!("{first}T19:30"));
    later["title"] = json!("Monday yoga flow");
    let changed = ok(w
        .boss(Method::PUT, &format!("bookings/series/{id}"), later)
        .await);
    assert_eq!(changed["changed"], 3);
    let page = w.get(&format!("bookings/series/{id}")).await;
    assert_eq!(
        (
            &page["plan"]["title"],
            page["ahead"].as_array().unwrap().len()
        ),
        (&json!("Monday yoga flow"), 3)
    );
    assert_eq!(w.mails("moved", "a@x.test").await.len(), 1);
    assert_eq!(
        w.see(&format!("/events/{}", all[0].id)).await["startsAt"],
        json!(w.at(&first, "19:30").await)
    );
    // The same leader at the same time: the event is there, but closed for the team to look at.
    let clash = w.post("bookings/series", new(&json!({ "title": "Clash", "start": format!("{first}T19:00"), "minutes": 60, "seats": 2, "leader": ana }), weekly)).await;
    assert!(
        clash["skipped"][0]
            .as_str()
            .unwrap()
            .contains("Ana is already booked"),
        "{clash}"
    );
    let open = json!({ "every": "day", "interval": 1 });
    let endless = w.post("bookings/series", new(&json!({ "title": "Daily", "start": format!("{first}T07:00"), "minutes": 30, "seats": 2 }), open)).await;
    let id = endless["record"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        endless["record"]["values"]["made"], 60,
        "61 days, one of them a holiday"
    );
    w.tick().await;
    assert_eq!(w.values("series", &id).await.n("made"), 60, "nothing twice");
    let ended = w
        .post(&format!("bookings/series/{id}/stop"), json!({}))
        .await;
    assert_eq!(ended["record"]["values"]["active"], false);
    assert_eq!(
        w.boss(
            Method::POST,
            &format!("bookings/series/{id}/stop"),
            json!({})
        )
        .await
        .0,
        409
    );
    let bad = w
        .boss(
            Method::POST,
            "bookings/series",
            new(&plan, json!({ "every": "year", "interval": 1 })),
        )
        .await;
    assert!(field(&bad, "every").contains("options"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_small_event_shows_the_money_that_would_go_back() {
    let w = World::new().await;
    let e = w
        .open_event(json!({ "payment": "before", "price": 30, "minGuests": 3, "cost": 100.5 }))
        .await;
    let mine = ok(w.book("a@x.test", json!({ "event": e })).await);
    let id = booking_id(&w, &mine["number"]).await;
    w.post(
        &format!("bookings/bookings/{id}/pay"),
        json!({ "amount": 30, "method": "cash" }),
    )
    .await;
    ok(w.book("b@x.test", json!({ "event": e })).await);
    let day = w.get("bookings/today").await;
    let one = &day["atRisk"][0];
    assert_eq!((&one["missing"], &one["held"]), (&json!(1), &json!(30.0)));
    assert_eq!(
        (&one["cost"], &one["shortfall"]),
        (&json!(100.5), &json!(40.5)),
        "both bookings count, paid or not"
    );
    // What it costs is the team's to know: no page, no other portal and no screen says it.
    assert_eq!(w.values("events", &e).await.cents("cost"), 10_050);
    let page = w.see(&format!("/events/{e}")).await;
    assert!(!page.to_string().contains("100.5"), "{page}");
    let told = w.h.told("bookings.events.created").await;
    assert!(!json!(told).to_string().contains("100.5"));
    let below = w
        .boss(
            Method::POST,
            "bookings/events",
            json!({ "title": "X", "start": format!("{}T10:00", monday()), "minutes": 60, "seats": 5, "cost": -1 }),
        )
        .await;
    assert!(field(&below, "cost").contains("from 0"));
    assert_eq!(day["heldAtRisk"], json!(30.0));
    w.h.drop().await;
}

#[tokio::test]
async fn an_event_that_opens_again_tells_whom_its_call_off_cancelled() {
    let w = World::new().await;
    let e = w.open_event(json!({ "minGuests": 0 })).await;
    let gone = ok(w.book("gone@x.test", json!({ "event": e })).await);
    ok(w.book("a@x.test", json!({ "event": e })).await);
    // Whoever cancelled by themselves before the call-off is not asked to come back.
    ok(w.visit(
        Method::POST,
        "/my/cancel",
        json!({}),
        gone["key"].as_str().unwrap(),
    )
    .await);
    let off = w
        .boss(
            Method::POST,
            &format!("bookings/events/{e}/cancel"),
            json!({}),
        )
        .await;
    ok(off);
    assert!(w.mails("interest", "a@x.test").await.is_empty());
    w.post(&format!("bookings/events/{e}/publish"), json!({}))
        .await;
    let back = w.mails("interest", "a@x.test").await;
    assert_eq!(back.len(), 1);
    assert!(back[0].s("subject").starts_with("Back on:"));
    assert!(w.mails("interest", "gone@x.test").await.is_empty());
    // Closing and opening it once more tells nobody twice.
    let off = w
        .boss(
            Method::POST,
            &format!("bookings/events/{e}/cancel"),
            json!({}),
        )
        .await;
    ok(off);
    w.post(&format!("bookings/events/{e}/publish"), json!({}))
        .await;
    assert_eq!(w.mails("interest", "a@x.test").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn one_message_goes_to_everybody_who_booked() {
    let w = World::new().await;
    let id = w.open_event(json!({})).await;
    let path = format!("bookings/events/{id}/say");
    let say = |text: &str| json!({ "text": text });
    let none = w.hand(Method::POST, &path, say("Hello")).await;
    assert_eq!(none.0, 409, "{}", none.1);
    assert_eq!(
        field(&w.hand(Method::POST, &path, say("  ")).await, "text"),
        "Write a message."
    );
    let mut keys = Vec::new();
    for who in ["a@x.test", "b@x.test", "gone@x.test"] {
        let made = ok(w.book(who, json!({ "event": id })).await);
        keys.push(made["key"].as_str().unwrap().to_owned());
    }
    ok(w.visit(Method::POST, "/my/cancel", json!({}), &keys[2])
        .await);
    let words = "The door is at the back.\nBring an apron.";
    let after = ok(w.hand(Method::POST, &path, say(words)).await);
    assert_eq!(
        (
            &after["said"][0]["to"],
            &after["said"][0]["by"],
            &after["said"][0]["text"]
        ),
        (&json!(2), &json!(HAND), &json!(words))
    );
    for who in ["a@x.test", "b@x.test"] {
        let mail = w.mails("message", who).await;
        assert_eq!(mail.len(), 1, "{who}");
        assert!(mail[0].s("body").contains("The door is at the back."));
        assert!(mail[0].on("secret"), "it has a private link");
    }
    assert!(w.mails("message", "gone@x.test").await.is_empty());
    // It is in the conversation of the booking, where they can answer.
    let mine = ok(w.visit(Method::GET, "/my", Value::Null, &keys[0]).await);
    assert_eq!(mine["talk"][0]["text"], words);
    // A second click sends nothing.
    assert_eq!(w.hand(Method::POST, &path, say(words)).await.0, 409);
    assert_eq!(w.mails("message", "a@x.test").await.len(), 1);

    // Somebody whose conversation is full is told to the team; the others get theirs.
    let full = w.get(&format!("bookings/events/{id}")).await["bookings"][0]["id"].clone();
    let talk = w.h.records.db.collection::<Document>(crate::door::TALK);
    let rows = (0..500)
        .map(|n| doc! { "_id": format!("t{n}"), "orgId": ORG, "booking": full.as_str().unwrap() });
    talk.insert_many(rows).await.unwrap();
    let part = w.hand(Method::POST, &path, say("We start late.")).await;
    assert_eq!(part.0, 409);
    assert!(part.1.to_string().contains("Not everybody"), "{}", part.1);
    assert_eq!(w.mails("message", "b@x.test").await.len(), 2);
    w.h.drop().await;
}
