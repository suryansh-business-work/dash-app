use super::*;
use portal_engine::events::Envelope;

async fn only(w: &World) -> String {
    let all =
        w.h.records
            .all(ORG, "bookings", &Values::new())
            .await
            .unwrap();
    all.last().unwrap().id.clone()
}

fn paid(number: &Value, id: &str, amount: i64, status: &str) -> Envelope {
    let values = json!({ "status": status, "reference": number, "amount": amount, "currency": "INR", "providerPaymentId": id });
    let data = json!({ "id": id, "title": id, "values": values, "changed": [], "source": null });
    Envelope::new(
        crate::clock::PAID,
        "integrations",
        ORG,
        "integrations@events",
        0,
        data,
    )
}

#[tokio::test]
async fn a_place_paid_before_is_kept_for_a_while() {
    let w = World::new().await;
    w.settings(json!({ "payNote": "UPI: aurora@bank", "payLink": "https://pay.test/?r={number}&a={amount}", "holdMinutes": 30 })).await;
    let cut = w
        .service(
            "Haircut",
            json!({ "payment": "before", "deposit": 15 }),
            &[],
        )
        .await;
    let start = w.at(&monday(), "10:00").await;
    let mine = ok(w
        .book("a@x.test", json!({ "service": cut, "start": start }))
        .await);
    assert_eq!(
        (&mine["status"], &mine["owed"]),
        (&json!("pending"), &json!(15.0))
    );
    assert_eq!(mine["guests"][0]["code"], "", "no ticket before it is sure");
    assert_eq!(
        mine["payLink"],
        json!(format!(
            "https://pay.test/?r={}&a=15.00",
            mine["number"].as_str().unwrap()
        ))
    );
    let mail = w.mails("pending", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("UPI: aurora@bank"));
    let k = mine["key"].as_str().unwrap();
    assert_eq!(
        w.visit(Method::GET, "/my/tickets", Value::Null, k).await.0,
        409
    );

    w.h.send(paid(&mine["number"], "pay_0", 1500, "failed"))
        .await;
    w.h.send(paid(&mine["number"], "pay_1", 1500, "captured"))
        .await;
    w.h.send(paid(&mine["number"], "pay_1", 1500, "captured"))
        .await;
    w.h.send(paid(&json!("BK-NOBODY"), "pay_2", 1500, "captured"))
        .await;
    let now_mine = ok(w.visit(Method::GET, "/my", Value::Null, k).await);
    assert_eq!(
        (&now_mine["status"], &now_mine["paid"], &now_mine["payment"]),
        (&json!("confirmed"), &json!(15.0), &json!("part"))
    );
    let money = w.h.told("bookings.payments.created").await;
    assert_eq!(money.len(), 1, "told twice, kept once");
    assert_eq!(
        (&money[0]["reference"], &money[0]["method"]),
        (&json!("pay_1"), &json!("online-payment"))
    );

    // Somebody who does not pay loses the place.
    let eleven = w.at(&monday(), "11:00").await;
    let late = ok(w
        .book("b@x.test", json!({ "service": cut, "start": eleven }))
        .await);
    let id = only(&w).await;
    w.set(
        "bookings",
        &id,
        doc! { "values.holdUntil": iso(now() - 60_000) },
    )
    .await;
    w.tick().await;
    let v = w.values("bookings", &id).await;
    assert_eq!(
        (v.s("status"), v.s("cancelReason"), v.s("cancelledBy")),
        ("cancelled", "not-paid", "system")
    );
    assert!(w.free(&cut, &monday()).await.contains(&"11:00".into()));
    // Their money comes too late: all of it goes back.
    w.h.send(paid(&late["number"], "pay_3", 1500, "captured"))
        .await;
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.cents("refundDue")), ("cancelled", 1500));
    w.h.drop().await;
}

#[tokio::test]
async fn refunds_follow_the_rules_and_only_bosses_pay_them() {
    let w = World::new().await;
    let rules = w.add("policies", json!({ "name": "Half", "fullHours": 8000, "partHours": 24, "partPercent": 50, "changeHours": 2, "moves": 0, "standard": true })).await;
    assert!(!rules.is_empty());
    let cut = w.service("Haircut", json!({ "price": 99.99 }), &[]).await;
    let mine = ok(w
        .book(
            "a@x.test",
            json!({ "service": cut, "start": w.at(&monday(), "10:00").await }),
        )
        .await);
    let id = only(&w).await;
    let pay = |amount: f64, more: Value| {
        let mut v = json!({ "amount": amount, "method": "cash" });
        v.as_object_mut().unwrap().extend(values(more));
        v
    };
    let path = |step: &str| format!("bookings/bookings/{id}/{step}");
    let full = ok(w
        .hand(Method::POST, &path("pay"), pay(99.99, json!({})))
        .await);
    assert_eq!(full["record"]["values"]["payment"], "paid");
    assert_eq!(full["back"], 49.99, "half of it, rounded down");
    assert_eq!(
        field(
            &w.boss(Method::POST, &path("pay"), pay(0.0, json!({})))
                .await,
            "amount"
        ),
        "Enter an amount above 0."
    );
    assert!(
        field(
            &w.boss(
                Method::POST,
                &path("pay"),
                json!({ "amount": 1, "method": "shells" })
            )
            .await,
            "method"
        )
        .contains("options")
    );
    assert_eq!(
        w.hand(Method::POST, &path("refund"), pay(5.0, json!({})))
            .await
            .0,
        403
    );
    assert_eq!(
        w.hand(Method::POST, &path("cancel"), json!({ "refund": 1 }))
            .await
            .0,
        403
    );
    assert!(
        field(
            &w.boss(Method::POST, &path("cancel"), json!({ "refund": 500 }))
                .await,
            "refund"
        )
        .contains("more than was paid")
    );
    let gone = ok(w
        .visit(
            Method::POST,
            "/my/cancel",
            json!({}),
            mine["key"].as_str().unwrap(),
        )
        .await);
    assert_eq!(gone["refundDue"], 49.99);
    assert!(
        w.mails("cancelled", "a@x.test").await[0]
            .s("body")
            .contains("49.99 back")
    );
    assert_eq!(w.get("bookings/today").await["refundsDue"], 49.99);
    let many = w
        .boss(Method::POST, &path("refund"), pay(200.0, json!({})))
        .await;
    assert!(field(&many, "amount").starts_with("At most"));
    let back = ok(w
        .boss(
            Method::POST,
            &path("refund"),
            pay(49.99, json!({ "reference": "R1" })),
        )
        .await);
    assert_eq!(
        (&back["record"]["values"]["refundDue"], &back["kept"]),
        (&json!(0.0), &json!(50.0))
    );
    ok(w.boss(
        Method::POST,
        &path("refund"),
        pay(50.0, json!({ "reference": "R2" })),
    )
    .await);
    assert_eq!(w.values("bookings", &id).await.s("payment"), "refunded");
    assert_eq!(w.h.told("bookings.payments.created").await.len(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn prices_follow_rules_people_and_coupons() {
    let w = World::new().await;
    let class = w
        .service(
            "Yoga",
            json!({ "seats": 10, "maxGuests": 4, "price": 20 }),
            &[],
        )
        .await;
    w.add("price-rules", json!({ "name": "Early", "untilTime": "10:00", "change": "less", "amount": 25, "position": 1 })).await;
    w.add("price-rules", json!({ "name": "Mondays", "service": class, "weekdays": ["mon"], "fromTime": "15:00", "change": "set", "amount": 30, "position": 2 })).await;
    let slots = w
        .see(&format!("/slots?service={class}&from={}&days=1", monday()))
        .await;
    let price = |time: &str| {
        slots["slots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["time"] == time)
            .unwrap()["price"]
            .clone()
    };
    assert_eq!(
        (price("09:00"), price("10:00"), price("15:00")),
        (json!(15.0), json!(20.0), json!(30.0))
    );

    let code = w.add("coupons", json!({ "code": "yoga10", "discountPct": 10, "maxUses": 1, "minOrder": 25, "service": class })).await;
    assert_eq!(w.values("coupons", &code).await.s("code"), "YOGA10");
    let start = w.at(&monday(), "15:00").await;
    let quote = |guests: i64, coupon: &str| {
        let wish = json!({ "service": class, "start": start, "guests": guests, "coupon": coupon });
        async { w.visit(Method::POST, "/quote", wish, "").await }
    };
    let two = ok(quote(2, "yoga10 ").await);
    assert_eq!(
        (&two["each"], &two["discount"], &two["total"], &two["rule"]),
        (&json!(30.0), &json!(6.0), &json!(54.0), &json!("Mondays"))
    );
    assert!(field(&quote(1, "NOPE").await, "coupon").contains("does not work"));
    let low = json!({ "service": class, "start": w.at(&monday(), "09:00").await, "guests": 1, "coupon": "YOGA10" });
    assert!(
        field(&w.visit(Method::POST, "/quote", low, "").await, "coupon")
            .starts_with("This code works from")
    );
    let mine = ok(w
        .book(
            "a@x.test",
            json!({ "service": class, "start": start, "guests": 2, "coupon": "yoga10" }),
        )
        .await);
    assert_eq!(mine["price"], 54.0);
    assert_eq!(w.values("coupons", &code).await.n("used"), 1);
    assert!(field(&quote(2, "YOGA10").await, "coupon").contains("used up"));
    ok(w.visit(
        Method::POST,
        "/my/cancel",
        json!({}),
        mine["key"].as_str().unwrap(),
    )
    .await);
    assert_eq!(w.values("coupons", &code).await.n("used"), 0, "given back");
    for (set, says) in [
        (doc! { "values.active": false }, "does not work"),
        (
            doc! { "values.active": true, "values.validUntil": "2020-01-01" },
            "run out",
        ),
        (
            doc! { "values.validUntil": null, "values.service": null, "values.event": "other" },
            "something else",
        ),
    ] {
        w.set("coupons", &code, set).await;
        assert!(
            field(&quote(2, "YOGA10").await, "coupon").contains(says),
            "{says}"
        );
    }
    let mut amount = doc! { "values.event": null, "values.discountPct": null, "values.amountOff": 500.0, "values.perUserLimit": 1_i64 };
    amount.insert("values.maxUses", mongodb::bson::Bson::Null);
    w.set("coupons", &code, amount).await;
    assert_eq!(
        ok(quote(2, "YOGA10").await)["total"],
        0.0,
        "never below nothing"
    );
    ok(w.book(
        "b@x.test",
        json!({ "service": class, "start": start, "guests": 2, "coupon": "yoga10" }),
    )
    .await);
    let again = w.book("b@x.test", json!({ "service": class, "start": w.at(&monday(), "16:00").await, "guests": 2, "coupon": "yoga10" })).await;
    assert!(field(&again, "coupon").contains("used this code already"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_says_yes_first_where_it_wants_to() {
    let w = World::new().await;
    let hire = w
        .service(
            "Hall hire",
            json!({ "approval": true, "payment": "before", "questions": "What for?*\nHow loud?" }),
            &[],
        )
        .await;
    let wish = json!({ "service": hire, "start": w.at(&monday(), "10:00").await });
    let none = w.book("a@x.test", wish.clone()).await;
    assert_eq!(field(&none, "answers.0"), "Please answer this.");
    let mut wish = wish;
    wish["answers"] = json!(["A wedding"]);
    let mine = ok(w.book("a@x.test", wish).await);
    assert_eq!(
        (&mine["status"], &mine["waitTeam"]),
        (&json!("pending"), &json!(true))
    );
    let id = only(&w).await;
    w.set(
        "bookings",
        &id,
        doc! { "values.holdUntil": iso(now() - 1000) },
    )
    .await;
    w.tick().await;
    assert_eq!(
        w.values("bookings", &id).await.s("status"),
        "pending",
        "nobody has to pay before the yes"
    );
    let yes = w
        .post(&format!("bookings/bookings/{id}/confirm"), json!({}))
        .await;
    assert_eq!(
        (&yes["record"]["values"]["status"], &yes["waitPay"]),
        (&json!("pending"), &json!(true))
    );
    assert_eq!(yes["answers"][0]["answer"], "A wedding");
    assert!(w.values("bookings", &id).await.at("holdUntil") > now());
    // Without the money, because the team says so.
    let sure = w
        .post(&format!("bookings/bookings/{id}/confirm"), json!({}))
        .await;
    assert_eq!(sure["record"]["values"]["status"], "confirmed");
    assert_eq!(
        w.boss(
            Method::POST,
            &format!("bookings/bookings/{id}/confirm"),
            json!({})
        )
        .await
        .0,
        409
    );
    // A request nobody answered in time is cancelled.
    let late = w
        .book(
            "b@x.test",
            json!({ "service": hire, "start": w.at(&monday(), "12:00").await, "answers": ["Art"] }),
        )
        .await;
    ok(late);
    let id = only(&w).await;
    w.set(
        "bookings",
        &id,
        doc! { "values.startsAt": iso(now() - 1000) },
    )
    .await;
    w.tick().await;
    assert_eq!(
        w.values("bookings", &id).await.s("cancelReason"),
        "team-unavailable"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_cleaning_fee_is_paid_once_and_stays_as_it_was_booked() {
    let w = World::new().await;
    let class = w
        .service(
            "Workshop",
            json!({ "seats": 10, "maxGuests": 4, "price": 20, "fee": 7.5, "payment": "before" }),
            &[],
        )
        .await;
    w.add("coupons", json!({ "code": "HALF", "discountPct": 50 }))
        .await;
    let start = w.at(&monday(), "10:00").await;
    let wish = json!({ "service": class, "start": start, "guests": 3, "coupon": "HALF" });
    let q = ok(w.visit(Method::POST, "/quote", wish.clone(), "").await);
    assert_eq!(
        (&q["discount"], &q["fee"], &q["total"], &q["now"]),
        (&json!(30.0), &json!(7.5), &json!(37.5), &json!(37.5))
    );
    assert_eq!(w.see("").await["services"][0]["fee"], 7.5);
    let mine = ok(w.book("a@x.test", wish).await);
    assert_eq!(
        (&mine["price"], &mine["fee"], &mine["owed"]),
        (&json!(37.5), &json!(7.5), &json!(37.5))
    );
    let mail = w.mails("pending", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("7.50 of the price"));

    // Another fee later is for later bookings.
    w.set("services", &class, doc! { "values.fee": 99.0 }).await;
    let id = only(&w).await;
    let path = |step: &str| format!("bookings/bookings/{id}/{step}");
    let paid = w
        .post(&path("pay"), json!({ "amount": 37.5, "method": "cash" }))
        .await;
    let state = &paid["record"]["values"]["payment"];
    assert_eq!((state, &paid["fee"]), (&json!("paid"), &json!(7.5)));
    let later = w.at(&monday(), "12:00").await;
    let moved = w.post(&path("move"), json!({ "start": later })).await;
    assert_eq!(moved["record"]["values"]["price"], 37.5);
    let k = mine["key"].as_str().unwrap();
    let pdf = w.visit(Method::GET, "/my/tickets", Value::Null, k).await;
    assert!(pdf.0.is_success());
    let gone = w.post(&path("cancel"), json!({})).await;
    assert_eq!(gone["record"]["values"]["refundDue"], 37.5, "the fee too");

    let below = json!({ "values": { "name": "X", "duration": 60, "fee": -1 } });
    let below = w.boss(Method::POST, "m/services", below).await;
    assert!(field(&below, "fee").contains("from 0"));
    w.h.drop().await;
}
