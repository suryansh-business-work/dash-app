use super::*;
use portal_engine::events::Envelope;

#[tokio::test]
async fn members_work_and_bosses_decide() {
    let w = World::new().await;
    let facts = ok(w.hand(Method::GET, "bookings/settings", Value::Null).await);
    assert_eq!(facts["canEdit"], false);
    let mut mine = facts.clone();
    for extra in ["usedName", "usedZone", "address", "canEdit"] {
        mine.as_object_mut().unwrap().remove(extra);
    }
    assert_eq!(
        w.hand(Method::PUT, "bookings/settings", mine.clone())
            .await
            .0,
        403
    );
    mine["timeZone"] = json!("Mars/Base");
    assert!(
        !field(
            &w.boss(Method::PUT, "bookings/settings", mine.clone()).await,
            "timeZone"
        )
        .is_empty()
    );
    mine["timeZone"] = json!("Europe/Lisbon");
    mine["version"] = json!(0);
    assert_eq!(
        w.boss(Method::PUT, "bookings/settings", mine).await.0,
        409,
        "somebody else saved"
    );

    let e = w.open_event(json!({})).await;
    assert_eq!(
        w.hand(
            Method::POST,
            &format!("bookings/events/{e}/cancel"),
            json!({})
        )
        .await
        .0,
        403
    );
    for (module, v) in [
        (
            "price-rules",
            json!({ "name": "Free", "change": "set", "amount": 0 }),
        ),
        (
            "policies",
            json!({ "name": "Soft", "fullHours": 1, "changeHours": 1, "moves": 9 }),
        ),
        ("coupons", json!({ "code": "FREE", "discountPct": 100 })),
    ] {
        let no = w
            .hand(Method::POST, &format!("m/{module}"), json!({ "values": v }))
            .await;
        assert_eq!(no.0, 403, "{module}");
    }
    // Nobody from another organization, and nobody without a session.
    let other = sso("x@other.test", false);
    for path in [
        "today",
        "settings",
        "hours/common",
        &format!("events/{e}"),
        "calendar?from=2027-01-01&until=2027-01-02",
    ] {
        let path = format!("bookings/{path}");
        assert_eq!(
            w.as_one(&other, Method::GET, &path, Value::Null).await.0,
            403,
            "{path}"
        );
        assert_eq!(
            w.h.get(&format!("/api/o/{ORG}/{path}")).await.0,
            401,
            "{path}"
        );
    }
    let there =
        w.h.call(
            Method::GET,
            &format!("/api/o/other/bookings/events/{e}"),
            None,
            Some(&other),
        )
        .await;
    assert_eq!(there.0, 404, "another organization's event does not exist");
    // Bookings and events only change through their own steps.
    let by_hand = w
        .boss(
            Method::POST,
            "m/bookings",
            json!({ "values": { "name": "x" } }),
        )
        .await;
    assert!(by_hand.0.is_client_error());
    w.h.drop().await;
}

#[tokio::test]
async fn the_desk_books_for_people() {
    let w = World::new().await;
    let ana = w.person("Ana").await;
    let cut = w.service("Haircut", json!({ "payment": "before", "approval": true, "noticeHours": 2000, "questions": "Hair?*" }), &[&ana]).await;
    let start = w.at(&monday(), "10:00").await;
    let wish = |more: Value| {
        let mut v = json!({ "service": cut, "start": start, "name": "Walk-in", "email": "walk@x.test", "guests": 1 });
        v.as_object_mut().unwrap().extend(values(more));
        v
    };
    let post = |body: Value| async { w.hand(Method::POST, "bookings/book", body).await };
    assert!(!field(&post(wish(json!({ "start": "" }))).await, "start").is_empty());
    assert!(!field(&post(wish(json!({ "email": "walk" }))).await, "email").is_empty());
    let quote = ok(w
        .hand(Method::POST, "bookings/quote", wish(json!({})))
        .await);
    assert_eq!(quote["total"], 40.0);
    let made = ok(post(wish(json!({}))).await);
    let v = &made["record"]["values"];
    assert_eq!(
        (&v["status"], &v["resource"]),
        (&json!("confirmed"), &json!(ana)),
        "the team needs no notice and no answers"
    );
    let id = made["record"]["id"].as_str().unwrap().to_owned();
    assert_eq!(w.mails("booked", "walk@x.test").await.len(), 1);
    assert_eq!(
        post(wish(json!({ "email": "b@x.test" }))).await.0,
        409,
        "the team cannot book a person twice either"
    );
    let clash = post(wish(json!({ "overlapOk": true }))).await;
    assert_eq!(clash.0, 409);

    let edit = json!({ "name": "Walter", "phone": "+351912345678", "teamNote": "Regular", "names": ["Walter"] });
    let edited = w
        .hand(Method::PUT, &format!("bookings/bookings/{id}"), edit)
        .await;
    assert_eq!(ok(edited)["record"]["values"]["name"], "Walter");
    let day = monday();
    let seen = w
        .get(&format!(
            "bookings/calendar?from={day}&until={day}&resource={ana}"
        ))
        .await;
    assert_eq!(
        (
            seen["visits"].as_array().unwrap().len(),
            &seen["visits"][0]["name"]
        ),
        (1, &json!("Walter"))
    );
    assert!(
        !field(
            &w.boss(
                Method::GET,
                &format!("bookings/calendar?from={day}&until=2031-01-01"),
                Value::Null
            )
            .await,
            "until"
        )
        .is_empty()
    );
    let path = |step: &str| format!("bookings/bookings/{id}/{step}");
    assert!(
        !field(
            &w.boss(Method::POST, &path("finish"), json!({})).await,
            "came"
        )
        .is_empty()
    );
    assert_eq!(w.boss(Method::POST, &path("dance"), json!({})).await.0, 404);
    assert!(
        !field(
            &w.boss(Method::POST, &path("move"), json!({})).await,
            "start"
        )
        .is_empty()
    );
    w.post(&path("resend"), json!({})).await;
    assert_eq!(w.mails("booked", "walk@x.test").await.len(), 2);
    let moved = w
        .post(&path("move"), json!({ "start": w.at(&day, "12:00").await }))
        .await;
    assert_eq!(
        moved["record"]["values"]["startsAt"],
        json!(w.at(&day, "12:00").await)
    );
    let pdf =
        w.h.raw(
            Method::GET,
            &format!("/api/o/{ORG}/{}", path("tickets")),
            axum::body::Body::empty(),
            None,
            Some(&sso(BOSS, false)),
        )
        .await;
    assert_eq!(pdf.headers()["content-type"], "application/pdf");
    w.h.drop().await;
}

#[tokio::test]
async fn records_are_checked_before_they_are_kept() {
    let w = World::new().await;
    for (module, v, key) in [
        (
            "services",
            json!({ "name": "A", "duration": 3 }),
            "duration",
        ),
        (
            "services",
            json!({ "name": "A", "duration": 30, "maxGuests": 4 }),
            "maxGuests",
        ),
        (
            "services",
            json!({ "name": "A", "duration": 30, "deposit": 5 }),
            "deposit",
        ),
        (
            "resources",
            json!({ "name": "A", "kind": "room", "seats": 1.5 }),
            "seats",
        ),
        (
            "holidays",
            json!({ "name": "A", "from": "2027-05-02", "until": "2027-05-01" }),
            "until",
        ),
        (
            "policies",
            json!({ "name": "A", "fullHours": 5, "partHours": 9, "partPercent": 10, "changeHours": 1, "moves": 1 }),
            "partHours",
        ),
        (
            "price-rules",
            json!({ "name": "A", "fromTime": "12:00", "untilTime": "11:00", "change": "set", "amount": 1 }),
            "untilTime",
        ),
        (
            "price-rules",
            json!({ "name": "A", "change": "less", "amount": 120 }),
            "amount",
        ),
        (
            "coupons",
            json!({ "code": "MUCH", "discountPct": 120 }),
            "discountPct",
        ),
    ] {
        let said = w
            .boss(Method::POST, &format!("m/{module}"), json!({ "values": v }))
            .await;
        assert!(!field(&said, key).is_empty(), "{module}");
    }
    let used = w
        .add(
            "coupons",
            json!({ "code": "new", "discountPct": 10, "used": 50 }),
        )
        .await;
    assert_eq!(
        w.values("coupons", &used).await.n("used"),
        0,
        "counted, not typed"
    );

    let ana = w.person("Ana").await;
    let cut = w.service("Haircut", json!({}), &[&ana]).await;
    let mine = ok(w
        .book(
            "a@x.test",
            json!({ "service": cut, "start": w.at(&monday(), "10:00").await }),
        )
        .await);
    for path in [format!("m/services/{cut}"), format!("m/resources/{ana}")] {
        assert_eq!(
            w.boss(Method::DELETE, &path, json!({})).await.0,
            409,
            "{path}"
        );
    }
    ok(w.visit(
        Method::POST,
        "/my/cancel",
        json!({}),
        mine["key"].as_str().unwrap(),
    )
    .await);
    ok(
        w.boss(Method::DELETE, &format!("m/resources/{ana}"), json!({}))
            .await,
    );
    w.h.drop().await;
}

#[tokio::test]
async fn hours_and_crews() {
    let w = World::new().await;
    let ana = w.person("Ana").await;
    let common = w.get("bookings/hours/common").await;
    assert_eq!(
        (
            &common["own"],
            common["hours"]["week"].as_array().unwrap().len()
        ),
        (&json!(false), 7)
    );
    assert_eq!(w.get(&format!("bookings/hours/{ana}")).await["own"], true);
    let back = ok(w
        .boss(
            Method::PUT,
            &format!("bookings/hours/{ana}"),
            json!({ "hours": null }),
        )
        .await);
    assert_eq!(back["own"], false);
    assert_eq!(
        w.boss(Method::GET, "bookings/hours/nobody", Value::Null)
            .await
            .0,
        404
    );
    let mut week = vec![json!([]); 7];
    week[1] = json!([{ "from": "09:00", "until": "12:00" }, { "from": "11:00", "until": "13:00" }]);
    let bad = w
        .boss(
            Method::PUT,
            "bookings/hours/common",
            json!({ "hours": { "week": week } }),
        )
        .await;
    assert!(!field(&bad, "week.1").is_empty());

    let cut = w.service("Haircut", json!({}), &[&ana]).await;
    assert_eq!(
        w.get(&format!("bookings/services/{cut}/crew")).await["people"],
        json!([ana])
    );
    let room = w
        .boss(
            Method::PUT,
            &format!("bookings/services/{cut}/crew"),
            json!({ "people": ["nobody"] }),
        )
        .await;
    assert!(room.0.is_client_error());
    let free = w
        .get(&format!(
            "bookings/services/{cut}/slots?from={}&days=1",
            monday()
        ))
        .await;
    assert!(!free["slots"].as_array().unwrap().is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_use_the_same_rules() {
    let w = World::new().await;
    let mut boss = w.h.mcp_as(ORG, BOSS, true).await;
    let names: Vec<String> = boss
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for name in [
        "bookings_today",
        "book_for",
        "create_event",
        "save_booking_settings",
        "set_opening_hours",
        "check_in_ticket",
    ] {
        assert!(names.iter().any(|n| n == name), "{name}");
    }
    let reason = "Asked to";
    let cut = w.service("Haircut", json!({}), &[]).await;
    let free = boss
        .call(
            "free_times",
            json!({ "org": ORG, "service": cut, "from": monday() }),
        )
        .await
        .unwrap();
    let start = free["slots"][0]["start"].clone();
    let made = boss
        .call("book_for", json!({ "org": ORG, "service": cut, "start": start, "name": "Zoe", "email": "zoe@x.test", "guests": 1, "reason": reason }))
        .await
        .unwrap();
    let id = made["record"]["id"].clone();
    assert_eq!(made["record"]["values"]["status"], "confirmed");
    let found = boss
        .call("find_bookings", json!({ "org": ORG, "q": "zoe" }))
        .await
        .unwrap();
    assert_eq!(found["total"], 1);
    let plan = json!({ "org": ORG, "title": "Talk", "start": format!("{}T18:00", monday()), "minutes": 60, "seats": 9, "reason": reason });
    let event = boss.call("create_event", plan).await.unwrap()["record"]["id"].clone();
    let open = boss
        .call(
            "publish_event",
            json!({ "org": ORG, "id": event, "reason": reason }),
        )
        .await
        .unwrap();
    assert_eq!(open["record"]["values"]["status"], "published");
    for open in [false, true] {
        let turn = json!({ "org": ORG, "id": event, "open": open, "reason": reason });
        let after = boss.call("close_event_booking", turn).await.unwrap();
        assert_eq!(after["record"]["values"]["closed"], !open);
    }
    let changes =
        json!({ "org": ORG, "changes": { "name": "Aurora" }, "reason": reason, "confirm": true });
    assert_eq!(
        boss.call("save_booking_settings", changes).await.unwrap()["name"],
        "Aurora"
    );
    let odd = json!({ "org": ORG, "changes": { "nope": 1 }, "reason": reason, "confirm": true });
    assert!(
        boss.call("save_booking_settings", odd)
            .await
            .unwrap_err()
            .contains("no setting")
    );

    // Until an admin allows it, only owners and admins may connect AI apps.
    let everyone = json!({ "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    w.h.send(Envelope::new(
        portal_engine::mcp_access::EVENT,
        "mcp",
        "",
        "",
        0,
        everyone,
    ))
    .await;
    let mut hand = w.h.mcp_as(ORG, HAND, true).await;
    let pay = json!({ "org": ORG, "id": id, "amount": 40, "method": "cash", "reason": reason });
    assert_eq!(
        hand.call("record_booking_payment", pay.clone())
            .await
            .unwrap()["record"]["values"]["payment"],
        "paid"
    );
    let mut back = pay;
    back["confirm"] = json!(true);
    assert!(
        hand.call("record_booking_refund", back)
            .await
            .unwrap_err()
            .contains("owners and admins")
    );
    let all =
        json!({ "org": ORG, "id": event, "text": "Hello", "reason": reason, "confirm": true });
    let told = hand.call("message_event", all).await.unwrap_err();
    assert!(told.contains("Nobody has booked"), "{told}");
    let stop = json!({ "org": ORG, "id": event, "reason": reason, "confirm": true });
    assert!(
        hand.call("cancel_event", stop)
            .await
            .unwrap_err()
            .contains("owners and admins")
    );
    assert!(
        hand.call(
            "cancel_booking",
            json!({ "org": ORG, "id": id, "reason": reason })
        )
        .await
        .is_err(),
        "asks first"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn other_portals_fill_in_holidays_coupons_and_what_became_of_messages() {
    let w = World::new().await;
    let news = |kind: &str, portal: &str, id: &str, v: Value| {
        let data = json!({ "id": id, "title": id, "values": v, "changed": [], "source": null });
        Envelope::new(kind, portal, ORG, &format!("{portal}@events"), 0, data)
    };
    let day = monday();
    w.h.send(news(
        "hr.holidays.created",
        "hr",
        "h1",
        json!({ "name": "Founders day", "date": day, "optional": false }),
    ))
    .await;
    let all =
        w.h.records
            .all(ORG, "holidays", &Values::new())
            .await
            .unwrap();
    assert_eq!((all.len(), all[0].values.s("from")), (1, day.as_str()));
    let cut = w.service("Haircut", json!({}), &[]).await;
    assert!(w.free(&cut, &day).await.is_empty());
    w.h.send(news(
        "hr.holidays.deleted",
        "hr",
        "h1",
        json!({ "name": "Founders day", "date": day, "optional": false }),
    ))
    .await;
    assert!(!w.free(&cut, &day).await.is_empty(), "taken back in HR");
    w.h.drop().await;
}
