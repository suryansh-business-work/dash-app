use super::*;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use tower::ServiceExt;

#[tokio::test]
async fn the_page_answers_only_when_it_is_open() {
    let w = World::new().await;
    let cut = w.service("Haircut", json!({}), &[]).await;
    let hidden = w.service("Secret", json!({ "public": false }), &[]).await;
    let facts = w.see("").await;
    assert_eq!(
        (&facts["name"], &facts["timeZone"], &facts["logo"]),
        (
            &json!("Aurora Studio"),
            &json!("Europe/Lisbon"),
            &json!(true)
        )
    );
    assert_eq!(facts["services"].as_array().unwrap().len(), 1);
    let gone = w
        .visit(
            Method::GET,
            &format!("/slots?service={hidden}"),
            Value::Null,
            "",
        )
        .await;
    assert_eq!(gone.0, 404);
    let odd = w
        .visit(
            Method::GET,
            &format!("/slots?service={cut}&from=soon"),
            Value::Null,
            "",
        )
        .await;
    assert_eq!(odd.0, 422);
    assert_eq!(
        w.h.get("/api/public/bookings/other").await.0,
        404,
        "not opened"
    );
    assert_eq!(w.h.get("/api/public/bookings/nobody").await.0, 404);
    let logo =
        w.h.raw(
            Method::GET,
            &format!("/api/public/bookings/{ORG}/logo"),
            Body::empty(),
            None,
            None,
        )
        .await;
    assert_eq!(logo.headers()["content-type"], "image/png");
    w.settings(json!({ "page": false })).await;
    assert_eq!(w.visit(Method::GET, "", Value::Null, "").await.0, 404);
    w.h.drop().await;
}

#[tokio::test]
async fn pictures_are_shown_while_something_on_the_page_uses_them() {
    let w = World::new().await;
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
    let up =
        w.h.upload(
            &format!("/api/o/{ORG}/files"),
            "a.png",
            png,
            Some(&sso(BOSS, false)),
        )
        .await;
    let id = ok(up)["id"].as_str().unwrap().to_owned();
    let path = format!("/pictures/{id}");
    assert_eq!(
        w.visit(Method::GET, &path, Value::Null, "").await.0,
        404,
        "nothing uses it"
    );
    w.service("Haircut", json!({ "image": { "id": id } }), &[])
        .await;
    assert_eq!(w.visit(Method::GET, &path, Value::Null, "").await.0, 200);
    assert_eq!(w.see("").await["services"][0]["image"], json!(id));
    let nina = w.signed("Nina", "+919800000801").await;
    let url = format!("/api/public/bookings/{ORG}/pictures/{id}");
    assert!(w.screen(&nina, "home").await.contains(&url));
    w.h.drop().await;
}

#[tokio::test]
async fn an_address_is_shown_by_a_code() {
    let w = World::new().await;
    let cut = w.service("Haircut", json!({}), &[]).await;
    let ask = |body: Value| async { w.visit(Method::POST, "/code", body, "").await };
    assert!(field(&ask(json!({ "email": "nina" })).await, "email").contains("name@example.com"));
    assert_eq!(
        ask(json!({ "email": "a@x.test", "website2": "spam" }))
            .await
            .0,
        400
    );
    let ticket = ok(ask(json!({ "email": " A@x.test " })).await)["ticket"].clone();
    let mail = w.mails("code", "a@x.test").await.pop().unwrap();
    assert!(mail.on("secret"));
    let code: String = mail.s("subject").chars().take(6).collect();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let attempt = |code: &str| {
        let body = json!({ "ticket": ticket, "code": code });
        async { w.visit(Method::POST, "/verify", body, "").await }
    };
    for _ in 0..4 {
        assert_eq!(
            field(&attempt(wrong).await, "code"),
            "This is not the code we sent."
        );
    }
    let spaced = format!("{} {}", &code[..3], &code[3..]);
    let proof = ok(attempt(&spaced).await)["proof"].clone();
    assert_eq!(attempt(&code).await.0, 409, "a code works once");
    let mut wish = json!({ "service": cut, "start": w.at(&monday(), "10:00").await, "name": "A", "proof": proof });
    assert!(
        !field(
            &w.visit(Method::POST, "/book", wish.clone(), "").await,
            "accepted"
        )
        .is_empty()
    );
    wish["accepted"] = json!(true);
    assert_eq!(
        ok(w.visit(Method::POST, "/book", wish, "").await)["email"],
        "a@x.test"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_wrong_proof_or_wish_books_nothing() {
    let w = World::new().await;
    let cut = w.service("Haircut", json!({}), &[]).await;
    let start = w.at(&monday(), "10:00").await;
    let fake =
        json!({ "service": cut, "start": start, "name": "A", "proof": "x", "accepted": true });
    assert!(field(&w.visit(Method::POST, "/book", fake, "").await, "email").contains("Confirm"));
    assert!(
        field(
            &w.book(
                "a@x.test",
                json!({ "service": cut, "start": start, "name": " " })
            )
            .await,
            "name"
        )
        .contains("your name")
    );
    assert_eq!(w.book("a@x.test", json!({})).await.0, 400, "nothing chosen");
    assert_eq!(
        w.book("a@x.test", json!({ "service": "nope", "start": start }))
            .await
            .0,
        404
    );
    assert!(
        field(
            &w.book(
                "a@x.test",
                json!({ "service": cut, "start": w.at(&monday(), "10:07").await })
            )
            .await,
            "start"
        )
        .contains("cannot")
    );
    assert!(
        w.h.records
            .all(ORG, "bookings", &Values::new())
            .await
            .unwrap()
            .is_empty()
    );
    for key in ["", "short", &"A".repeat(48)] {
        assert_eq!(w.visit(Method::GET, "/my", Value::Null, key).await.0, 404);
    }
    // Codes for one address run out for an hour.
    ok(
        w.visit(Method::POST, "/code", json!({ "email": "a@x.test" }), "")
            .await,
    );
    assert_eq!(
        w.visit(Method::POST, "/code", json!({ "email": "a@x.test" }), "")
            .await
            .0,
        429
    );
    w.h.drop().await;
}

#[tokio::test]
async fn visitors_write_to_the_team_and_take_their_tickets() {
    let w = World::new().await;
    let place = w
        .add(
            "places",
            json!({ "name": "Baixa", "address": "Rua Augusta 1", "directions": "Second floor", "facilities": ["wifi", "step-free"] }),
        )
        .await;
    let shown = w.see("").await["places"][0]["facilities"].clone();
    assert_eq!(shown, json!(["Wi-Fi", "Step-free access"]));
    let class = w
        .service(
            "Yoga",
            json!({ "seats": 4, "maxGuests": 2, "place": place, "perPerson": false }),
            &[],
        )
        .await;
    let mine = ok(w.book("a@x.test", json!({ "service": class, "start": w.at(&monday(), "10:00").await, "guests": 2, "note": "First time" })).await);
    assert_eq!(mine["price"], 40.0, "for the booking, not for each");
    let k = mine["key"].as_str().unwrap();
    let named = ok(w
        .visit(
            Method::POST,
            "/my/names",
            json!({ "names": ["Nina", "Omar"] }),
            k,
        )
        .await);
    assert_eq!(named["guests"][1]["name"], "Omar");
    assert_eq!(
        w.visit(
            Method::POST,
            "/my/names",
            json!({ "names": ["a", "b", "c"] }),
            k
        )
        .await
        .0,
        422
    );

    w.settings(json!({ "teamEmail": "desk@aurora.test" })).await;
    let said = ok(w
        .visit(
            Method::POST,
            "/my/say",
            json!({ "text": "Is there a shower?" }),
            k,
        )
        .await);
    assert_eq!(said["talk"][0]["from"], "visitor");
    assert!(
        w.mails("team", "desk@aurora.test").await[0]
            .s("body")
            .contains("Is there a shower?")
    );
    assert!(
        field(
            &w.visit(Method::POST, "/my/say", json!({ "text": " " }), k)
                .await,
            "text"
        )
        .contains("Write")
    );
    let id =
        w.h.records
            .all(ORG, "bookings", &Values::new())
            .await
            .unwrap()[0]
            .id
            .clone();
    let full = ok(w
        .hand(
            Method::POST,
            &format!("bookings/bookings/{id}/say"),
            json!({ "text": "Yes, two." }),
        )
        .await);
    assert_eq!(full["talk"].as_array().unwrap().len(), 2);
    assert!(
        w.mails("message", "a@x.test").await[0]
            .s("body")
            .contains("Yes, two.")
    );

    let (kind, bytes) = file(&w, "/my/tickets", k).await;
    assert!(kind == "application/pdf" && bytes.starts_with(b"%PDF"));
    let text = String::from_utf8(file(&w, "/my/calendar", k).await.1).unwrap();
    assert!(
        text.contains("SUMMARY:Yoga") && text.contains("LOCATION:Baixa\\, Rua Augusta 1"),
        "{text}"
    );
    w.h.drop().await;
}

/// The type and bytes of a file behind a private link.
async fn file(w: &World, path: &str, key: &str) -> (String, Vec<u8>) {
    let req =
        Request::get(format!("/api/public/bookings/{ORG}{path}")).header("x-booking-key", key);
    let res =
        w.h.app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
    let kind = res.headers()["content-type"].to_str().unwrap().to_owned();
    (
        kind,
        to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
}

#[tokio::test]
async fn messages_also_go_by_whatsapp_where_it_is_on() {
    let w = World::new().await;
    w.settings(json!({ "whatsapp": true })).await;
    let cut = w.service("Haircut", json!({}), &[]).await;
    ok(w.book("a@x.test", json!({ "service": cut, "start": w.at(&monday(), "10:00").await, "phone": "+351912345678" })).await);
    let all =
        w.h.told("bookings.notices.created")
            .await
            .into_iter()
            .map(values);
    let sent: Vec<Values> = all.filter(|v| v.s("channel") == "whatsapp").collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].s("phone"), sent[0].s("kind")),
        ("+351912345678", "booked")
    );
    assert!(sent[0].s("body").contains("*Aurora Studio*") && !sent[0].s("body").contains("<p>"));
    w.h.drop().await;
}
