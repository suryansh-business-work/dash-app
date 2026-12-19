//! Subscribe and save: what the shop offers, what the shopper changes, and the clock that orders once.

use super::accounts::shop_with_accounts;
use super::store::{checkout, key};
use super::tools::Tools;
use super::*;
use crate::subscriptions::{COLL, sweep};

const ASHA: &str = "asha@example.com";
const MINE: &str = "/account/subscriptions";
const CHANGE: &str = "/account/subscriptions/change";
const DAY: i64 = 86_400_000;
const NOT_OFFERED: &str = "The shop does not offer this as a subscription.";

/// What Asha sends to get two mugs every four weeks.
fn mugs(how: &str) -> Value {
    json!({
        "variant": "MUG", "quantity": 2, "weeks": 4, "how": how, "name": "Asha Rao", "phone": "+91 98765 43210",
        "delivery": { "line1": "1 High Street", "city": "Pune", "country": "India", "postalCode": "411001" },
    })
}

impl World {
    /// Lets the next order of every subscription be due since `hours`.
    async fn due(&self, hours: i64) {
        self.older(COLL, "nextAt", hours).await;
    }
    async fn clock(&self) {
        sweep(self.h.records.clone()).await.unwrap();
    }
    async fn mine(&self, cookie: &str) -> Value {
        self.shopper(cookie, MINE, None).await["items"][0].clone()
    }
    async fn changed(&self, cookie: &str, id: &Value, change: Value) -> (StatusCode, Value) {
        let body = json!({ "id": id, "change": change });
        self.as_shopper(cookie, CHANGE, Some(body)).await
    }
    async fn mug(&self, body: Value) {
        let id = self.seen("/products/mug").await["id"].clone();
        let path = format!("/products/{}", id.as_str().unwrap());
        let (s, v) = self
            .call(&self.member, Method::PUT, &path, Some(body))
            .await;
        assert_eq!(s, OK, "{v}");
    }
}

/// Mugs for 100 that can be subscribed to for 10% less, and Asha, who signed in.
async fn offering() -> (World, String) {
    let w = shop_with_accounts().await;
    w.settings(json!({ "subscriptionsOn": true })).await;
    w.mug(json!({ "subscribe": { "on": true } })).await;
    let (asha, _) = w.signed(ASHA, json!({ "name": "Asha" })).await;
    (w, asha)
}

/// Days from now until the next order.
fn days_left(s: &Value) -> i64 {
    let at = crate::util::millis(s["nextAt"].as_str().unwrap()).unwrap();
    (at - crate::util::now_ms() + DAY / 2) / DAY
}

#[tokio::test]
async fn the_shop_says_what_can_be_subscribed_to() {
    let w = shop_with_accounts().await;
    let offer = async || w.seen("/products/mug").await["subscribe"].clone();
    w.mug(json!({ "subscribe": { "on": true, "weeks": [6, 1, 6], "percent": 0 } }))
        .await;
    assert!(offer().await.is_null(), "the shop has none");
    let (asha, _) = w.signed(ASHA, json!({ "name": "Asha" })).await;
    let (s, v) = w.as_shopper(&asha, MINE, Some(mugs("remind"))).await;
    assert_eq!((s, &v["error"]), (CONFLICT, &json!(NOT_OFFERED)));
    w.settings(
        json!({ "subscriptionsOn": true, "subscriptionWeeks": [4, 2], "subscriptionPercent": 15 }),
    )
    .await;
    assert_eq!(offer().await, json!({ "weeks": [1, 6], "percent": 0 }));
    assert_eq!(w.seen("").await["subscriptionsOn"], true);
    w.mug(json!({ "subscribe": { "on": true } })).await;
    assert_eq!(offer().await, json!({ "weeks": [2, 4], "percent": 15 }));
    // Another change of the product leaves it as it is.
    w.mug(json!({ "values": { "badge": "New" } })).await;
    assert!(offer().await.is_object());
    let id = w.seen("/products/mug").await["id"].clone();
    let path = format!("/products/{}", id.as_str().unwrap());
    for (bad, field) in [
        (json!({ "on": true, "weeks": [0] }), "subscribe.weeks"),
        (json!({ "on": true, "percent": 91 }), "subscribe.percent"),
    ] {
        let body = Some(json!({ "subscribe": bad }));
        let (s, v) = w.call(&w.member, Method::PUT, &path, body).await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    w.settings(json!({ "testOn": true })).await;
    assert!(offer().await.is_null(), "nothing is sold in a test");
    w.h.drop().await;
}

#[tokio::test]
async fn the_clock_orders_once() {
    let (w, asha) = offering().await;
    w.settings(json!({ "customerEmails": true, "cartsOn": true }))
        .await;
    // Guests have no subscriptions, and what is missing is said.
    assert_ne!(w.form(MINE, mugs("delivery")).await.0, OK);
    for (k, v, field) in [
        ("quantity", json!(0), "quantity"),
        ("weeks", json!(3), "weeks"),
        ("phone", json!(" "), "phone"),
        (
            "delivery",
            json!({ "city": "Pune", "country": "India" }),
            "delivery.line1",
        ),
    ] {
        let mut b = mugs("delivery");
        b[k] = v;
        let (s, v) = w.as_shopper(&asha, MINE, Some(b)).await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let made = w.shopper(&asha, MINE, Some(mugs("delivery"))).await;
    assert_eq!(
        (
            &made["status"],
            &made["runs"],
            &made["price"],
            &made["title"]
        ),
        (&json!("active"), &json!(1), &json!(90), &json!("Mug"))
    );
    assert_eq!(days_left(&made), 28);
    let orders = w.list("orders").await;
    assert_eq!(orders.len(), 1);
    assert_eq!(
        (&orders[0]["total"], &orders[0]["channel"]),
        (&json!(180.0), &json!("website"))
    );
    assert_eq!(orders[0]["payOnDelivery"], true);
    let (s, v) = w.as_shopper(&asha, MINE, Some(mugs("delivery"))).await;
    assert_eq!(s, CONFLICT, "{v}");
    w.clock().await;
    assert_eq!(w.list("orders").await.len(), 1, "not due");

    // The cart she is filling is not what the clock orders.
    let keep = json!({ "email": "", "lines": [{ "variant": "MUG", "quantity": 5 }] });
    w.shopper(&asha, "/cart/keep", Some(keep)).await;
    w.due(1).await;
    // Four servers look at the same moment.
    let r = &w.h.records;
    let (a, b, c, d) = tokio::join!(
        sweep(r.clone()),
        sweep(r.clone()),
        sweep(r.clone()),
        sweep(r.clone())
    );
    for one in [a, b, c, d] {
        one.unwrap();
    }
    w.clock().await;
    let orders = w.list("orders").await;
    assert_eq!(orders.len(), 2, "one order for one day");
    assert_eq!(w.get("/carts").await["open"], 1);
    let s = w.mine(&asha).await;
    assert_eq!(
        (&s["runs"], &s["status"], days_left(&s)),
        (&json!(2), &json!("active"), 28)
    );
    assert!(s["failures"].is_null(), "that is for the shop");
    let newest = orders
        .iter()
        .find(|o| o["number"] == s["order"])
        .expect("the newest order");
    let id = w.order_id(&newest["number"]).await;
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(o["subscription"], s["id"], "{o}");
    let mug = w.seen("/products/mug").await["id"].clone();
    assert_eq!(w.stock_of(mug.as_str().unwrap()).await, 46);
    w.h.drop().await;
}

#[tokio::test]
async fn what_cannot_be_ordered_is_tried_again_and_then_pauses() {
    let (w, asha) = offering().await;
    let id = w.seen("/products/mug").await["id"].clone();
    let path = format!("/products/{}", id.as_str().unwrap());
    let stock = async |n: i64| {
        let has = w.stock_of(id.as_str().unwrap()).await;
        let line = json!({ "variant": "MUG", "change": n - has });
        w.done("/stock", json!({ "lines": [line], "why": "stock-count" }))
            .await;
    };
    stock(1).await;
    let (s, v) = w.as_shopper(&asha, MINE, Some(mugs("delivery"))).await;
    assert_eq!(s, CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Only 1"), "{v}");
    assert!(w.mine(&asha).await.is_null(), "no order, no subscription");
    stock(2).await;
    w.shopper(&asha, MINE, Some(mugs("delivery"))).await;
    for n in 1..=2 {
        w.due(1).await;
        w.clock().await;
        w.clock().await;
        let all = w.get("/subscriptions?status=failing").await;
        assert_eq!(
            (&all["failing"], &all["items"][0]["failures"]),
            (&json!(1), &json!(n)),
            "{all}"
        );
        assert_eq!(days_left(&all["items"][0]), 1, "tomorrow again");
    }
    assert!(w.letters("subscription", ASHA).await.is_empty());
    w.settings(json!({ "customerEmails": true })).await;
    w.due(1).await;
    w.clock().await;
    let s = w.mine(&asha).await;
    assert_eq!(s["status"], "paused", "{s}");
    let letter = w.letter("subscription", ASHA).await;
    assert!(letter.contains("Sold out."), "{letter}");
    assert_eq!(w.list("orders").await.len(), 1);

    // More came in: it goes on, and a success forgets the failures.
    stock(9).await;
    let (s, v) = w
        .changed(&asha, &s["id"], json!({ "what": "resume" }))
        .await;
    assert_eq!((s, &v["status"]), (OK, &json!("active")), "{v}");
    assert_eq!(days_left(&v), 1);
    w.due(1).await;
    w.clock().await;
    assert_eq!(w.list("orders").await.len(), 2);
    assert_eq!(w.get("/subscriptions").await["failing"], 0);

    // The shop stops offering it: that pauses at once.
    let off = json!({ "subscribe": { "on": false } });
    let (s, v) = w.call(&w.member, Method::PUT, &path, Some(off)).await;
    assert_eq!(s, OK, "{v}");
    w.due(1).await;
    w.clock().await;
    let s = w.mine(&asha).await;
    assert_eq!(
        (&s["status"], &s["offered"]),
        (&json!("paused"), &json!([]))
    );
    let (code, _) = w
        .changed(&asha, &s["id"], json!({ "what": "resume" }))
        .await;
    assert_eq!(code, CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn the_last_piece_goes_to_one_of_two_subscribers() {
    let (w, asha) = offering().await;
    let (bela, _) = w
        .signed("bela@example.com", json!({ "name": "Bela" }))
        .await;
    for who in [&asha, &bela] {
        w.shopper(who, MINE, Some(mugs("delivery"))).await;
    }
    // 46 are left; three are enough for one of them.
    let line = json!({ "variant": "MUG", "change": -43 });
    w.done("/stock", json!({ "lines": [line], "why": "stock-count" }))
        .await;
    w.due(1).await;
    let r = &w.h.records;
    let (a, b) = tokio::join!(sweep(r.clone()), sweep(r.clone()));
    a.unwrap();
    b.unwrap();
    assert_eq!(w.list("orders").await.len(), 3);
    let all = w.get("/subscriptions").await;
    assert_eq!((&all["active"], &all["failing"]), (&json!(2), &json!(1)));
    let mug = w.seen("/products/mug").await["id"].clone();
    assert_eq!(w.stock_of(mug.as_str().unwrap()).await, 1);
    w.h.drop().await;
}

#[tokio::test]
async fn reminders_and_ordering_by_hand() {
    let (w, asha) = offering().await;
    w.settings(json!({ "customerEmails": true })).await;
    let made = w.shopper(&asha, MINE, Some(mugs("remind"))).await;
    assert_eq!((&made["runs"], days_left(&made)), (&json!(0), 28));
    assert!(w.list("orders").await.is_empty());
    w.due(1).await;
    let r = &w.h.records;
    let (a, b) = tokio::join!(sweep(r.clone()), sweep(r.clone()));
    a.unwrap();
    b.unwrap();
    let letters = w.letters("subscription", ASHA).await;
    assert_eq!(letters.len(), 1, "one reminder");
    assert!(letters[0].contains("every 4 weeks"), "{}", letters[0]);

    // The price is the subscriber's: for her, with her subscription, and not for anybody else.
    let id = &made["id"];
    let cart = json!({ "lines": [{ "variant": "MUG", "quantity": 1 }], "subscription": id });
    let q = w.shopper(&asha, "/cart", Some(cart.clone())).await;
    assert_eq!(
        (
            &q["total"],
            &q["lines"][0]["compareAtPrice"],
            &q["lines"][0]["subscribed"]
        ),
        (&json!(90), &json!(100), &json!(10))
    );
    let (bela, _) = w
        .signed("bela@example.com", json!({ "name": "Bela" }))
        .await;
    assert_eq!(
        w.shopper(&bela, "/cart", Some(cart.clone())).await["total"],
        100
    );
    assert_eq!(w.sent("/cart", cart).await["total"], 100);
    let mut o = checkout(&key(1), &[("MUG", 1)]);
    (o["subscription"], o["total"]) = (id.clone(), json!(90));
    let mut hers = o.clone();
    hers["key"] = json!(key(2));
    let (s, v) = w.as_shopper(&bela, "/orders", Some(hers)).await;
    assert_eq!(s, CONFLICT, "{v}");

    w.older(COLL, "nextAt", -48).await;
    let placed = w.shopper(&asha, "/orders", Some(o.clone())).await;
    assert_eq!(placed["total"], 90);
    assert_eq!(
        w.shopper(&asha, "/orders", Some(o)).await["number"],
        placed["number"]
    );
    let s = w.mine(&asha).await;
    assert_eq!(
        (&s["order"], &s["runs"], days_left(&s)),
        (&placed["number"], &json!(1), 28)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn shoppers_change_only_their_own() {
    let (w, asha) = offering().await;
    let s = w.shopper(&asha, MINE, Some(mugs("remind"))).await;
    let id = &s["id"];
    let (bela, _) = w
        .signed("bela@example.com", json!({ "name": "Bela" }))
        .await;
    assert_eq!(w.shopper(&bela, MINE, None).await["items"], json!([]));
    for (who, what) in [(&bela, id), (&asha, &json!("none"))] {
        let (s, _) = w.changed(who, what, json!({ "what": "cancel" })).await;
        assert_eq!(s, NOT_FOUND);
    }
    let (s, v) = w.changed(&asha, id, json!({ "what": "skip" })).await;
    assert_eq!((s, days_left(&v)), (OK, 56), "{v}");
    let save = json!({ "quantity": 3, "weeks": 2, "how": "delivery", "phone": "1", "delivery": { "line1": "2 Low Street", "city": "Pune", "country": "India" } });
    let (s, v) = w.changed(&asha, id, save).await;
    assert_eq!(
        (s, &v["quantity"], &v["delivery"]["line1"]),
        (OK, &json!(3), &json!("2 Low Street")),
        "{v}"
    );
    w.settings(json!({ "codOn": false })).await;
    let problem = json!({ "weeks": 3, "phone": "", "quantity": 101 });
    let (s, v) = w.changed(&asha, id, problem).await;
    assert_eq!(s, INVALID);
    for k in ["weeks", "phone", "quantity", "how"] {
        assert!(v["fields"][k].is_string(), "{k}: {v}");
    }
    for (what, status, then) in [
        ("resume", CONFLICT, ""),
        ("pause", OK, "paused"),
        ("pause", CONFLICT, ""),
        ("skip", CONFLICT, ""),
        ("resume", OK, "active"),
        ("cancel", OK, "cancelled"),
        ("save", CONFLICT, ""),
    ] {
        let (s, v) = w.changed(&asha, id, json!({ "what": what })).await;
        assert_eq!(s, status, "{what}: {v}");
        if s == OK {
            assert_eq!(v["status"], then, "{what}");
        }
    }
    w.due(1).await;
    w.clock().await;
    assert!(w.list("orders").await.is_empty(), "it was cancelled");
    // She may start again.
    w.shopper(&asha, MINE, Some(mugs("remind"))).await;
    assert_eq!(w.mine(&asha).await["status"], "active");
    // A shop that closed orders nothing and forgets nothing.
    w.due(1).await;
    w.settings(json!({ "open": false, "codOn": true })).await;
    w.clock().await;
    assert!(days_left(&w.mine(&asha).await) <= 0);
    w.h.drop().await;
}

#[tokio::test]
async fn the_desk_sees_and_changes_them() {
    let (w, asha) = offering().await;
    w.settings(json!({ "customerEmails": true })).await;
    let id = w.shopper(&asha, MINE, Some(mugs("remind"))).await["id"].clone();
    let path = format!("/subscriptions/{}", id.as_str().unwrap());
    let all = w.get("/subscriptions?q=asha&status=active").await;
    assert_eq!((&all["total"], &all["soon"]), (&json!(1), &json!(0)));
    assert_eq!(all["items"][0]["email"], ASHA);
    let customer = w.customer(ASHA).await;
    for (q, n) in [
        ("q=nobody".to_owned(), 0),
        ("status=paused".into(), 0),
        (format!("customer={customer}"), 1),
    ] {
        assert_eq!(w.get(&format!("/subscriptions?{q}")).await["total"], n);
    }
    let v = w.done(&path, json!({ "what": "pause" })).await;
    let by = v["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (&v["status"], &by["by"]),
        (&json!("paused"), &json!("mina@acme.com"))
    );
    assert!(
        w.letter("subscription", ASHA)
            .await
            .contains("2 x Mug: paused.")
    );
    let hers = w.mine(&asha).await;
    assert!(
        !hers.to_string().contains("mina@"),
        "nobody's address: {hers}"
    );
    w.refused(&path, json!({ "what": "eat" }), BAD, "").await;

    // Another organization sees and reaches nothing.
    let other = |method: Method, path: &str, body: Option<Value>| {
        let path = format!("/api/o/other/shop{path}");
        let who = &w.other;
        let h = &w.h;
        async move { h.call(method, &path, body, Some(who)).await }
    };
    let (_, v) = other(Method::GET, "/subscriptions", None).await;
    assert_eq!((&v["total"], &v["paused"]), (&json!(0), &json!(0)));
    let (s, _) = other(Method::GET, &path, None).await;
    assert_eq!(s, NOT_FOUND);
    let (s, _) = other(Method::POST, &path, Some(json!({ "what": "cancel" }))).await;
    assert_eq!(s, NOT_FOUND);
    let (s, _) = w.call(&w.other, Method::GET, &path, None).await;
    assert!(s == FORBIDDEN || s == NOT_FOUND, "{s}");

    let mut t = Tools(w.h.mcp().await);
    let list = t
        .read("list_subscriptions", json!({ "status": "paused" }))
        .await;
    assert_eq!(list["total"], 1);
    let one = t.read("get_subscription", json!({ "id": id })).await;
    assert_eq!(one["status"], "paused");
    let args = json!({ "id": id, "change": { "what": "cancel" } });
    let e = t
        .tried(
            "change_subscription",
            args.clone(),
            json!({ "reason": "x" }),
        )
        .await;
    assert!(e.unwrap_err().contains("confirm"));
    let gone = t.confirmed("change_subscription", args).await;
    assert_eq!(
        (&gone["status"], &gone["nextAt"]),
        (&json!("cancelled"), &Value::Null)
    );
    w.h.drop().await;
}
