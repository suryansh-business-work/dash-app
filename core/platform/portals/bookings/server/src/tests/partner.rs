//! Other systems with an API key. A small server stands in for the Developers portal, which knows the keys.

use super::*;
use crate::partner::Keys;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};

/// What the Developers portal says about the keys of these tests.
async fn whoami(h: HeaderMap) -> (StatusCode, Json<Value>) {
    let given = h.get("x-api-key").and_then(|v| v.to_str().ok());
    let key = |id: &str, org: &str, scopes: Value| {
        let key = json!({ "id": id, "name": format!("App {id}"), "scopes": scopes });
        (
            StatusCode::OK,
            Json(json!({ "organization": { "slug": org, "name": "" }, "key": key })),
        )
    };
    let no = |status: StatusCode, why: &str| (status, Json(json!({ "error": why })));
    match given.unwrap_or_default() {
        "dk_one" => key("one", ORG, json!(["read", "write"])),
        "dk_two" => key("two", ORG, json!(["read", "write"])),
        "dk_look" => key("look", ORG, json!(["read"])),
        "dk_other" => key("other", "other", json!(["read", "write"])),
        "dk_held" => no(
            StatusCode::FORBIDDEN,
            "The API client of this key is suspended.",
        ),
        "dk_fast" => no(StatusCode::TOO_MANY_REQUESTS, "Too many calls."),
        "dk_broken" => no(StatusCode::INTERNAL_SERVER_ERROR, "secret trouble"),
        "dk_empty" => (StatusCode::OK, Json(json!({ "key": null }))),
        _ => no(StatusCode::UNAUTHORIZED, "This API key is not valid."),
    }
}

async fn world() -> World {
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", door.local_addr().unwrap());
    let app = Router::new().route("/api/v1/whoami", get(whoami));
    tokio::spawn(async move { axum::serve(door, app).await });
    let w = World::with(Bookings {
        keys: Keys { at: Some(at) },
    })
    .await;
    // The page need not be open for this.
    w.settings(json!({ "page": false, "partnerApi": true }))
        .await;
    w
}

impl World {
    async fn api(&self, key: &str, method: Method, path: &str, body: Value, idem: &str) -> Said {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        let ip = format!("10.2.{}.{}", n / 250, n % 250);
        let bearer = format!("Bearer {key}");
        let mut headers = vec![("x-real-ip", ip.as_str())];
        if key == "dk_two" {
            headers.push(("authorization", &bearer));
        } else if !key.is_empty() {
            headers.push(("x-api-key", key));
        }
        if !idem.is_empty() {
            headers.push(("idempotency-key", idem));
        }
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/v1{path}");
        self.h.call_with(method, &path, body, None, &headers).await
    }

    async fn look(&self, key: &str, path: &str) -> Said {
        self.api(key, Method::GET, path, Value::Null, "").await
    }
}

#[tokio::test]
async fn a_system_books_for_its_visitors_and_sees_only_those() {
    let w = world().await;
    let ana = w.person("Ana").await;
    let cut = w
        .service(
            "Haircut",
            json!({ "fee": 5, "questions": "Hair?*" }),
            &[&ana],
        )
        .await;
    w.service("Hidden", json!({ "public": false }), &[&ana])
        .await;
    let list = ok(w.look("dk_look", "/services").await);
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&list["items"][0]["id"], &list["items"][0]["fee"]),
        (&json!(cut), &json!(5.0))
    );
    let day = monday();
    let times = format!("/services/{cut}/times?from={day}&days=1");
    let free = ok(w.look("dk_look", &times).await);
    let start = free["slots"][1]["start"].clone();
    let wish = |more: Value| {
        let mut v = json!({
            "service": cut, "start": start, "name": "Nina", "email": "nina@x.test", "guests": 1, "answers": ["Yes"], "accepted": true,
        });
        v.as_object_mut().unwrap().extend(values(more));
        v
    };
    let book = |key: &'static str, idem: &'static str, more: Value| {
        let body = wish(more);
        let w = &w;
        async move { w.api(key, Method::POST, "/bookings", body, idem).await }
    };
    assert_eq!(
        book("dk_look", "attempt-1", json!({})).await.0,
        403,
        "it only reads"
    );
    assert_eq!(
        book("dk_one", "", json!({})).await.0,
        400,
        "no Idempotency-Key"
    );
    let no = book("dk_one", "attempt-1", json!({ "accepted": false })).await;
    assert!(field(&no, "accepted").contains("accepted"));
    let no = book("dk_one", "attempt-1", json!({ "start": "soon" })).await;
    assert!(field(&no, "start").contains("free time"));
    let no = book("dk_one", "attempt-1", json!({ "service": "" })).await;
    assert!(field(&no, "service").contains("services"));

    let made = book("dk_one", "attempt-1", json!({})).await;
    assert_eq!(made.0, 201, "{}", made.1);
    let mine = made.1;
    assert_eq!(
        (
            &mine["status"],
            &mine["price"],
            &mine["fee"],
            &mine["startsAt"]
        ),
        (&json!("confirmed"), &json!(45.0), &json!(5.0), &start)
    );
    let again = book("dk_one", "attempt-1", json!({})).await;
    assert_eq!(ok(again)["id"], mine["id"], "sent twice, booked once");
    let mixed = book(
        "dk_one",
        "attempt-1",
        json!({ "name": "Bo", "email": "bo@x.test" }),
    )
    .await;
    assert_eq!(mixed.0, 409);
    assert!(
        mixed.1["error"]
            .as_str()
            .unwrap()
            .contains("Idempotency-Key")
    );
    let taken = book("dk_two", "attempt-1", json!({})).await;
    assert_eq!(taken.0, 409, "the time is gone");
    assert!(
        taken.1["overlap"].is_null(),
        "nothing about the other booking"
    );

    // The team sees where it came from; the visitor got the usual message.
    let id = mine["id"].as_str().unwrap();
    let full = w.get(&format!("bookings/bookings/{id}")).await;
    assert_eq!(
        (&full["record"]["values"]["channel"], &full["partner"]),
        (&json!("api"), &json!("App one"))
    );
    assert_eq!(w.mails("booked", "nina@x.test").await.len(), 1);

    let path = format!("/bookings/{id}");
    assert_eq!(ok(w.look("dk_one", &path).await)["number"], mine["number"]);
    w.h.send(org_event("other", 2, "Other")).await;
    for key in ["dk_two", "dk_look"] {
        assert_eq!(w.look(key, &path).await.0, 404, "{key}");
    }
    let cancel = format!("{path}/cancel");
    let call = |key: &'static str| {
        let (w, cancel) = (&w, &cancel);
        async move {
            w.api(key, Method::POST, cancel, json!({ "note": "Ill" }), "")
                .await
        }
    };
    assert_eq!(call("dk_two").await.0, 404);
    assert_eq!(call("dk_look").await.0, 403);
    let gone = ok(call("dk_one").await);
    assert_eq!(
        (&gone["status"], &gone["canCancel"]),
        (&json!("cancelled"), &json!(false))
    );
    assert_eq!(call("dk_one").await.0, 409);
    // A booking of the desk is nobody's over the API.
    let desk = w.post("bookings/book", json!({ "service": cut, "start": start, "name": "D", "email": "d@x.test", "guests": 1 })).await;
    let desk = format!("/bookings/{}", desk["record"]["id"].as_str().unwrap());
    assert_eq!(w.look("dk_one", &desk).await.0, 404);
    w.h.drop().await;
}

#[tokio::test]
async fn a_key_is_asked_about_at_every_call() {
    let w = world().await;
    let services = |key: &'static str| {
        let w = &w;
        async move { w.look(key, "/services").await }
    };
    for (key, status) in [
        ("", 401),
        ("dk_wrong", 401),
        ("dk_held", 403),
        ("dk_fast", 429),
        ("dk_broken", 503),
        ("dk_empty", 503),
        ("dk_other", 403),
    ] {
        assert_eq!(services(key).await.0, status, "{key}");
    }
    let said = services("dk_broken").await.1.to_string();
    assert!(!said.contains("secret"), "{said}");
    assert!(
        services("dk_other").await.1["error"]
            .as_str()
            .unwrap()
            .contains("is off")
    );
    ok(services("dk_one").await);
    w.settings(json!({ "partnerApi": false })).await;
    assert_eq!(services("dk_one").await.0, 403);
    w.settings(json!({ "partnerApi": true })).await;

    // One key cannot book without end.
    let mut last = StatusCode::OK;
    for _ in 0..31 {
        last = w
            .api("dk_one", Method::POST, "/bookings", json!({}), "")
            .await
            .0;
    }
    assert_eq!(last, 429);
    assert_eq!(
        w.api("dk_two", Method::POST, "/bookings", json!({}), "")
            .await
            .0,
        400
    );
    w.h.drop().await;
}

#[tokio::test]
async fn without_the_developers_portal_nobody_gets_in() {
    let w = World::with(Bookings {
        keys: Keys {
            at: Some("http://127.0.0.1:9".into()),
        },
    })
    .await;
    assert_eq!(w.look("dk_one", "/services").await.0, 503);
    w.h.drop().await;
}
