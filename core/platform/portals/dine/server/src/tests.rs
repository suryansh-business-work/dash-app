//! The portal as its team, guests at a table, the food app, the other portals and AI apps use it, against a real MongoDB.

use crate::kit::{Get, now_ms, stamp};
use crate::{DEFINITION, Dine};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::customer::{HEADER, fingerprint, new_key};
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

mod apps;
mod market;

const ORG: &str = "acme";
const BOSS: &str = "owner@acme.test";
const HAND: &str = "waiter@acme.test";

type Said = (StatusCode, Value);

fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

fn id(v: &Value) -> String {
    v["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no id in {v}"))
        .to_owned()
}

/// The problem with one field of a 422.
fn field(said: &Said, name: &str) -> String {
    assert_eq!(said.0, 422, "{}", said.1);
    said.1["fields"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no {name} in {}", said.1))
        .to_owned()
}

fn tomorrow() -> String {
    add_days(&stamp(now_ms())[..10], 1)
}

/// A restaurant that is always open, with two tables, a pizza in two sizes, and a cola that needs no cooking.
struct World {
    h: Harness,
    place: String,
    two: String,
    four: String,
    pizza: String,
    small: String,
    large: String,
    olives: String,
    cola: String,
}

impl World {
    async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Dine))).await;
        for org in [ORG, "other"] {
            h.send(org_event(org, 1, org)).await;
        }
        h.send(member_event(ORG, BOSS, "owner", &["dine"], 1)).await;
        h.send(member_event(ORG, HAND, "member", &["dine"], 1))
            .await;
        let mut w = Self {
            h,
            place: String::new(),
            two: String::new(),
            four: String::new(),
            pizza: String::new(),
            small: String::new(),
            large: String::new(),
            olives: String::new(),
            cola: String::new(),
        };
        w.place = w.make("branches", json!({
            "name": "Casa", "city": "Lucknow", "opens": "00:00", "closes": "23:59", "takes": ["dine-in", "takeaway", "delivery"], "minOrder": 200,
            "deliveryFee": 40, "packing": 10, "listed": true, "minutes": 30,
        })).await;
        w.two = w
            .make(
                "tables",
                json!({ "name": "T1", "branch": w.place, "seats": 2, "status": "free" }),
            )
            .await;
        w.four = w
            .make(
                "tables",
                json!({ "name": "T2", "branch": w.place, "seats": 4, "status": "free" }),
            )
            .await;
        w.pizza = w.make("dishes", json!({ "name": "Pizza", "category": "mains", "price": 200, "taxPercent": 5, "diet": "veg", "station": "kitchen" })).await;
        w.cola = w.make("dishes", json!({ "name": "Cola", "category": "drinks", "price": 50, "taxPercent": 18, "diet": "veg" })).await;
        for (name, group, price, pick) in [
            ("Small", "Size", 0, "one"),
            ("Large", "Size", 100, "one"),
            ("Olives", "Extras", 30, "any"),
        ] {
            let made = w.make("choices", json!({ "name": name, "dish": w.pizza, "group": group, "price": price, "pick": pick })).await;
            match name {
                "Small" => w.small = made,
                "Large" => w.large = made,
                _ => w.olives = made,
            }
        }
        w
    }

    async fn call(&self, who: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call(
                method,
                &format!("/api/o/{ORG}/{path}"),
                body,
                Some(&sso(who, false)),
            )
            .await
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> Said {
        self.call(who, Method::POST, &format!("dine/{path}"), body)
            .await
    }

    async fn get(&self, path: &str) -> Value {
        ok(self
            .call(HAND, Method::GET, &format!("dine/{path}"), json!({}))
            .await)
    }

    async fn save(&self, module: &str, v: Value) -> Said {
        self.call(
            BOSS,
            Method::POST,
            &format!("m/{module}"),
            json!({ "values": v }),
        )
        .await
    }

    async fn make(&self, module: &str, v: Value) -> String {
        id(&ok(self.save(module, v).await))
    }

    async fn rules(&self, more: Value) {
        let mut rules = self.get("settings").await;
        for (k, v) in more.as_object().unwrap() {
            rules[k] = v.clone();
        }
        ok(self.call(BOSS, Method::PUT, "dine/settings", rules).await);
    }

    async fn all(&self, module: &str) -> Vec<RecordView> {
        self.h
            .records
            .all(ORG, module, &serde_json::Map::new())
            .await
            .unwrap()
    }

    async fn one(&self, module: &str, id: &str) -> RecordView {
        self.h.records.get(ORG, module, id).await.unwrap().unwrap()
    }

    async fn public(&self, method: Method, path: &str, body: Value, key: &str) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call_with(
                method,
                &format!("/api/public/dine/{ORG}{path}"),
                body,
                None,
                &[(HEADER, key)],
            )
            .await
    }

    async fn tell(&self, kind: &str, source: Value, v: Value) {
        let data =
            json!({ "id": "x1", "title": "x", "values": v, "changed": [], "source": source });
        let from = kind.split('.').next().unwrap();
        self.h
            .send(Envelope::new(kind, from, ORG, "system", 0, data))
            .await;
    }

    /// Someone signed in to the food app, as the Customers portal says.
    async fn guest(&self, customer: &str) -> String {
        let key = new_key();
        let v = json!({ "name": "Ida Moe", "customer": customer, "phone": "+919876543210", "app": "food", "status": "active", "until": stamp(now_ms() + 86_400_000), "keyHash": fingerprint(&key) });
        self.tell("customers.sign-ins.created", json!(null), v)
            .await;
        key
    }

    /// Two large pizzas with olives.
    fn pizzas(&self) -> Value {
        json!([{ "dish": self.pizza, "quantity": 2, "choices": [self.large, self.olives], "note": "crisp" }])
    }

    async fn code(&self, table: &str) -> String {
        self.one("tables", table).await.s("code").to_owned()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_table_eats_and_pays() {
    let w = World::new().await;
    let new = json!({ "kind": "dine-in", "table": w.two, "guestName": "Ida", "lines": [{ "dish": w.pizza, "quantity": 1, "choices": [w.small] }, { "dish": w.cola, "quantity": 2 }] });
    let page = ok(w.post(HAND, "orders", new).await);
    let order = id(&page["order"]);
    let v = &page["order"]["values"];
    assert_eq!(
        (
            v["number"].as_str(),
            v["status"].as_str(),
            v["origin"].as_str()
        ),
        (Some("D1001"), Some("preparing"), Some("counter"))
    );
    assert_eq!(
        (
            v["subtotal"].as_f64(),
            v["tax"].as_f64(),
            v["total"].as_f64()
        ),
        (Some(300.0), Some(28.0), Some(328.0))
    );
    assert_eq!(v["items"], "1 × Pizza (Small)\n2 × Cola");
    assert_eq!(
        page["tickets"].as_array().unwrap().len(),
        1,
        "the cola needs no cooking"
    );
    assert_eq!(w.one("tables", &w.two).await.s("status"), "busy");

    // More dishes make another ticket; the first is taken off as long as the kitchen has not begun.
    let page = ok(w
        .post(
            HAND,
            &format!("orders/{order}/add"),
            json!({ "lines": w.pizzas() }),
        )
        .await);
    assert_eq!(page["order"]["values"]["subtotal"], 960.0);
    let kitchen = w
        .get(&format!("kitchen?branch={}&station=kitchen", w.place))
        .await;
    let tickets = kitchen["tickets"].as_array().unwrap();
    assert_eq!(
        tickets[1]["values"]["items"],
        "2 × Pizza (Large, Olives; crisp)"
    );
    assert_eq!(tickets[0]["values"]["place"], "T1");
    let first = page["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["values"]["options"] == "Small")
        .map(id)
        .unwrap();
    let page = ok(w
        .post(
            HAND,
            &format!("orders/{order}/take-off"),
            json!({ "line": first }),
        )
        .await);
    assert_eq!(page["order"]["values"]["subtotal"], 760.0);
    assert_eq!(page["tickets"][0]["values"]["status"], "cancelled");

    let ticket = id(&page["tickets"][1]);
    ok(w.post(HAND, &format!("tickets/{ticket}/bump"), json!({}))
        .await);
    let line = page["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["values"]["what"] == "Pizza")
        .map(id)
        .unwrap();
    let late = json!({ "line": line });
    assert_eq!(
        w.post(HAND, &format!("orders/{order}/take-off"), late)
            .await
            .0,
        403
    );
    ok(w.post(HAND, &format!("tickets/{ticket}/bump"), json!({}))
        .await);
    assert_eq!(w.one("orders", &order).await.s("status"), "ready");
    ok(w.post(HAND, &format!("tickets/{ticket}/recall"), json!({}))
        .await);
    assert_eq!(w.one("orders", &order).await.s("status"), "preparing");
    for _ in 0..2 {
        ok(w.post(HAND, &format!("tickets/{ticket}/bump"), json!({}))
            .await);
    }
    assert_eq!(
        w.post(HAND, &format!("tickets/{ticket}/bump"), json!({}))
            .await
            .0,
        409
    );
    assert_eq!(
        w.post(HAND, &format!("tickets/{ticket}/burn"), json!({}))
            .await
            .0,
        404
    );
    ok(w.post(
        HAND,
        &format!("orders/{order}/status"),
        json!({ "status": "served" }),
    )
    .await);

    // They move, get a discount, and two people pay a part each.
    ok(w.post(
        HAND,
        &format!("orders/{order}/move"),
        json!({ "table": w.four }),
    )
    .await);
    assert_eq!(
        (
            w.one("tables", &w.two).await.s("status"),
            w.one("tables", &w.four).await.s("status")
        ),
        ("cleaning", "busy")
    );
    assert_eq!(
        w.post(
            HAND,
            &format!("orders/{order}/discount"),
            json!({ "amount": 60 })
        )
        .await
        .0,
        403
    );
    let page = ok(w
        .post(
            BOSS,
            &format!("orders/{order}/discount"),
            json!({ "amount": 76 }),
        )
        .await);
    // 10 % off: 594 with 5 % and 90 with 18 %.
    assert_eq!(
        (
            page["order"]["values"]["tax"].as_f64(),
            page["order"]["values"]["total"].as_f64()
        ),
        (Some(45.9), Some(729.9))
    );
    assert_eq!(
        field(
            &w.post(
                HAND,
                &format!("orders/{order}/pay"),
                json!({ "amount": 800, "method": "cash" })
            )
            .await,
            "amount"
        ),
        "Use 0.01 to 729.9."
    );
    let page = ok(w
        .post(
            HAND,
            &format!("orders/{order}/pay"),
            json!({ "amount": 400, "method": "cash" }),
        )
        .await);
    assert_eq!(
        (
            page["order"]["values"]["payment"].as_str(),
            page["order"]["values"]["due"].as_f64()
        ),
        (Some("partly"), Some(329.9))
    );
    assert_eq!(
        w.post(
            HAND,
            &format!("orders/{order}/status"),
            json!({ "status": "completed" })
        )
        .await
        .0,
        409
    );
    let page = ok(w
        .post(
            HAND,
            &format!("orders/{order}/pay"),
            json!({ "amount": 329.9, "method": "upi" }),
        )
        .await);
    assert_eq!(
        (
            page["order"]["values"]["status"].as_str(),
            page["order"]["values"]["payment"].as_str()
        ),
        (Some("completed"), Some("paid"))
    );
    assert_eq!(w.one("tables", &w.four).await.s("status"), "cleaning");
    assert_eq!(
        w.post(
            HAND,
            &format!("orders/{order}/add"),
            json!({ "lines": w.pizzas() })
        )
        .await
        .0,
        409
    );
    ok(w.post(
        HAND,
        &format!("tables/{}", w.four),
        json!({ "set": "free" }),
    )
    .await);
    let board = w.get("orders").await;
    assert_eq!(
        (
            board["open"].as_array().unwrap().len(),
            board["taken"].as_f64()
        ),
        (0, Some(729.9))
    );
    assert_eq!(w.h.told("dine.payments.created").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_ordered_must_be_served() {
    let w = World::new().await;
    let order = |lines: Value| json!({ "kind": "takeaway", "branch": w.place, "lines": lines });
    for (lines, says) in [
        (json!([]), "Choose 1 to 100 dishes."),
        (
            json!([{ "dish": "none", "quantity": 1 }]),
            "One of the dishes is no longer on the menu.",
        ),
        (
            json!([{ "dish": w.pizza, "quantity": 1 }]),
            "Choose one size for Pizza.",
        ),
        (
            json!([{ "dish": w.pizza, "quantity": 1, "choices": [w.small, w.large] }]),
            "Choose one size for Pizza.",
        ),
        (
            json!([{ "dish": w.cola, "quantity": 1, "choices": [w.small] }]),
            "Choose the sizes and extras of Cola again.",
        ),
        (
            json!([{ "dish": w.cola, "quantity": 1.5 }]),
            "Order 1 to 500 of Cola.",
        ),
        (
            json!([{ "dish": w.cola, "quantity": 1, "note": "x".repeat(201) }]),
            "A note has up to 200 letters.",
        ),
    ] {
        assert_eq!(
            field(&w.post(HAND, "orders", order(lines)).await, "lines"),
            says
        );
    }
    ok(w.post(
        HAND,
        &format!("menu/{}", w.cola),
        json!({ "available": false }),
    )
    .await);
    let colas = json!([{ "dish": w.cola, "quantity": 1 }]);
    assert_eq!(
        field(&w.post(HAND, "orders", order(colas.clone())).await, "lines"),
        "Cola is not served now."
    );
    ok(w.post(
        HAND,
        &format!("menu/{}", w.cola),
        json!({ "available": true }),
    )
    .await);
    for (more, at, says) in [
        (
            json!({ "kind": "drive-in" }),
            "kind",
            "Choose dine-in, takeaway or delivery.",
        ),
        (json!({ "kind": "dine-in" }), "table", "Choose the table."),
        (
            json!({ "kind": "delivery" }),
            "address",
            "Write where it goes.",
        ),
        (
            json!({ "kind": "delivery", "address": "1 Hill Road" }),
            "guestPhone",
            "The rider needs a phone number.",
        ),
        (
            json!({ "cashOnDelivery": true }),
            "cashOnDelivery",
            "Choose another way to pay.",
        ),
        (
            json!({ "guestEmail": "no" }),
            "guestEmail",
            "Enter an email address.",
        ),
        (
            json!({ "note": "x".repeat(501) }),
            "note",
            "Use up to 500 letters.",
        ),
    ] {
        let mut n = order(colas.clone());
        for (k, v) in more.as_object().unwrap() {
            n[k] = v.clone();
        }
        assert_eq!(field(&w.post(HAND, "orders", n).await, at), says);
    }
    // Only cola: ready at once, taken and paid.
    let page = ok(w.post(HAND, "orders", order(colas.clone())).await);
    let take = id(&page["order"]);
    assert_eq!(
        (
            page["order"]["values"]["status"].as_str(),
            page["order"]["values"]["total"].as_f64()
        ),
        (Some("ready"), Some(69.0))
    );
    let only = id(&page["lines"][0]);
    assert_eq!(
        w.post(
            HAND,
            &format!("orders/{take}/take-off"),
            json!({ "line": only })
        )
        .await
        .0,
        409
    );
    assert_eq!(
        field(
            &w.post(
                HAND,
                &format!("orders/{take}/pay"),
                json!({ "amount": 1, "method": "shells" })
            )
            .await,
            "method"
        ),
        "Choose how it was paid."
    );
    ok(w.post(
        HAND,
        &format!("orders/{take}/pay"),
        json!({ "amount": 69, "method": "card" }),
    )
    .await);
    ok(w.post(
        HAND,
        &format!("orders/{take}/status"),
        json!({ "status": "completed" }),
    )
    .await);
    // Paid and then cancelled: the money goes back.
    let other = id(&ok(w
        .post(
            HAND,
            "orders",
            order(json!([{ "dish": w.pizza, "quantity": 1, "choices": [w.small] }])),
        )
        .await)["order"]);
    ok(w.post(
        HAND,
        &format!("orders/{other}/pay"),
        json!({ "amount": 100, "method": "cash" }),
    )
    .await);
    let stop = json!({ "status": "cancelled" });
    assert_eq!(
        field(
            &w.post(HAND, &format!("orders/{other}/status"), stop).await,
            "reason"
        ),
        "Say why, in up to 200 letters."
    );
    let page = ok(w
        .post(
            HAND,
            &format!("orders/{other}/status"),
            json!({ "status": "cancelled", "reason": "Oven broke" }),
        )
        .await);
    assert_eq!(
        (
            page["order"]["values"]["payment"].as_str(),
            page["tickets"][0]["values"]["status"].as_str()
        ),
        (Some("refund"), Some("cancelled"))
    );
    let back = json!({ "amount": 100, "method": "cash" });
    assert_eq!(
        w.post(HAND, &format!("orders/{other}/give-back"), back.clone())
            .await
            .0,
        403
    );
    let page = ok(w
        .post(BOSS, &format!("orders/{other}/give-back"), back)
        .await);
    assert_eq!(
        (
            page["order"]["values"]["paid"].as_f64(),
            page["payments"][1]["values"]["status"].as_str()
        ),
        (Some(0.0), Some("returned"))
    );
    assert_eq!(
        w.post(HAND, &format!("orders/{other}/dance"), json!({}))
            .await
            .0,
        404
    );
    assert_eq!(
        field(
            &w.save(
                "dishes",
                json!({ "name": "X", "category": "mains", "price": -1, "diet": "veg" })
            )
            .await,
            "price"
        ),
        "Use 0 to 1000000."
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_order_from_the_table_qr() {
    let w = World::new().await;
    let code = w.code(&w.two).await;
    assert_eq!(code.len(), 12);
    let at = format!("/table/{code}");
    let page = ok(w.public(Method::GET, &at, json!({}), "").await);
    assert_eq!(
        (
            page["table"]["name"].as_str(),
            page["restaurant"]["name"].as_str()
        ),
        (Some("T1"), Some("Casa"))
    );
    let pizza = &page["categories"][0]["dishes"][0];
    assert_eq!(
        (
            pizza["name"].as_str(),
            pizza["now"].as_bool(),
            pizza["groups"][0]["one"].as_bool()
        ),
        (Some("Pizza"), Some(true), Some(true))
    );
    assert_eq!(
        w.public(Method::GET, "/table/abcdefabcdef", json!({}), "")
            .await
            .0,
        404
    );

    let made = ok(w
        .public(
            Method::POST,
            &format!("{at}/orders"),
            json!({ "guestName": "Bo", "guestPhone": "+91 98765 43210", "lines": w.pizzas() }),
            "",
        )
        .await);
    assert_eq!(made["status"], "placed");
    assert!(w.all("tickets").await.is_empty(), "it waits for a yes");
    let order = id(&made);
    assert_eq!(
        w.public(Method::POST, &format!("{at}/pay/{order}"), json!({}), "")
            .await
            .0,
        409
    );
    w.rules(json!({ "payOnline": true })).await;
    ok(w.post(HAND, &format!("orders/{order}/accept"), json!({}))
        .await);
    assert_eq!(
        w.post(HAND, &format!("orders/{order}/accept"), json!({}))
            .await
            .0,
        409
    );
    assert_eq!(w.all("notices").await[0].s("kind"), "accepted");

    // Paid on the phone: asked once, the page comes, then the money.
    for _ in 0..2 {
        let asked = ok(w
            .public(
                Method::POST,
                &format!("{at}/pay/{order}"),
                json!({ "back": format!("{}/t/acme/x", portal_engine::config::portal_url("dine")) }),
                "",
            )
            .await);
        assert_eq!(asked["status"], "waiting");
    }
    let asked = w.h.told("dine.payment-requests.created").await;
    assert_eq!(
        (
            asked.len(),
            asked[0]["amount"].as_i64(),
            asked[0]["reference"].as_str()
        ),
        (1, Some(69_300), Some("D1001"))
    );
    let back = asked[0]["returnUrl"].as_str().unwrap();
    assert!(back.ends_with("/t/acme/x"), "{back}");
    let source = json!(format!(
        "dine.payment-requests:{}",
        asked[0]["requestId"].as_str().unwrap()
    ));
    w.tell(
        "integrations.checkouts.updated",
        source.clone(),
        json!({ "status": "open", "url": "https://pay.test/1" }),
    )
    .await;
    let page = ok(w.public(Method::GET, &at, json!({}), "").await);
    assert_eq!(page["orders"][0]["page"]["url"], "https://pay.test/1");
    let currency = asked[0]["currency"].clone();
    for _ in 0..2 {
        w.tell(
            "integrations.payments.updated",
            source.clone(),
            json!({ "status": "captured", "amount": 69_300, "currency": currency, "providerPaymentId": "pay_1" }),
        )
        .await;
    }
    let o = w.one("orders", &order).await;
    assert_eq!((o.s("payment"), o.f("paid")), ("paid", 693.0));
    assert_eq!(w.all("payments").await[0].s("gatewayPayment"), "pay_1");

    ok(w.public(
        Method::POST,
        &format!("{at}/call"),
        json!({ "what": "water" }),
        "",
    )
    .await);
    assert_eq!(
        field(
            &w.public(
                Method::POST,
                &format!("{at}/call"),
                json!({ "what": "song" }),
                ""
            )
            .await,
            "what"
        ),
        "Choose waiter, bill or water."
    );
    let floor = w.get("floor").await;
    let t = floor["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "T1")
        .unwrap();
    assert_eq!(
        (t["call"].as_str(), t["orders"][0]["number"].as_str()),
        (Some("water"), Some("D1001"))
    );
    ok(w.post(
        HAND,
        &format!("tables/{}", w.two),
        json!({ "set": "answered" }),
    )
    .await);
    assert_eq!(w.one("tables", &w.two).await.s("call"), "");

    // A new code: the old print stops working. Nobody sets one by hand.
    assert_eq!(
        w.post(
            HAND,
            &format!("tables/{}", w.two),
            json!({ "set": "renew" })
        )
        .await
        .0,
        403
    );
    ok(w.post(
        BOSS,
        &format!("tables/{}", w.two),
        json!({ "set": "renew" }),
    )
    .await);
    assert_eq!(w.public(Method::GET, &at, json!({}), "").await.0, 404);
    let t = w.one("tables", &w.two).await;
    let body = json!({ "values": { "name": "T1", "branch": w.place, "seats": 2, "status": "free", "code": "mine" }, "version": t.version });
    ok(
        w.call(BOSS, Method::PUT, &format!("m/tables/{}", w.two), body)
            .await,
    );
    assert_eq!(w.code(&w.two).await, t.s("code"));
    // An order of one table is not shown or paid at another.
    let other = w.code(&w.four).await;
    assert_eq!(
        w.public(
            Method::POST,
            &format!("/table/{other}/pay/{order}"),
            json!({}),
            ""
        )
        .await
        .0,
        404
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_food_app_orders_a_delivery() {
    let w = World::new().await;
    let (ida, eve) = (w.guest("c1").await, w.guest("c2").await);
    let order = |lines: Value| json!({ "kind": "delivery", "branch": w.place, "address": "1 Hill Road", "lat": 26.8, "lng": 80.9, "cashOnDelivery": true, "lines": lines });
    assert_eq!(
        w.public(Method::POST, "/orders", order(w.pizzas()), "")
            .await
            .0,
        401
    );
    let small = w
        .public(
            Method::POST,
            "/orders",
            order(json!([{ "dish": w.cola, "quantity": 1 }])),
            &ida,
        )
        .await;
    assert_eq!(field(&small, "lines"), "A delivery is for 200 or more.");
    let quote = ok(w
        .public(Method::POST, "/quote", order(w.pizzas()), "")
        .await);
    assert_eq!(
        (
            quote["fee"].as_f64(),
            quote["total"].as_f64(),
            quote["cashOnDelivery"].as_bool()
        ),
        (Some(50.0), Some(743.0), Some(true))
    );

    let made = ok(w
        .public(Method::POST, "/orders", order(w.pizzas()), &ida)
        .await);
    let first = id(&made);
    assert_eq!(
        (
            made["status"].as_str(),
            made["lines"][0]["choices"].as_array().unwrap().len()
        ),
        (Some("placed"), 2)
    );
    assert_eq!(
        w.one("orders", &first).await.s("guestPhone"),
        "+919876543210"
    );
    assert_eq!(
        w.public(Method::GET, &format!("/orders/{first}"), json!({}), &eve)
            .await
            .0,
        404
    );
    ok(w.public(
        Method::POST,
        &format!("/orders/{first}/cancel"),
        json!({}),
        &ida,
    )
    .await);
    assert_eq!(
        w.public(
            Method::POST,
            &format!("/orders/{first}/cancel"),
            json!({}),
            &ida
        )
        .await
        .0,
        409
    );

    // Taken without asking, cooked, brought and paid to the rider.
    w.rules(json!({ "autoAccept": true })).await;
    let made = ok(w
        .public(Method::POST, "/orders", order(w.pizzas()), &ida)
        .await);
    let o = id(&made);
    assert_eq!(made["status"], "preparing");
    let ticket = w.all("tickets").await[0].id.clone();
    for _ in 0..2 {
        ok(w.post(HAND, &format!("tickets/{ticket}/bump"), json!({}))
            .await);
    }
    let job = |status: &str, collected: f64| json!({ "portal": "dine", "record": o, "status": status, "riderName": "Ravi", "riderPhone": "+91 90000 00000", "trackUrl": "https://track.test/1", "collected": collected });
    w.tell("fleet.jobs.updated", json!(null), job("picked-up", 0.0))
        .await;
    let now = ok(w
        .public(Method::GET, &format!("/orders/{o}"), json!({}), &ida)
        .await);
    assert_eq!(
        (
            now["status"].as_str(),
            now["rider"].as_str(),
            now["trackUrl"].as_str()
        ),
        (Some("out"), Some("Ravi"), Some("https://track.test/1"))
    );
    let out = w.all("notices").await;
    assert!(
        out.iter().all(|n| n.s("kind") != "out"),
        "Fleet sends the link itself"
    );
    w.tell("fleet.jobs.updated", json!(null), job("delivered", 743.0))
        .await;
    w.tell("fleet.jobs.updated", json!(null), job("delivered", 743.0))
        .await;
    let done = w.one("orders", &o).await;
    assert_eq!(
        (
            done.s("status"),
            done.s("payment"),
            w.all("payments").await.len()
        ),
        ("completed", "paid", 1)
    );

    assert_eq!(
        field(
            &w.public(
                Method::POST,
                &format!("/orders/{o}/rate"),
                json!({ "rating": 9 }),
                &ida
            )
            .await,
            "rating"
        ),
        "Choose 1 to 5."
    );
    ok(w.public(
        Method::POST,
        &format!("/orders/{o}/rate"),
        json!({ "rating": 5, "note": "Hot!" }),
        &ida,
    )
    .await);
    assert_eq!(
        w.public(
            Method::POST,
            &format!("/orders/{o}/rate"),
            json!({ "rating": 1 }),
            &ida
        )
        .await
        .0,
        409
    );
    let list = ok(w.public(Method::GET, "/orders", json!({}), &ida).await);
    assert_eq!(
        (
            list["orders"].as_array().unwrap().len(),
            list["orders"][0]["rating"].as_f64()
        ),
        (2, Some(5.0))
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tables_are_kept_for_guests() {
    let w = World::new().await;
    let ida = w.guest("c1").await;
    let day = tomorrow();
    let new = |time: &str, guests: u32| json!({ "branch": w.place, "name": "Ida", "phone": "9876543210", "startsAt": format!("{day} {time}"), "guests": guests });
    let first = ok(w.post(HAND, "reservations", new("20:00", 2)).await);
    assert_eq!(
        first["values"]["table"],
        w.two.as_str(),
        "the smallest that fits"
    );
    let second = ok(w
        .public(
            Method::POST,
            "/reservations",
            json!({ "branch": w.place, "startsAt": format!("{day} 20:30"), "guests": 2 }),
            &ida,
        )
        .await);
    assert!(second.get("table").is_none());
    assert_eq!(w.post(HAND, "reservations", new("21:00", 2)).await.0, 409);
    ok(w.post(HAND, "reservations", new("21:30", 2)).await);
    assert_eq!(w.post(HAND, "reservations", new("12:00", 5)).await.0, 409);
    let free = ok(w
        .public(
            Method::GET,
            &format!("/free/{}?day={day}&guests=4", w.place),
            json!({}),
            "",
        )
        .await);
    let times: Vec<&str> = free["times"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["time"].as_str().unwrap())
        .collect();
    assert!(
        times.contains(&"19:00")
            && !times.contains(&"19:30")
            && !times.contains(&"21:30")
            && times.contains(&"22:00"),
        "{times:?}"
    );
    for (more, at, says) in [
        (
            json!({ "name": "" }),
            "name",
            "Enter the name of the guest.",
        ),
        (
            json!({ "phone": "12" }),
            "phone",
            "Enter a full phone number.",
        ),
        (json!({ "email": "no" }), "email", "Enter an email address."),
        (json!({ "guests": 0 }), "guests", "Use 1 to 500."),
        (
            json!({ "startsAt": "soon" }),
            "startsAt",
            "Choose the day and time.",
        ),
        (
            json!({ "startsAt": "2020-01-01 20:00" }),
            "startsAt",
            "Choose a time in the next year.",
        ),
        (
            json!({ "note": "x".repeat(501) }),
            "note",
            "Use up to 500 letters.",
        ),
    ] {
        let mut n = new("20:00", 2);
        for (k, v) in more.as_object().unwrap() {
            n[k] = v.clone();
        }
        assert_eq!(field(&w.post(HAND, "reservations", n).await, at), says);
    }
    let many = json!({ "branch": w.place, "startsAt": format!("{day} 12:00"), "guests": 11 });
    assert_eq!(
        field(
            &w.public(Method::POST, "/reservations", many, &ida).await,
            "guests"
        ),
        "Use 1 to 10."
    );

    let mine = id(&second);
    ok(w.public(
        Method::POST,
        &format!("/reservations/{mine}/cancel"),
        json!({}),
        &ida,
    )
    .await);
    let list = ok(w
        .public(Method::GET, "/reservations", json!({}), &ida)
        .await);
    assert_eq!(list["reservations"][0]["status"], "cancelled");
    let r = id(&first);
    assert_eq!(
        w.post(
            HAND,
            &format!("reservations/{r}"),
            json!({ "status": "no-show" })
        )
        .await
        .0,
        409
    );
    assert_eq!(
        field(
            &w.post(
                HAND,
                &format!("reservations/{r}"),
                json!({ "status": "late" })
            )
            .await,
            "status"
        ),
        "Choose seated, cancelled or no-show."
    );

    // The time comes near: a reminder, once.
    let soon = doc! { "$set": { "values.startsAt": stamp(now_ms() + 3_600_000), "createdAt": mongodb::bson::DateTime::from_millis(now_ms() - 86_400_000) } };
    let rows = w.h.records.db.collection::<Document>("reservations");
    rows.update_one(
        doc! { "values.table": &w.two, "values.status": "booked", "values.name": "Ida" },
        soon,
    )
    .await
    .unwrap();
    let reminders = async || {
        w.all("notices")
            .await
            .iter()
            .filter(|n| n.s("kind") == "reminder")
            .count()
    };
    for _ in 0..2 {
        super::round(w.h.records.clone()).await.unwrap();
    }
    assert_eq!(reminders().await, 1);
    let floor = w.get("floor").await;
    let t = floor["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "T1")
        .unwrap();
    assert_eq!(t["next"]["name"], "Ida");
    ok(w.post(
        HAND,
        &format!("reservations/{r}"),
        json!({ "status": "seated" }),
    )
    .await);
    assert_eq!(w.one("tables", &w.two).await.s("status"), "busy");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn recipes_tell_the_cost_and_the_use() {
    let w = World::new().await;
    let cheese = w
        .make(
            "ingredients",
            json!({ "name": "Cheese", "unit": "kg", "cost": 400 }),
        )
        .await;
    w.make("recipes", json!({ "label": "Cheese in a Pizza", "dish": w.pizza, "ingredient": cheese, "quantity": 0.15 })).await;
    let menu = w.get("menu").await;
    let pizza = menu["dishes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Pizza")
        .unwrap();
    assert_eq!(
        (pizza["cost"].as_f64(), pizza["marginPercent"].as_f64()),
        (Some(60.0), Some(70.0))
    );
    ok(w.post(
        HAND,
        "orders",
        json!({ "kind": "takeaway", "branch": w.place, "lines": w.pizzas() }),
    )
    .await);
    let ticket = w.all("tickets").await[0].id.clone();
    for work in ["bump", "bump", "recall", "bump", "bump"] {
        ok(w.post(HAND, &format!("tickets/{ticket}/{work}"), json!({}))
            .await);
    }
    let used = w.all("usage").await;
    assert_eq!(
        (used.len(), used[0].f("quantity"), used[0].f("cost")),
        (1, 0.3, 120.0)
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ingredients_follow_the_stock() {
    let w = World::new().await;
    let own = json!({ "name": "Cheese", "unit": "kg", "cost": 400 });
    let cheese = w.make("ingredients", own).await;
    let item = |name: &str, unit: &str, cost: f64, category: &str| json!({ "name": name, "unit": unit, "cost": cost, "category": category });
    // The harness sends every record as x1: first it takes over the one of the same name, then it follows it.
    w.tell(
        "inventory.items.created",
        json!(null),
        item("Napkin", "piece", 1.0, "supplies"),
    )
    .await;
    w.tell(
        "inventory.items.created",
        json!(null),
        item("Cheese", "kg", 420.0, "ingredients"),
    )
    .await;
    for _ in 0..2 {
        w.tell(
            "inventory.items.updated",
            json!(null),
            item("Mozzarella", "kg", 450.0, "ingredients"),
        )
        .await;
    }
    let all = w.all("ingredients").await;
    let one = &all[0];
    assert_eq!(
        (
            all.len(),
            one.id.as_str(),
            one.s("name"),
            one.f("cost"),
            one.s("item")
        ),
        (1, cheese.as_str(), "Mozzarella", 450.0, "x1")
    );
    let v = json!({ "id": "x2", "title": "Milk", "values": item("Milk", "l", 60.0, "ingredients"), "changed": [], "source": null });
    w.h.send(Envelope::new(
        "inventory.items.created",
        "inventory",
        ORG,
        "system",
        0,
        v,
    ))
    .await;
    assert_eq!(w.all("ingredients").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn restaurants_are_found_and_kept_apart() {
    let w = World::new().await;
    let seen = w.h.get("/api/public/dine-market?city=luck").await.1;
    let one = &seen["restaurants"][0];
    assert_eq!(
        (
            one["name"].as_str(),
            one["org"].as_str(),
            one["open"].as_bool()
        ),
        (Some("Casa"), Some(ORG), Some(true))
    );
    assert_eq!(
        w.h.get("/api/public/dine-market?q=burger").await.1["restaurants"],
        json!([])
    );
    let own = ok(w.public(Method::GET, "", json!({}), "").await);
    assert_eq!(own["restaurants"][0]["id"], w.place.as_str());
    let menu = ok(w
        .public(
            Method::GET,
            &format!("/menu/{}?kind=delivery", w.place),
            json!({}),
            "",
        )
        .await);
    assert_eq!(menu["categories"][1]["dishes"][0]["name"], "Cola");
    assert_eq!(
        w.public(Method::GET, "/photo/none", json!({}), "").await.0,
        404
    );
    // Another organization has none of it, and its people see nothing here.
    assert_eq!(
        w.h.get(&format!("/api/public/dine/other/menu/{}", w.place))
            .await
            .0,
        404
    );
    let stranger =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/dine/orders"),
            None,
            Some(&sso("eve@other.test", false)),
        )
        .await;
    assert_eq!(stranger.0, 403);
    // Closed: the team may still take an order, a guest may not.
    let b = w.one("branches", &w.place).await;
    let mut v = json!(b.values);
    v["closedDays"] = json!(["sun", "mon", "tue", "wed", "thu", "fri", "sat"]);
    ok(w.call(
        BOSS,
        Method::PUT,
        &format!("m/branches/{}", w.place),
        json!({ "values": v, "version": b.version }),
    )
    .await);
    let ida = w.guest("c1").await;
    let n = json!({ "kind": "takeaway", "branch": w.place, "lines": w.pizzas() });
    assert_eq!(
        w.public(Method::POST, "/orders", n.clone(), &ida).await.0,
        409
    );
    ok(w.post(HAND, "orders", n).await);
    let closed = json!({ "branch": w.place, "name": "Ida", "phone": "9876543210", "startsAt": format!("{} 20:00", tomorrow()), "guests": 2 });
    assert_eq!(
        field(&w.post(HAND, "reservations", closed).await, "startsAt"),
        "The restaurant is closed then."
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_apps_do_the_same_work() {
    let w = World::new().await;
    let mut mcp = w.h.mcp().await;
    let ask = |mut v: Value| {
        v["org"] = json!(ORG);
        v
    };
    let with = |v: Value| {
        let mut v = ask(v);
        v["reason"] = json!("a test");
        v
    };
    let order = json!({ "kind": "takeaway", "branch": w.place, "lines": w.pizzas() });
    assert_eq!(
        mcp.call("dine_quote", ask(order.clone())).await.unwrap()["total"],
        703.0
    );
    let o = id(&mcp.call("dine_order_food", with(order)).await.unwrap());
    mcp.call(
        "dine_add_to_order",
        with(json!({ "id": o, "lines": [{ "dish": w.cola, "quantity": 1 }] })),
    )
    .await
    .unwrap();
    let kitchen = mcp.call("dine_kitchen", ask(json!({}))).await.unwrap();
    let ticket = id(&kitchen["tickets"][0]);
    for _ in 0..2 {
        mcp.call("dine_ticket_on", with(json!({ "id": ticket })))
            .await
            .unwrap();
    }
    mcp.call("dine_discount", with(json!({ "id": o, "amount": 10 })))
        .await
        .unwrap();
    let page = mcp
        .call("dine_order", ask(json!({ "id": o })))
        .await
        .unwrap();
    let due = page["order"]["values"]["due"].as_f64().unwrap();
    mcp.call(
        "dine_pay",
        with(json!({ "id": o, "with": { "amount": due, "method": "upi" } })),
    )
    .await
    .unwrap();
    let done = mcp
        .call(
            "dine_order_status",
            with(json!({ "id": o, "with": { "status": "completed" } })),
        )
        .await
        .unwrap();
    assert_eq!(done["values"]["status"], "completed");
    mcp.call(
        "dine_dish_available",
        with(json!({ "id": w.cola, "available": false })),
    )
    .await
    .unwrap();
    let menu = mcp.call("dine_menu", ask(json!({}))).await.unwrap();
    assert!(
        menu["dishes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["available"] == false)
    );
    let day = tomorrow();
    let free = mcp
        .call(
            "dine_free_times",
            ask(json!({ "branch": w.place, "day": day, "guests": 2 })),
        )
        .await
        .unwrap();
    let r = mcp.call("dine_reserve", with(json!({ "branch": w.place, "name": "Ida", "phone": "9876543210", "startsAt": free["times"][0]["at"], "guests": 2 }))).await.unwrap();
    mcp.call(
        "dine_reservation_status",
        with(json!({ "id": id(&r), "status": "cancelled" })),
    )
    .await
    .unwrap();
    assert_eq!(
        mcp.call("dine_tables", ask(json!({}))).await.unwrap()["tables"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        mcp.call("dine_orders", ask(json!({}))).await.unwrap()["done"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_apps_set_a_table_of_their_own_organization() {
    let w = World::new().await;
    let mut mcp = w.h.mcp().await;
    let set = |org: &str, status: &str| json!({ "org": org, "reason": "a test", "id": w.two, "status": status });
    for status in ["busy", "cleaning", "free"] {
        let t = mcp.call("dine_table_status", set(ORG, status)).await;
        assert_eq!(t.unwrap()["values"]["status"], status);
    }
    let t = mcp.call("dine_table_status", set(ORG, "answered")).await;
    assert_eq!(t.unwrap()["values"]["call"], Value::Null);
    mcp.call("dine_table_status", set(ORG, "gone"))
        .await
        .unwrap_err();
    mcp.call("dine_table_status", set("other", "busy"))
        .await
        .unwrap_err();
    w.h.drop().await;
}
