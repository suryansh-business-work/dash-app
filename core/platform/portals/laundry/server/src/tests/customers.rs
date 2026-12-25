use super::*;
use axum::body::Body;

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

/// The headers of the app of somebody who signed in at the Customers portal, as its event says it.
async fn from_customers(w: &World, name: &str, phone: &str) -> String {
    let key = portal_engine::customer::new_key();
    let v = json!({ "customer": "c-app", "name": name, "phone": phone, "app": "laundry", "status": "active",
        "until": format!("{}T00:00:00Z", day(30)), "keyHash": portal_engine::customer::fingerprint(&key) });
    let v = crate::kit::vals(v);
    portal_engine::customer::remember(&w.h.records, ORG, &v)
        .await
        .unwrap();
    key
}

impl World {
    async fn app(&self, key: &str, method: Method, path: &str) -> Said {
        let body = (method != Method::GET).then(|| json!({}));
        let path = format!("/api/public/laundry/{ORG}/me{path}");
        let headers = [("x-customer-session", key)];
        self.h.call_with(method, &path, body, None, &headers).await
    }

    /// What Integrations says of the payment page asked for last.
    async fn gateway(&self, kind: &str, values: Value) {
        let asked = self.h.told("laundry.payment-requests.created").await;
        let request = asked.last().unwrap()["requestId"].as_str().unwrap();
        let source = format!("laundry.payment-requests:{request}");
        let data = json!({ "id": "x", "source": source, "values": values });
        let ev = Envelope::new(kind, "integrations", ORG, "integrations@events", 0, data);
        self.h.send(ev).await;
    }

    /// Buys a plan in the app and pays it; the purchase.
    async fn buys(&self, key: &str, plan: &str) -> String {
        let path = format!("/plans/{plan}/buy");
        let bought = ok(self.app(key, Method::POST, &path).await);
        let captured = json!({ "status": "captured", "amount": 49_900, "currency": self.h.records.currency(ORG) });
        for _ in 0..2 {
            self.gateway("integrations.payments.updated", captured.clone())
                .await;
        }
        bought["purchase"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn packages_are_bought_paid_and_renewed_in_the_app() {
    let w = World::new().await;
    w.setup().await;
    let c = w.customer("Rhea", "+919800000702", None).await;
    let sold = json!({ "name": "Ironing 60", "price": 499, "pieces": 60, "services": ["i"], "carryOver": true, "active": true });
    let plan = w.add("plans", sold).await;
    let old = json!({ "name": "Old one", "price": 99, "kg": 5, "active": false });
    let old = w.add("plans", old).await;
    let key = from_customers(&w, "Rhea", "+919800000702").await;
    assert_eq!(w.app("nope", Method::GET, "").await.0, 401);
    let me = ok(w.app(&key, Method::GET, "").await);
    assert_eq!(me["customer"]["id"], c, "the same phone, the same customer");

    let shown = ok(w.app(&key, Method::GET, "/screens/plans").await).to_string();
    assert!(shown.contains("Subscribe and pay") && !shown.contains("Old one"));
    let gone = w
        .app(&key, Method::POST, &format!("/plans/{old}/buy"))
        .await;
    assert_eq!(gone.0, 409);

    // Asked twice, there is one page; it opens, and the money makes the package once.
    let path = format!("/plans/{plan}/buy");
    let first = ok(w.app(&key, Method::POST, &path).await);
    let again = ok(w.app(&key, Method::POST, &path).await);
    assert_eq!(first, again);
    let asked = w.h.told("laundry.payment-requests.created").await;
    assert_eq!(
        (asked.len(), asked[0]["amount"].as_i64()),
        (1, Some(49_900))
    );
    let back = asked[0]["returnUrl"].as_str().unwrap();
    let page = &back[back.find("/api/").unwrap()..];
    let (status, html) =
        w.h.with_headers(Method::GET, page, Body::empty(), &[])
            .await;
    assert!(status.is_success() && String::from_utf8_lossy(&html).contains("back to the app"));
    let screen = format!("/screens/{}", first["route"].as_str().unwrap());
    let open = json!({ "status": "open", "url": "https://pay.test/1" });
    w.gateway("integrations.checkouts.updated", open).await;
    let pay = ok(w.app(&key, Method::GET, &screen).await).to_string();
    assert!(pay.contains("https://pay.test/1"), "{pay}");
    assert!(w.all("subscriptions").await.is_empty(), "not paid yet");
    w.buys(&key, &plan).await;
    let pay = ok(w.app(&key, Method::GET, &screen).await).to_string();
    assert!(pay.contains("Thank you"), "{pay}");
    let all = w.all("subscriptions").await;
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].s("start"), all[0].f("paid")), (&*today(), 499.0));
    assert!(!all[0].yes("autoRenew"), "each month is paid first");

    // Renewed before it ends: the next month begins the day after.
    let shown = ok(w.app(&key, Method::GET, "/screens/plans").await).to_string();
    assert!(shown.contains("Renew and pay") && shown.contains("60 of 60 pieces left"));
    w.buys(&key, &plan).await;
    let mut all = w.all("subscriptions").await;
    all.sort_by(|a, b| a.s("start").cmp(b.s("start")));
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].s("start"), add_days(all[0].s("end"), 1));
    let shown = ok(w.app(&key, Method::GET, "/screens/plans").await).to_string();
    assert!(shown.contains("Starts later"));

    // Somebody else sees none of it.
    let other = from_customers(&w, "Arjun", "+919800000799").await;
    assert_eq!(w.app(&other, Method::GET, &screen).await.0, 404);
    let stop = format!("/packages/{}/stop", all[0].id);
    assert_eq!(w.app(&other, Method::POST, &stop).await.0, 404);
    let home = ok(w.app(&other, Method::GET, "/screens/home").await).to_string();
    assert!(home.contains("Hello Arjun"), "a new customer: {home}");
    for route in ["pickup", "profile"] {
        ok(w.app(&other, Method::GET, &format!("/screens/{route}"))
            .await);
    }
    let none = w.app(&other, Method::GET, "/screens/nothing").await;
    assert_eq!(none.0, 404);
    w.h.drop().await;
}

#[tokio::test]
async fn a_paid_month_replaces_the_one_that_renews_and_takes_what_was_left() {
    let w = World::new().await;
    w.setup().await;
    let c = w.customer("Rhea", "+919800000702", None).await;
    let sold = json!({ "name": "Ironing 60", "price": 499, "pieces": 60, "services": ["i"], "carryOver": true, "active": true });
    let plan = w.add("plans", sold).await;
    let key = from_customers(&w, "Rhea", "+919800000702").await;
    let sub = json!({ "customer": c, "plan": plan, "start": day(-5) });
    let staff = ok(w.hand(Method::POST, "laundry/subscriptions", sub).await);
    let staff = id(&staff);
    let set = async |sub: &str, v: Value| {
        let by = portal_engine::records::Actor::person(BOSS);
        let v = crate::kit::vals(v);
        crate::kit::patch(&w.h.records, ORG, "subscriptions", sub, &v, &by)
            .await
            .unwrap();
    };

    // One that renews by itself can be stopped, and is when the next month is paid.
    let shown = ok(w.app(&key, Method::GET, "/screens/plans").await).to_string();
    assert!(shown.contains("Renews by itself"), "{shown}");
    ok(
        w.app(&key, Method::POST, &format!("/packages/{staff}/stop"))
            .await,
    );
    assert!(!w.rec("subscriptions", &staff).await.yes("autoRenew"));
    set(&staff, json!({ "autoRenew": true })).await;
    w.buys(&key, &plan).await;
    assert!(!w.rec("subscriptions", &staff).await.yes("autoRenew"));

    // The old month ends with pieces left: they move to the paid one, and no third month appears.
    let next = w.all("subscriptions").await;
    let next = next.iter().find(|s| s.id != staff).unwrap().id.clone();
    let over = json!({ "end": day(-1), "piecesLeft": 7 });
    set(&staff, over).await;
    set(&next, json!({ "start": today() })).await;
    crate::subs::round(&w.h.records, ORG).await.unwrap();
    assert_eq!(w.rec("subscriptions", &next).await.f("piecesLeft"), 67.0);
    assert_eq!(w.all("subscriptions").await.len(), 2);

    // Used up in the middle of the month: a new one begins today.
    set(&next, json!({ "status": "used-up", "piecesLeft": 0 })).await;
    let shown = ok(w.app(&key, Method::GET, "/screens/plans").await).to_string();
    assert!(shown.contains("Used up"), "{shown}");
    let bought = w.buys(&key, &plan).await;
    assert_eq!(w.rec("subscriptions", &next).await.s("status"), "ended");
    let made = |all: Vec<RecordView>| all.iter().filter(|s| s.s("status") == "active").count();
    assert_eq!(made(w.all("subscriptions").await), 1);

    // Money that came while the package could not be made is found by the clock, once.
    let coll =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(crate::buy::COLL);
    let one = mongodb::bson::doc! { "_id": &bought };
    let undone = mongodb::bson::doc! { "$set": { "done": false } };
    coll.update_one(one, undone).await.unwrap();
    crate::buy::finish(&w.h.records, ORG).await.unwrap();
    assert_eq!(made(w.all("subscriptions").await), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_package_is_used_shown_stopped_and_ends() {
    let w = World::new().await;
    let s = w.setup().await;
    let c = w.customer("Rhea", "+919800000702", None).await;
    let sold = json!({ "name": "Ironing 10", "price": 499, "pieces": 10, "services": ["i"], "carryOver": true, "active": true });
    let plan = w.add("plans", sold).await;
    let key = from_customers(&w, "Rhea", "+919800000702").await;
    let sees = async |route: &str| {
        let path = format!("/screens/{route}");
        ok(w.app(&key, Method::GET, &path).await).to_string()
    };

    // Bought and paid: an order at the counter takes from it, and both screens say what is left.
    w.buys(&key, &plan).await;
    let bought = w.all("subscriptions").await[0].id.clone();
    let items = json!([line(&s.shirt, &s.iron, 4)]);
    let (order, _) = w
        .order(json!({ "branch": s.a, "customer": c, "items": items }))
        .await;
    assert_eq!(w.rec("orders", &order).await.f("total"), 0.0);
    for route in ["home", "plans"] {
        let shown = sees(route).await;
        assert!(shown.contains("6 of 10 pieces left"), "{route}: {shown}");
    }
    // A cancelled order gives its pieces back.
    let undo = format!("laundry/orders/{order}/cancel");
    let why = json!({ "reason": "Changed their mind" });
    ok(w.hand(Method::POST, &undo, why).await);
    assert!(sees("plans").await.contains("10 of 10 pieces left"));

    let ends = async |id: &str| {
        let by = portal_engine::records::Actor::person(BOSS);
        let v = crate::kit::vals(json!({ "start": day(-30), "end": day(-1), "piecesLeft": 3 }));
        crate::kit::patch(&w.h.records, ORG, "subscriptions", id, &v, &by)
            .await
            .unwrap();
    };
    // It never renewed by itself, so after its month there is none, and a new one can be bought.
    ends(&bought).await;
    assert_eq!(crate::subs::round(&w.h.records, ORG).await.unwrap(), 0);
    assert_eq!(w.rec("subscriptions", &bought).await.s("status"), "ended");
    let shown = sees("plans").await;
    assert!(shown.contains("Subscribe and pay") && !shown.contains("Renew and pay"));
    assert!(!sees("home").await.contains("pieces left"));

    // One that the branch sold renews by itself until the customer stops it.
    let sold = json!({ "customer": c, "plan": plan, "start": today() });
    let renews = id(&ok(w
        .hand(Method::POST, "laundry/subscriptions", sold)
        .await));
    ends(&renews).await;
    assert_eq!(crate::subs::round(&w.h.records, ORG).await.unwrap(), 1);
    let live = async || {
        let all = w.all("subscriptions").await;
        let live = all.into_iter().filter(|x| x.s("status") == "active");
        live.collect::<Vec<_>>()
    };
    let next = live().await.remove(0);
    assert!(sees("plans").await.contains("13 of 13 pieces left"));
    let stop = format!("/packages/{}/stop", next.id);
    ok(w.app(&key, Method::POST, &stop).await);
    assert!(!sees("plans").await.contains("Renews by itself"));
    ends(&next.id).await;
    assert_eq!(crate::subs::round(&w.h.records, ORG).await.unwrap(), 0);
    assert!(live().await.is_empty(), "stopped");

    // The month is over and the next one is paid before the round comes: one package, with what was left.
    let sold = json!({ "customer": c, "plan": plan, "start": today() });
    let last = id(&ok(w
        .hand(Method::POST, "laundry/subscriptions", sold)
        .await));
    ends(&last).await;
    w.buys(&key, &plan).await;
    assert_eq!(crate::subs::round(&w.h.records, ORG).await.unwrap(), 0);
    let live = live().await;
    assert_eq!(live.len(), 1);
    assert_eq!((live[0].f("paid"), live[0].f("piecesLeft")), (499.0, 13.0));
    let none = w.app(&key, Method::POST, "/packages/none/stop").await;
    assert_eq!(none.0, 404);
    w.h.drop().await;
}
