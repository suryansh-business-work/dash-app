//! The customers' phone app: signed in at the Customers portal, with their proven phone number.

use super::*;

const NINA: &str = "+919800000801";
const OMAR: &str = "+919800000802";

impl World {
    /// A sign-in as the Customers portal tells it; the key the app keeps.
    pub async fn signed(&self, name: &str, phone: &str) -> String {
        let key = portal_engine::customer::new_key();
        let v = json!({ "customer": format!("c-{name}"), "name": name, "phone": phone, "app": "bookings", "status": "active",
            "until": iso(now() + 30 * DAY), "keyHash": portal_engine::customer::fingerprint(&key) });
        portal_engine::customer::remember(&self.h.records, ORG, &values(v))
            .await
            .unwrap();
        key
    }

    async fn app(&self, key: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/public/bookings/{ORG}/me{path}");
        let headers = [("x-customer-session", key)];
        self.h.call_with(method, &path, body, None, &headers).await
    }

    /// A screen, already checked by the server, as text.
    pub async fn screen(&self, key: &str, route: &str) -> String {
        let path = format!("/screens/{route}");
        ok(self.app(key, Method::GET, &path, Value::Null).await).to_string()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_customer_books_moves_and_cancels_in_the_app() {
    let w = World::new().await;
    let ana = w.person("Ana").await;
    let ben = w.person("Ben").await;
    let more = json!({ "seats": 3, "maxGuests": 3, "questions": "Any injury?*\nWho sent you?" });
    let massage = w.service("Massage", more, &[&ana, &ben]).await;
    let (nina, omar) = (w.signed("Nina", NINA).await, w.signed("Omar", OMAR).await);

    let home = w.screen(&nina, "home").await;
    assert!(home.contains("Hello Nina"), "{home}");
    assert!(home.contains(&format!("service/{massage}")), "{home}");
    assert!(w.screen(&nina, "mine").await.contains("Nothing booked"));

    // The free times lead to the form of the time that was picked.
    let day = monday();
    let start = w.at(&day, "10:00").await;
    let ms = crate::cx::ms_of(&start).unwrap();
    let times = w.screen(&nina, &format!("service/{massage}/{day}")).await;
    assert!(times.contains(&format!("book/{massage}/{ms}")), "{times}");
    let form = w.screen(&nina, &format!("book/{massage}/{ms}")).await;
    for part in [
        "Any injury?",
        "Who sent you? (optional)",
        "Anyone",
        "Ben",
        "$event.route",
    ] {
        assert!(form.contains(part), "{part} in {form}");
    }

    let wish = json!({ "service": massage, "start": start, "guests": "2", "with": ben, "email": "nina@x.test",
        "answers": ["No"], "accepted": true, "attempt": "a1" });
    let mut without = wish.clone();
    without["accepted"] = json!(false);
    let refused = w.app(&nina, Method::POST, "/book", without).await;
    assert_eq!(
        field(&refused, "accepted"),
        "Please accept the rules to book."
    );
    let made = ok(w.app(&nina, Method::POST, "/book", wish.clone()).await);
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(made["route"], format!("booking/{id}"));
    assert_eq!(
        (&made["name"], &made["phone"]),
        (&json!("Nina"), &json!(NINA))
    );
    assert_eq!(made["guests"].as_array().unwrap().len(), 2);
    // Sent twice, it is one booking; of somebody else it is another one.
    let again = ok(w.app(&nina, Method::POST, "/book", wish.clone()).await);
    assert_eq!(again["id"], id.as_str());
    let mut same = wish;
    same["with"] = json!(ana);
    let other = ok(w.app(&omar, Method::POST, "/book", same).await);
    assert_ne!(other["id"], id.as_str());

    let me = ok(w.app(&nina, Method::GET, "", Value::Null).await);
    assert_eq!(me["bookings"].as_array().unwrap().len(), 1, "{me}");
    assert!(
        w.screen(&nina, "mine")
            .await
            .contains(&format!("booking/{id}"))
    );
    let shown = w.screen(&nina, &format!("booking/{id}")).await;
    assert!(shown.contains("tickets.pdf"), "{shown}");
    assert!(shown.contains("Cancel booking"), "{shown}");
    // A code for each of the two, as the door knows them.
    assert_eq!(shown.matches("\"type\":\"qr\"").count(), 2, "{shown}");
    for guest in made["guests"].as_array().unwrap() {
        assert!(shown.contains(guest["code"].as_str().unwrap()), "{shown}");
    }
    assert!(
        w.screen(&nina, &format!("book/{massage}/{ms}"))
            .await
            .contains("You have Massage booked")
    );
    let pdf = w
        .app(
            &nina,
            Method::GET,
            &format!("/bookings/{id}/tickets.pdf"),
            Value::Null,
        )
        .await;
    assert_eq!(pdf.0, 200);

    // Nobody else sees, moves or cancels it.
    for path in [
        format!("/bookings/{id}"),
        format!("/bookings/{id}/tickets.pdf"),
        format!("/screens/booking/{id}"),
        format!("/screens/move/{id}"),
    ] {
        assert_eq!(
            w.app(&omar, Method::GET, &path, Value::Null).await.0,
            404,
            "{path}"
        );
    }
    let later = w.at(&day, "12:00").await;
    let to = json!({ "start": later });
    for (path, body) in [("cancel", json!({})), ("move", to.clone())] {
        let path = format!("/bookings/{id}/{path}");
        assert_eq!(
            w.app(&omar, Method::POST, &path, body).await.0,
            404,
            "{path}"
        );
    }

    let moving = w.screen(&nina, &format!("move/{id}/{day}")).await;
    assert!(moving.contains(&later), "{moving}");
    let url = format!("/bookings/{id}");
    let moved = ok(w.app(&nina, Method::POST, &format!("{url}/move"), to).await);
    assert_eq!(moved["startsAt"], later.as_str());
    let off = ok(w
        .app(&nina, Method::POST, &format!("{url}/cancel"), json!({}))
        .await);
    assert_eq!(off["status"], "cancelled");
    let twice = w
        .app(&nina, Method::POST, &format!("{url}/cancel"), json!({}))
        .await;
    assert_eq!(twice.0, 409);
    assert!(w.screen(&nina, "mine").await.contains("Cancelled"));
    assert_eq!(
        w.values("bookings", other["id"].as_str().unwrap())
            .await
            .s("status"),
        "confirmed"
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_customer_books_an_event_and_pays_by_the_link() {
    let w = World::new().await;
    w.settings(json!({ "payLink": "https://pay.test/{number}/{amount}" }))
        .await;
    let id = w.open_event(json!({ "payment": "before" })).await;
    let nina = w.signed("Nina", NINA).await;
    assert!(
        w.screen(&nina, "home")
            .await
            .contains(&format!("event/{id}"))
    );
    assert!(
        w.screen(&nina, &format!("event/{id}"))
            .await
            .contains("5 places left")
    );
    let wish = json!({ "event": id, "email": "nina@x.test", "accepted": true });
    let made = ok(w.app(&nina, Method::POST, "/book", wish).await);
    let route = made["route"].as_str().unwrap();
    let shown = w.screen(&nina, route).await;
    assert!(shown.contains("https://pay.test/BK-"), "{shown}");
    assert!(!shown.contains("tickets.pdf"), "{shown}");
    let moving = w.screen(&nina, &route.replace("booking/", "move/")).await;
    assert!(moving.contains("No other date"), "{moving}");

    // Booked on the page with the same number: it is in the app too, however the number was typed.
    let booked = ok(w
        .book(
            "nina@x.test",
            json!({ "event": id, "phone": "98000 00801", "overlapOk": true }),
        )
        .await);
    let mine = ok(w.app(&nina, Method::GET, "", Value::Null).await).to_string();
    assert!(mine.contains(booked["number"].as_str().unwrap()), "{mine}");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_app_needs_a_sign_in_and_knows_its_screens() {
    let w = World::new().await;
    let nina = w.signed("Nina", NINA).await;
    let get = async |key: &str, path: &str| w.app(key, Method::GET, path, Value::Null).await.0;
    assert_eq!(get("", "").await, 401);
    assert_eq!(get("", "/screens/home").await, 401);
    for route in [
        "nope",
        "profile",
        "service/x",
        "event/x",
        "booking/x",
        "book/x/1",
        "home/more",
    ] {
        assert_eq!(
            get(&nina, &format!("/screens/{route}")).await,
            404,
            "{route}"
        );
    }
    let hidden = w.service("Hidden", json!({ "public": false }), &[]).await;
    assert_eq!(get(&nina, &format!("/screens/service/{hidden}")).await, 404);
    let open = w.service("Open", json!({}), &[]).await;
    for route in [
        format!("book/{open}/soon"),
        format!("book/{open}/99999999999999999"),
        format!("service/{open}/soon"),
    ] {
        assert_eq!(
            get(&nina, &format!("/screens/{route}")).await,
            404,
            "{route}"
        );
    }
    w.h.drop().await;
}
