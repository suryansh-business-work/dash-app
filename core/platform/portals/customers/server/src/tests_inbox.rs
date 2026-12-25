//! The inbox of the customer apps: letters of every portal arrive as events, and each phone sees only its own.

use crate::tests::{ORG, World, id, ok};
use axum::http::Method;
use dashapp_sdui::testing::{Link, follow, pressed, submit, words};
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};

const IDA: &str = "9876543210";
const BEN: &str = "9000000001";

impl World {
    async fn inbox(&self, key: &str, query: &str) -> Vec<Value> {
        let page = ok(self
            .app(Method::GET, &format!("/me/inbox{query}"), json!({}), key)
            .await);
        page["items"].as_array().unwrap().clone()
    }

    async fn unread(&self, key: &str) -> i64 {
        let said = ok(self
            .app(Method::GET, "/me/inbox/count", json!({}), key)
            .await);
        said["unread"].as_i64().unwrap()
    }

    async fn shows(&self, key: &str, route: &str) -> Value {
        ok(self
            .app(Method::GET, &format!("/me/screens/{route}"), json!({}), key)
            .await)
    }

    async fn key(&self, phone: &str, name: &str) -> String {
        self.sign_in(phone, name).await["session"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn changed(&self, kind: &str, id: &str, v: Value, changed: Value) {
        let data =
            json!({ "id": id, "title": "x", "values": v, "changed": changed, "source": null });
        let from = kind.split('.').next().unwrap();
        self.h
            .send(Envelope::new(kind, from, ORG, "system", 0, data))
            .await;
    }
}

fn titles(items: &[Value]) -> Vec<&str> {
    items.iter().map(|i| i["title"].as_str().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn letters_of_every_portal_reach_the_phone_they_are_for() {
    let w = World::new().await;
    // On WhatsApp: the phone is in the letter.
    w.tell("laundry.notices.created", "n1", json!({ "subject": "Ready", "phone": "+91 98765 43210", "channel": "whatsapp", "kind": "ready", "order": "l1",
        "body": "Hello Ida, order L1 is ready. Track it: https://laundry.test/track/acme/C1" })).await;
    // By email, before and after the order was heard of.
    let mail = |kind: &str, order: &str, subject: &str| json!({ "subject": subject, "email": "ida@x.test", "kind": kind, "order": order, "body": "<div><p>Hello Ida</p><p><a href=\"https://s.test\">See it</a></p></div>" });
    w.tell(
        "ecomm.notices.created",
        "n2",
        mail("shipped", "o1", "On its way"),
    )
    .await;
    w.tell("ecomm.orders.created", "o1", json!({ "number": "E1", "phone": IDA, "email": "ida@x.test", "total": 10, "status": "paid" })).await;
    w.tell(
        "ecomm.notices.created",
        "n3",
        mail("refund", "o1", "Your money back"),
    )
    .await;
    w.tell(
        "dine.reservations.created",
        "r1",
        json!({ "name": "Ida", "phone": IDA }),
    )
    .await;
    w.tell("dine.notices.created", "n4", json!({ "subject": "Your table", "email": "ida@x.test", "kind": "reservation", "reservation": "r1", "body": "At 8." })).await;
    // A property booking has its phone from the buyer, whichever comes first.
    w.tell(
        "realstate.bookings.created",
        "b1",
        json!({ "number": "BK-1", "buyer": "p1" }),
    )
    .await;
    w.tell("realstate.notices.created", "n5", json!({ "subject": "Payment due", "email": "ida@x.test", "kind": "demand", "booking": "b1", "body": "Pay." })).await;
    w.tell(
        "realstate.buyers.created",
        "p1",
        json!({ "name": "Ida", "phone": IDA }),
    )
    .await;
    w.tell("realstate.notices.created", "n6", json!({ "subject": "Receipt", "email": "ida@x.test", "kind": "receipt", "booking": "b1", "body": "Paid." })).await;
    // Told twice, by email and on WhatsApp: one entry.
    w.tell(
        "bookings.bookings.created",
        "k1",
        json!({ "name": "Ida", "phone": IDA, "what": "Yoga", "status": "confirmed" }),
    )
    .await;
    for (n, to) in [
        ("n7", json!({ "email": "ida@x.test" })),
        ("n8", json!({ "phone": "+919876543210" })),
    ] {
        let mut v = json!({ "subject": "Booked: Yoga", "kind": "booked", "booking": "k1", "body": "See you. See, move or cancel it: https://b.test/my#key" });
        v.as_object_mut()
            .unwrap()
            .extend(to.as_object().unwrap().clone());
        w.tell("bookings.notices.created", n, v).await;
    }
    // Not for the app: codes, the team's letters, tries, and what nobody can be told from.
    w.tell(
        "laundry.notices.created",
        "x1",
        json!({ "subject": "Code", "phone": IDA, "kind": "code", "body": "123456" }),
    )
    .await;
    w.tell(
        "bookings.notices.created",
        "x2",
        json!({ "subject": "Team", "phone": IDA, "kind": "team", "booking": "k1" }),
    )
    .await;
    w.tell(
        "ecomm.notices.created",
        "x3",
        json!({ "subject": "Back in stock", "email": "ida@x.test", "kind": "placed" }),
    )
    .await;
    w.tell(
        "ecomm.orders.created",
        "o9",
        json!({ "phone": IDA, "test": true }),
    )
    .await;
    w.tell("ecomm.notices.created", "x4", mail("placed", "o9", "A try"))
        .await;

    let ida = w.key(IDA, "Ida").await;
    let all = w.inbox(&ida, "").await;
    let mut names = titles(&all);
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "Booked: Yoga",
            "On its way",
            "Payment due",
            "Ready",
            "Receipt",
            "Your money back",
            "Your table"
        ]
    );
    let text = |t: &str| all.iter().find(|i| i["title"] == t).unwrap()["subtitle"].clone();
    assert_eq!(text("Ready"), "Hello Ida, order L1 is ready.");
    assert_eq!(text("On its way"), "Hello Ida");
    assert_eq!(text("Booked: Yoga"), "See you.");
    assert!(!json!(all).to_string().contains("://"));
    let pay = w.inbox(&ida, "?category=payments").await;
    assert_eq!(pay.len(), 3);
    assert_eq!(pay[0]["meta"][0], "Payments");
    let two = ok(w
        .app(Method::GET, "/me/inbox?page=2&pageSize=5", json!({}), &ida)
        .await);
    assert_eq!(
        (
            two["total"].as_i64(),
            two["items"].as_array().unwrap().len()
        ),
        (Some(7), 2)
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_reads_one_and_all() {
    let w = World::new().await;
    let ida = w.key(IDA, "Ida").await;
    assert_eq!(w.unread(&ida).await, 0);
    let empty = w.shows(&ida, "inbox").await;
    assert!(!words(&empty).contains("Mark all as read"));
    for n in 1..=3 {
        w.tell("salon.notices.created", &format!("s{n}"), json!({ "subject": format!("Visit {n}"), "phone": IDA, "kind": "reminder", "appointment": format!("a{n}"), "body": "Tomorrow.\nAt ten." })).await;
    }
    assert_eq!(w.unread(&ida).await, 3);
    let items = w.inbox(&ida, "").await;
    assert_eq!(items[0]["badge"]["text"], "New");
    let first = id(&items[0]);
    // Opening one reads it.
    let one = w.shows(&ida, &format!("inbox/{first}")).await;
    assert!(
        words(&one).contains("At ten.") && words(&one).contains("Bookings and visits"),
        "{one}"
    );
    assert_eq!(w.unread(&ida).await, 2);
    ok(w.app(
        Method::POST,
        &format!("/me/inbox/{}/read", id(&items[1])),
        json!({}),
        &ida,
    )
    .await);
    assert_eq!(w.unread(&ida).await, 1);
    let shown = w.shows(&ida, "inbox").await;
    assert!(words(&shown).contains("1 new"));
    let done = pressed(&shown, "Mark all as read");
    assert!(json!(done).to_string().contains("inbox.read"));
    let (method, url, body) = submit(&shown, "Mark all as read", &json!({}));
    assert_eq!(method, "POST");
    let path = url.strip_prefix("/api/public/customers/acme").unwrap();
    assert_eq!(ok(w.app(Method::POST, path, body, &ida).await)["read"], 1);
    assert_eq!(w.unread(&ida).await, 0);
    assert!(w.inbox(&ida, "").await.iter().all(|i| i["badge"].is_null()));
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_reads_the_inbox_of_somebody_else() {
    let w = World::new().await;
    w.tell("laundry.notices.created", "n1", json!({ "subject": "Ready", "phone": IDA, "kind": "ready", "order": "l1", "body": "It is ready." })).await;
    w.tell("ecomm.notices.created", "n2", json!({ "subject": "On its way", "email": "ida@x.test", "kind": "shipped", "order": "o1", "body": "Soon." })).await;
    let ida = w.key(IDA, "Ida").await;
    let ben = w.key(BEN, "Ben").await;
    let hers = id(&w.inbox(&ida, "").await[0]);
    // An email is not proof: writing somebody else's on one's own profile opens nothing.
    ok(
        w.app(Method::PUT, "/me", json!({ "email": "ida@x.test" }), &ben)
            .await,
    );
    assert!(w.inbox(&ben, "").await.is_empty());
    // Neither is what the team wrote on his record: only the phone he proved counts.
    let row = w
        .all("customers")
        .await
        .into_iter()
        .find(|c| c.values["name"] == "Ben")
        .unwrap();
    let ida_row = w
        .all("customers")
        .await
        .into_iter()
        .find(|c| c.values["name"] == "Ida")
        .unwrap();
    for (who, phone) in [(&ida_row, "9111111111"), (&row, IDA)] {
        let mut v = who.values.clone();
        v.insert("phone".into(), json!(phone));
        let one = format!("m/customers/{}", who.id);
        let now = ok(w
            .call(crate::tests::BOSS, Method::GET, &one, json!({}))
            .await);
        let version = now["record"]["version"]
            .as_i64()
            .or(now["version"].as_i64());
        ok(w.call(
            crate::tests::BOSS,
            Method::PUT,
            &one,
            json!({ "values": v, "version": version }),
        )
        .await);
    }
    assert!(w.inbox(&ben, "").await.is_empty());
    assert_eq!(w.unread(&ben).await, 0);
    for (method, path) in [
        (Method::GET, format!("/me/screens/inbox/{hers}")),
        (Method::POST, format!("/me/inbox/{hers}/read")),
    ] {
        assert_eq!(w.app(method, &path, json!({}), &ben).await.0, 404);
    }
    ok(w.app(Method::POST, "/me/inbox/read", json!({}), &ben).await);
    assert_eq!(w.unread(&ida).await, 1);
    for path in ["/me/inbox", "/me/inbox/count", "/me/screens/inbox"] {
        assert_eq!(w.app(Method::GET, path, json!({}), "").await.0, 401);
    }
    // The key of one organization is nothing in another.
    let other = "/api/public/customers/other/me/inbox";
    let said = Harness::call_with(
        &w.h,
        Method::GET,
        other,
        None,
        None,
        &[(portal_engine::customer::HEADER, &ida)],
    )
    .await;
    assert_eq!(said.0, 401);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tickets_points_and_offers_are_in_it_too() {
    let w = World::new().await;
    let ida = w.key(IDA, "Ida").await;
    let ticket = |status: &str| json!({ "subject": "Broken zip", "phone": IDA, "customer": "Ida", "status": status });
    w.changed("support.tickets.created", "t1", ticket("open"), json!([]))
        .await;
    w.changed(
        "support.tickets.updated",
        "t1",
        ticket("open"),
        json!(["lastMessageAt"]),
    )
    .await;
    w.changed(
        "support.tickets.updated",
        "t1",
        ticket("waiting-on-customer"),
        json!(["priority"]),
    )
    .await;
    assert_eq!(w.unread(&ida).await, 0);
    w.changed(
        "support.tickets.updated",
        "t1",
        ticket("waiting-on-customer"),
        json!(["status", "lastMessageAt"]),
    )
    .await;
    w.changed(
        "support.tickets.updated",
        "t1",
        ticket("resolved"),
        json!(["status"]),
    )
    .await;
    let mut nobody = ticket("resolved");
    nobody["phone"] = json!("");
    w.changed("support.tickets.updated", "t2", nobody, json!(["status"]))
        .await;
    let help = w.inbox(&ida, "?category=help").await;
    assert_eq!(titles(&help).len(), 2, "{help:?}");
    let one = w.shows(&ida, &format!("inbox/{}", id(&help[0]))).await;
    assert_eq!(pressed(&one, "Open")[0]["route"], "help/ticket/t1");

    w.rules(json!({ "loyaltyOn": true, "notifyCustomers": true }))
        .await;
    let c = w.all("customers").await.remove(0).id;
    ok(w.post(
        crate::tests::BOSS,
        &format!("people/{c}/points"),
        json!({ "points": 50, "reason": "Sorry" }),
    )
    .await);
    let points = w.inbox(&ida, "?category=points").await;
    assert_eq!(titles(&points), ["You got points"]);
    let segment = id(&ok(w
        .save("segments", json!({ "name": "All", "minPoints": 1 }))
        .await));
    ok(w.post(
        crate::tests::BOSS,
        &format!("segments/{segment}/message"),
        json!({ "subject": "Sale", "text": "Half price." }),
    )
    .await);
    assert_eq!(titles(&w.inbox(&ida, "?category=offers").await), ["Sale"]);
    // Everything the screens lead to is there.
    let skip = |route: &str| route.starts_with("help") || route.starts_with("profile");
    let seen = follow(&["inbox"], skip, async |link| match link {
        Link::Screen(route) => w.shows(&ida, route).await,
        Link::List(url) => ok(w
            .app(
                Method::GET,
                url.strip_prefix("/api/public/customers/acme").unwrap(),
                json!({}),
                &ida,
            )
            .await),
    })
    .await;
    assert_eq!(seen.len(), 6, "{seen:?}");
    w.h.drop().await;
}
