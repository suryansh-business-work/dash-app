use super::*;

#[tokio::test]
async fn customers_sign_in_with_a_code_track_orders_and_book_pickups() {
    let w = World::new().await;
    let s = w.setup().await;
    let phone = "+919800000801";

    // A tracking link works without signing in, and only with the right code.
    let c = w.customer("Neha", phone, Some((19.11, 72.85))).await;
    let (order, _) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 2)] }))
        .await;
    let code = w.rec("orders", &order).await.s("trackCode").to_owned();
    let track = ok(w
        .public(Method::GET, &format!("/track/{code}"), Value::Null, "")
        .await);
    assert_eq!(track["pieces"].as_array().unwrap().len(), 2, "{track}");
    assert!(
        !track.to_string().contains(phone),
        "no phone number on a public page"
    );
    let wrong = w.public(Method::GET, "/track/NOPE", Value::Null, "").await;
    assert_eq!(wrong.0, 404);
    let other = w
        .public_of(
            "other",
            Method::GET,
            &format!("/track/{code}"),
            Value::Null,
            "",
        )
        .await;
    assert_eq!(other.0, 404, "another laundry has no such order");
    let branches = ok(w.public(Method::GET, "/branches", Value::Null, "").await);
    assert_eq!(branches["name"], "Suds Laundry");
    assert_eq!(branches["items"].as_array().unwrap().len(), 2);

    // Sign-in by code: a wrong code fails, the right one opens a session.
    let bad = w
        .public(Method::POST, "/code", json!({ "contact": "hello" }), "")
        .await;
    assert_eq!(field(&bad, "contact"), "Enter your phone number or email.");
    ok(
        w.public(Method::POST, "/code", json!({ "contact": phone }), "")
            .await,
    );
    let sent = w.code_for(phone).await;
    assert_eq!(sent.len(), 6);
    let guess = if sent == "000000" { "111111" } else { "000000" };
    let no = w
        .public(
            Method::POST,
            "/verify",
            json!({ "contact": phone, "code": guess }),
            "",
        )
        .await;
    assert!(field(&no, "code").contains("wrong"));
    let done = ok(w
        .public(
            Method::POST,
            "/verify",
            json!({ "contact": phone, "code": sent }),
            "",
        )
        .await);
    let session = done["session"].as_str().unwrap().to_owned();
    assert_eq!(
        done["customer"]["name"], "Neha",
        "the same customer, not a new one"
    );
    let reused = w
        .public(
            Method::POST,
            "/verify",
            json!({ "contact": phone, "code": sent }),
            "",
        )
        .await;
    assert_eq!(reused.0, 422, "a code works once");

    let me = ok(w.public(Method::GET, "/me", Value::Null, &session).await);
    assert_eq!(me["orders"].as_array().unwrap().len(), 1);
    assert_eq!(
        w.public(Method::GET, "/me", Value::Null, "nope").await.0,
        401
    );
    let mine = ok(w
        .public(
            Method::GET,
            &format!("/me/orders/{order}"),
            Value::Null,
            &session,
        )
        .await);
    assert_eq!(mine["pieces"].as_array().unwrap().len(), 2);
    let edit = ok(w
        .public(
            Method::PUT,
            "/me",
            json!({ "name": "Neha K", "address": "2 Hill Road" }),
            &session,
        )
        .await);
    assert_eq!(edit["name"], "Neha K");
    let cheat = w
        .public(Method::PUT, "/me", json!({ "points": 1000 }), &session)
        .await;
    assert_eq!(cheat.0, 422);

    // A pickup, then too many.
    let at = format!("{}T09:30", day(1));
    let pickup = json!({ "branch": s.a, "pickupAt": at, "address": "2 Hill Road" });
    let booked = ok(w
        .public(Method::POST, "/me/pickups", pickup.clone(), &session)
        .await);
    assert_eq!(booked["status"], "booked", "{booked}");
    assert_eq!(w.notices("booked").await.len(), 1);
    let far = json!({ "branch": s.a, "pickupAt": format!("{}T09:30", day(60)) });
    assert_eq!(
        w.public(Method::POST, "/me/pickups", far, &session).await.0,
        422
    );
    for _ in 0..2 {
        ok(
            w.public(Method::POST, "/me/pickups", pickup.clone(), &session)
                .await,
        );
    }
    let fourth = w
        .public(Method::POST, "/me/pickups", pickup, &session)
        .await;
    assert_eq!(fourth.0, 403, "at most three pickups waiting: {}", fourth.1);

    // The phone app's screens.
    let home = ok(w
        .public(Method::GET, "/me/screens/home", Value::Null, &session)
        .await);
    assert!(home["root"].is_object(), "{home}");
    for route in ["pickup", "profile", &format!("order/{order}")] {
        let screen = w
            .public(
                Method::GET,
                &format!("/me/screens/{route}"),
                Value::Null,
                &session,
            )
            .await;
        assert!(screen.0.is_success(), "{route}: {}", screen.1);
    }

    ok(w.public(Method::POST, "/me/logout", json!({}), &session)
        .await);
    assert_eq!(
        w.public(Method::GET, "/me", Value::Null, &session).await.0,
        401
    );

    // Someone new is asked their name and answers with the same code.
    ok(w.public(
        Method::POST,
        "/code",
        json!({ "contact": "+919800000803" }),
        "",
    )
    .await);
    let code = w.code_for("+919800000803").await;
    let unnamed = w
        .public(
            Method::POST,
            "/verify",
            json!({ "contact": "+919800000803", "code": code }),
            "",
        )
        .await;
    assert_eq!(field(&unnamed, "name"), "Tell us your name.");
    let named = json!({ "contact": "+919800000803", "code": code, "name": "Mira" });
    ok(w.public(Method::POST, "/verify", named, "").await);

    // Someone new signs up with a phone; an email alone is not enough.
    let fresh = w.sign_in("+91 98000 00802", "+919800000802", "Arjun").await;
    let me = ok(w.public(Method::GET, "/me", Value::Null, &fresh).await);
    assert_eq!(me["customer"]["name"], "Arjun");
    ok(w.public(
        Method::POST,
        "/code",
        json!({ "contact": "new@x.test" }),
        "",
    )
    .await);
    let by_mail = w.code_for("new@x.test").await;
    let refused = w
        .public(
            Method::POST,
            "/verify",
            json!({ "contact": "new@x.test", "code": by_mail, "name": "New" }),
            "",
        )
        .await;
    assert_eq!(
        field(&refused, "contact"),
        "Sign up with your phone number first."
    );
    w.h.drop().await;
}
