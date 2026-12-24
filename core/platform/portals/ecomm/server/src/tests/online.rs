//! Orders paid online. Integrations is played by the events it would send: no gateway is ever called.

use super::accounts::shop_with_accounts;
use super::store::{checkout, key, open_shop};
use super::tools::Tools;
use super::*;
use crate::{online, phones, subscriptions};
use portal_engine::events::Envelope;

const ASKED: &str = "ecomm.payment-requests.created";
const CODES: &str = "ecomm.otp-requests.created";
const PAGE: &str = "https://pay.example/p1";

impl World {
    /// Every request of a kind, the oldest first: its id and values.
    async fn requests(&self, kind: &str) -> Vec<(String, Value)> {
        use futures::TryStreamExt;
        let all = self.h.records.db.collection::<Document>("_outbox");
        let found = all.find(doc! { "routingKey": kind });
        let found: Vec<Document> = found
            .sort(doc! { "$natural": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        let read = |d: &Document| {
            let body: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
            let data = &body["data"];
            (
                data["id"].as_str().unwrap().to_owned(),
                data["values"].clone(),
            )
        };
        found.iter().map(read).collect()
    }

    /// The newest request for `what`: checkout, checkout-end or refund.
    async fn wanted(&self, what: &str) -> (String, Value) {
        let all = self.requests(ASKED).await;
        let one = all.into_iter().rev().find(|(_, v)| v["kind"] == what);
        one.unwrap_or_else(|| panic!("no {what} was asked for"))
    }

    async fn many(&self, what: &str) -> usize {
        let all = self.requests(ASKED).await;
        all.iter().filter(|(_, v)| v["kind"] == what).count()
    }

    async fn gateway(&self, kind: &str, request: Option<&str>, values: Value) {
        self.h
            .send(said("integrations", ORG, kind, request, values))
            .await;
    }

    async fn opened(&self, id: &str) {
        let v = json!({ "status": "open", "url": PAGE, "provider": "razorpay" });
        self.gateway("checkouts", Some(id), v).await;
    }

    async fn captured(&self, id: &str, payment: &str, amount: i64) {
        self.gateway("payments", Some(id), paid(payment, amount))
            .await;
    }

    /// What a page of the shop shows of the payment of an order.
    async fn paying(&self, number: &Value, key: &str, path: &str, more: Value) -> Value {
        let mut body = json!({ "proof": { "order": number, "key": key } });
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        self.sent(path, body).await
    }

    /// Moves every moment of the tries and of what orders wait for into the past.
    async fn later(&self, minutes: i64) {
        let by = -minutes * 60_000;
        let db = &self.h.records.db;
        let tries = db.collection::<Document>(online::COLL);
        let all = doc! { "$inc": { "askedAt": by, "endsAt": by } };
        tries.update_many(doc! {}, all).await.unwrap();
        let orders = db.collection::<Document>("orders");
        let quiet = doc! { "detail.quiet": true };
        let all = doc! { "$inc": { "detail.payUntil": by } };
        orders.update_many(quiet, all).await.unwrap();
    }

    async fn clock_runs(&self) {
        online::sweep(self.h.records.clone()).await.unwrap();
    }

    /// The newest order with everything staff see.
    async fn newest(&self) -> Value {
        let all = self
            .h
            .records
            .all(ORG, "orders", &Map::new())
            .await
            .unwrap();
        let newest = all.iter().max_by_key(|o| o.created_at.clone()).unwrap();
        self.get(&format!("/orders/{}", newest.id)).await
    }

    /// Two mugs for 200, ordered online: the number and the id of the request.
    async fn waiting(&self, n: usize) -> (Value, String) {
        let mut c = checkout(&key(n), &[("MUG", 2)]);
        c["pay"] = json!("online");
        let o = self.sent("/orders", c).await;
        assert_eq!((&o["pay"], &o["due"]), (&json!(true), &json!(200)), "{o}");
        let (id, _) = self.wanted("checkout").await;
        (o["number"].clone(), id)
    }

    /// The same, paid: the record id of the order too.
    async fn bought(&self, n: usize, payment: &str) -> (Value, String) {
        let (number, id) = self.waiting(n).await;
        self.opened(&id).await;
        self.captured(&id, payment, 20_000).await;
        let o = self.newest().await;
        assert_eq!(o["record"]["values"]["status"], "paid", "{o}");
        (number, id_of(&o))
    }
}

fn said(from: &str, org: &str, kind: &str, request: Option<&str>, values: Value) -> Envelope {
    let source = request.map(|r| format!("ecomm.payment-requests:{r}"));
    let data =
        json!({ "id": "n1", "title": "", "values": values, "changed": [], "source": source });
    let kind = format!("integrations.{kind}.updated");
    Envelope::new(&kind, from, org, "system", 1, data)
}

fn paid(payment: &str, amount: i64) -> Value {
    json!({ "status": "captured", "providerPaymentId": payment, "amount": amount, "currency": "inr", "method": "card", "provider": "razorpay" })
}

fn refund(status: &str, number: Option<&str>, payment: &str, amount: i64) -> Value {
    json!({ "status": status, "providerRefundId": number, "providerPaymentId": payment, "amount": amount, "currency": "INR",
        "error": (status == "failed").then_some("Not enough balance") })
}

async fn online_shop() -> World {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 10).await;
    w.settings(json!({
        "onlineOn": true, "codOn": false, "customerEmails": true, "teamEmail": "team@acme.com", "accountsOn": true,
    }))
    .await;
    w
}

#[tokio::test]
async fn paying_online_costs_less() {
    let w = online_shop().await;
    w.settings(json!({ "onlinePercent": 10, "codOn": true }))
        .await;
    assert_eq!(w.seen("").await["onlinePercent"], 10);
    let cart = |pay: &str| json!({ "lines": [{ "variant": "MUG", "quantity": 2 }], "pay": pay });
    let now = w.sent("/cart", cart("online")).await;
    assert_eq!(
        (&now["onlineOff"], &now["total"]),
        (&json!(20), &json!(180)),
        "{now}"
    );
    let door = w.sent("/cart", cart("delivery")).await;
    assert_eq!(
        (&door["onlineOff"], &door["total"]),
        (&json!(0), &json!(200))
    );
    let mut c = checkout(&key(1), &[("MUG", 2)]);
    c["pay"] = json!("online");
    c["total"] = json!(180);
    let o = w.sent("/orders", c).await;
    assert_eq!(o["due"], json!(180), "{o}");
    let (id, asked) = w.wanted("checkout").await;
    assert_eq!(asked["amount"], json!(18_000));
    w.captured(&id, "pay_1", 18_000).await;
    let o = w.newest().await;
    let v = &o["record"]["values"];
    assert_eq!(
        (&v["status"], &v["discount"], &o["onlineOff"]),
        (&json!("paid"), &json!(20.0), &json!(20)),
        "{o}"
    );
    let find = json!({ "order": v["number"], "key": key(1) });
    assert_eq!(w.sent("/orders/find", find).await["onlineOff"], json!(20));
    let placed = w.letters("placed", "asha@example.com").await;
    assert!(
        placed[0].contains("Discount for paying online"),
        "{placed:?}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_order_counts_once_it_is_paid() {
    let w = online_shop().await;
    let mug = w.list("products").await[0]["stock"].clone();
    assert_eq!(w.seen("").await["onlineOn"], true);
    let (number, id) = w.waiting(1).await;
    let (_, asked) = w.wanted("checkout").await;
    assert_eq!(
        (&asked["amount"], &asked["currency"], &asked["reference"]),
        (&json!(20_000), &json!("INR"), &number)
    );
    assert!(
        asked["returnUrl"]
            .as_str()
            .unwrap()
            .contains("/p/acme/pay?order="),
        "{asked}"
    );
    // The products are held, and nobody else hears of the order yet.
    assert_eq!(w.list("products").await[0]["stock"], json!(8), "{mug}");
    assert_eq!(w.events("ecomm.orders.created").await, 0);
    assert!(w.list("notices").await.is_empty());
    // The same click twice is one order and one page.
    let mut again = checkout(&key(1), &[("MUG", 2)]);
    again["pay"] = json!("online");
    let same = w.sent("/orders", again).await;
    assert_eq!((&same["number"], &same["pay"]), (&number, &json!(true)));
    assert_eq!(w.many("checkout").await, 1);

    let state = async |more: Value| w.paying(&number, &key(1), "/orders/pay/state", more).await;
    let now = state(json!({})).await;
    assert_eq!(
        (&now["status"], &now["waits"]),
        (&json!("waiting"), &json!(true))
    );
    w.gateway(
        "checkouts",
        Some(&id),
        json!({ "status": "open", "url": "javascript:x" }),
    )
    .await;
    assert_eq!(state(json!({})).await["status"], "waiting");
    w.opened(&id).await;
    let now = state(json!({})).await;
    assert_eq!(
        (&now["status"], &now["url"]),
        (&json!("open"), &json!(PAGE))
    );
    // Nobody else's page: not without the key, and an email alone is not enough.
    for proof in [
        json!({ "order": number, "key": key(2) }),
        json!({ "order": number, "email": "asha@example.com" }),
    ] {
        let (s, _) = w.form("/orders/pay/state", json!({ "proof": proof })).await;
        assert_ne!(s, OK);
    }

    // What is forged, of another organization or does not say paid changes nothing.
    let good = paid("pay_1", 20_000);
    for (from, org, kind, request) in [
        ("client", ORG, "payments", Some(id.as_str())),
        ("integrations", "other", "payments", Some(id.as_str())),
        ("integrations", ORG, "payments", Some("another")),
        ("integrations", ORG, "payments", None),
        ("integrations", ORG, "checkouts", Some("another")),
    ] {
        w.h.send(said(from, org, kind, request, good.clone())).await;
    }
    w.gateway("payments", Some(&id), json!({ "status": "captured" }))
        .await;
    let mut no = good.clone();
    no["status"] = json!("failed");
    no["error"] = json!("Card declined");
    w.gateway("payments", Some(&id), no.clone()).await;
    w.gateway("payments", Some(&id), no).await;
    let now = state(json!({})).await;
    assert_eq!(
        (&now["status"], &now["refused"]),
        (&json!("open"), &json!(true))
    );
    let mut held = good.clone();
    held["status"] = json!("authorised");
    w.gateway("payments", Some(&id), held).await;
    assert_eq!(state(json!({})).await["status"], "checking");
    assert_eq!(w.events("ecomm.orders.created").await, 0);

    // Told twice, it is one payment; then the order is new to everybody.
    w.captured(&id, "pay_1", 20_000).await;
    w.captured(&id, "pay_1", 20_000).await;
    assert_eq!(state(json!({ "back": true })).await["status"], "paid");
    let o = w.newest().await;
    let v = &o["record"]["values"];
    assert_eq!(
        (&v["status"], &v["paid"], &v["paymentStatus"]),
        (&json!("paid"), &json!(200.0), &json!("paid"))
    );
    assert_eq!(w.events("ecomm.orders.created").await, 1);
    let log = w.list("payments").await;
    assert_eq!(log.len(), 1);
    assert_eq!(
        (&log[0]["reference"], &log[0]["method"]),
        (&json!("pay_1"), &json!("card"))
    );
    let kinds: Vec<Value> = w
        .list("notices")
        .await
        .iter()
        .map(|n| n["kind"].clone())
        .collect();
    assert_eq!(kinds, [json!("placed"), json!("team")]);
    assert_eq!(o["online"][0]["status"], "paid");
    assert_eq!(o["toOriginal"], 200);

    // A second payment on the same page is counted, and the shop hears of it. The end of the page comes late.
    w.captured(&id, "pay_2", 20_000).await;
    w.captured(&id, "pay_2", 20_000).await;
    w.gateway("checkouts", Some(&id), json!({ "status": "expired" }))
        .await;
    let o = w.newest().await;
    assert_eq!(o["record"]["values"]["paid"], 400.0);
    assert_eq!(o["online"].as_array().unwrap().len(), 2);
    let last = w.list("notices").await;
    let last = last.last().unwrap()["subject"].as_str().unwrap().to_owned();
    assert!(last.contains("too much"), "{last}");
    w.h.drop().await;
}

#[tokio::test]
async fn products_come_back_when_nobody_pays() {
    let w = online_shop().await;
    let (number, id) = w.waiting(1).await;
    // No answer: the same question is asked again, not a second page.
    w.later(3).await;
    w.clock_runs().await;
    let all = w.requests(ASKED).await;
    assert_eq!((all.len(), &all[1].0), (2, &id));
    w.opened(&id).await;
    // Staff see it and cannot change it now.
    let o = w.newest().await;
    assert_eq!(o["actions"]["change"], false);
    assert!(o["waitsUntil"].is_string());
    let path = format!("/orders/{}", id_of(&o));
    let note = json!({ "version": o["record"]["version"], "note": "Please hurry" });
    w.done(&format!("{path}/contact"), note).await;
    assert_eq!(w.events("ecomm.orders.updated").await, 0);
    // The page is over: the gateway is asked a last time, then the order goes.
    w.later(28).await;
    w.clock_runs().await;
    assert_eq!(w.many("checkout").await, 3);
    assert_eq!(w.newest().await["record"]["values"]["status"], "pending");
    w.later(11).await;
    w.clock_runs().await;
    w.clock_runs().await;
    let o = w.newest().await;
    assert_eq!(o["record"]["values"]["status"], "cancelled");
    assert_eq!(w.list("products").await[0]["stock"], json!(10));
    assert_eq!(w.wanted("checkout-end").await.0, id);
    assert!(w.list("notices").await.is_empty(), "nobody heard of it");
    assert_eq!(w.events("ecomm.orders.updated").await, 0);
    let now = w
        .paying(&number, &key(1), "/orders/pay/state", json!({}))
        .await;
    assert_eq!(now["status"], "cancelled");

    // The money comes all the same: it is counted, and goes back when the shop wants that by itself.
    w.settings(json!({ "onlineRefunds": "auto" })).await;
    w.captured(&id, "pay_1", 20_000).await;
    let o = w.newest().await;
    assert_eq!(
        (&o["record"]["values"]["status"], &o["refunding"]),
        (&json!("cancelled"), &json!(200))
    );
    let (back, asked) = w.wanted("refund").await;
    assert_eq!(
        (&asked["paymentId"], &asked["amount"]),
        (&json!("pay_1"), &json!(20_000))
    );
    w.gateway(
        "refunds",
        Some(&back),
        refund("refunded", Some("rf_1"), "pay_1", 20_000),
    )
    .await;
    let o = w.newest().await;
    assert_eq!(
        (&o["refunding"], &o["record"]["values"]["refunded"]),
        (&json!(0), &json!(200.0))
    );

    // A shopper who does not want to pay any more gives the products back at once.
    let (number, _) = w.waiting(2).await;
    let now = w
        .paying(&number, &key(2), "/orders/pay/stop", json!({}))
        .await;
    assert_eq!(now["status"], "cancelled");
    assert_eq!(w.list("products").await[0]["stock"], json!(10));
    let body = json!({ "proof": { "order": number, "key": key(2) } });
    assert_eq!(w.form("/orders/pay/stop", body.clone()).await.0, CONFLICT);
    assert_eq!(w.form("/orders/pay", body).await.0, CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn a_page_asks_for_what_is_due() {
    let w = online_shop().await;
    w.settings(json!({ "payLaterOn": true, "payNote": "Account 12" }))
        .await;
    let mut c = checkout(&key(1), &[("MUG", 2)]);
    c["pay"] = json!("later");
    let o = w.sent("/orders", c).await;
    assert_eq!(o["pay"], false);
    let find = json!({ "order": o["number"], "key": key(1) });
    assert_eq!(w.sent("/orders/find", find.clone()).await["payNow"], true);
    let pay = async || {
        w.paying(&o["number"], &key(1), "/orders/pay", json!({}))
            .await
    };
    assert_eq!(pay().await["status"], "waiting");
    let (first, _) = w.wanted("checkout").await;
    w.gateway(
        "checkouts",
        Some(&first),
        json!({ "status": "failed", "error": "No gateway is connected", "sent": false }),
    )
    .await;
    let now = w
        .paying(&o["number"], &key(1), "/orders/pay/state", json!({}))
        .await;
    assert_eq!(
        (&now["status"], &now["waits"]),
        (&json!("failed"), &json!(false))
    );
    assert!(!now.to_string().contains("connected"), "{now}");
    pay().await;
    let (second, _) = w.wanted("checkout").await;
    assert_ne!(first, second);
    w.opened(&second).await;
    assert_eq!(pay().await["url"], PAGE);
    assert_eq!(w.many("checkout").await, 2);

    // Half of it was paid at the counter: the page is closed, and the next one asks for the rest.
    let id = id_of(&w.newest().await);
    w.done(
        &format!("/orders/{id}/payments"),
        json!({ "amount": 50, "method": "cash" }),
    )
    .await;
    assert_eq!(w.wanted("checkout-end").await.0, second);
    pay().await;
    let (third, asked) = w.wanted("checkout").await;
    assert_eq!(asked["amount"], 15_000);
    // Another amount than was asked for is not counted.
    w.captured(&third, "pay_3", 100).await;
    let o2 = w.newest().await;
    assert_eq!(o2["record"]["values"]["paid"], 50.0);
    assert_eq!(o2["online"][2]["status"], "review");
    let list = w.get("/online?status=review").await;
    assert_eq!((&list["total"], &list["review"]), (&json!(1), &json!(1)));
    // Staff change the order while a page is open: it is closed.
    pay().await;
    let (fourth, _) = w.wanted("checkout").await;
    let path = format!("/orders/{id}");
    let body = json!({ "version": w.newest().await["record"]["version"], "name": "Asha Rao", "email": "asha@example.com",
        "lines": [{ "variant": "MUG", "quantity": 1 }] });
    let (s, v) = w.call(&w.member, Method::PUT, &path, Some(body)).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(w.wanted("checkout-end").await.0, fourth);
    // Paid on the old page in that moment: counted, and too much.
    w.captured(&fourth, "pay_4", 15_000).await;
    assert_eq!(w.newest().await["record"]["values"]["paid"], 200.0);
    w.h.drop().await;
}

#[tokio::test]
async fn store_credit_pays_a_part() {
    let w = shop_with_accounts().await;
    w.settings(json!({ "onlineOn": true })).await;
    let (asha, _) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    let customer = w.customer("asha@example.com").await;
    w.credit(&customer, "50").await;
    let mut c = checkout(&key(1), &[("MUG", 2)]);
    (c["pay"], c["credit"]) = (json!("online"), json!(true));
    let o = w.shopper(&asha, "/orders", Some(c)).await;
    assert_eq!((&o["total"], &o["due"]), (&json!(200), &json!(150)));
    let (id, asked) = w.wanted("checkout").await;
    assert_eq!(asked["amount"], 15_000);
    w.captured(&id, "pay_1", 15_000).await;
    let o = w.newest().await;
    assert_eq!(o["record"]["values"]["status"], "paid");
    // Only what came by card goes back there.
    assert_eq!(o["toOriginal"], 150);
    let path = format!("/orders/{}/refunds", id_of(&o));
    let all = json!({ "method": "original", "amount": 151 });
    let (s, v) = w.call(&w.owner, Method::POST, &path, Some(all)).await;
    assert_eq!(s, INVALID, "{v}");
    // Cancelled before it is paid, the credit is there again.
    let mut c = checkout(&key(2), &[("MUG", 1)]);
    (c["pay"], c["credit"]) = (json!("online"), json!(true));
    w.credit(&customer, "30").await;
    let o = w.shopper(&asha, "/orders", Some(c)).await;
    w.paying(&o["number"], &key(2), "/orders/pay/stop", json!({}))
        .await;
    let me = w.shopper(&asha, "/account", None).await;
    assert_eq!(me["account"]["credit"], 30, "{me}");
    w.h.drop().await;
}

#[tokio::test]
async fn money_goes_back_where_it_came_from() {
    let w = online_shop().await;
    let (_, id) = w.bought(1, "pay_1").await;
    let path = format!("/orders/{id}/refunds");
    // Only owners and admins, never more than was paid, and not for other orders.
    let half = json!({ "method": "original", "amount": 80, "note": "One broke" });
    assert_eq!(w.post(&path, half.clone()).await.0, FORBIDDEN);
    let much = json!({ "method": "original", "amount": 201 });
    assert_eq!(
        w.call(&w.owner, Method::POST, &path, Some(much)).await.0,
        INVALID
    );
    let cash = w.order(&[("MUG", 1)], true).await;
    let other = format!("/orders/{}/refunds", id_of(&cash));
    let all = json!({ "method": "original" });
    let (s, v) = w
        .call(&w.owner, Method::POST, &other, Some(all.clone()))
        .await;
    assert_eq!(s, INVALID, "{v}");
    let o = w.managed(&path, half).await;
    assert_eq!(
        (&o["refunding"], &o["toOriginal"]),
        (&json!(80), &json!(120))
    );
    assert_eq!(w.list("payments").await.len(), 2, "not there yet");
    let (one, asked) = w.wanted("refund").await;
    assert_eq!(asked["amount"], 8000);

    // The gateway refuses: the money is the order's again, and somebody may send it once more.
    w.gateway(
        "refunds",
        Some(&one),
        refund("processing", None, "pay_1", 8000),
    )
    .await;
    w.gateway("refunds", Some(&one), refund("failed", None, "pay_1", 8000))
        .await;
    w.gateway("refunds", Some(&one), refund("failed", None, "pay_1", 8000))
        .await;
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(
        (&o["refunding"], &o["record"]["values"]["refunded"]),
        (&json!(0), &json!(0.0))
    );
    let tries = w.get("/online?status=refund-failed").await;
    let t = tries["items"][0].clone();
    assert_eq!(
        (&t["error"], &t["canRetry"]),
        (&json!("Not enough balance"), &json!(true))
    );
    let retry = format!("/online/{}/retry", t["id"].as_str().unwrap());
    assert_eq!(w.post(&retry, json!({})).await.0, FORBIDDEN);
    w.managed(&retry, json!({})).await;
    let (two, _) = w.wanted("refund").await;
    assert_ne!(one, two);
    let (s, _) = w
        .call(&w.owner, Method::POST, &retry, Some(json!({})))
        .await;
    assert_eq!(s, CONFLICT, "it is on its way");
    for _ in 0..2 {
        w.gateway(
            "refunds",
            Some(&two),
            refund("refunded", Some("rf_1"), "pay_1", 8000),
        )
        .await;
    }
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(o["record"]["values"]["refunded"], 80.0);
    let log = w.list("payments").await;
    assert_eq!(log.len(), 3);
    let back = log.iter().find(|p| p["reference"] == "rf_1").unwrap();
    assert_eq!(
        (&back["kind"], &back["amount"]),
        (&json!("refund"), &json!(80.0))
    );

    // Finance, or somebody at the gateway, gives a part back: it counts once, also when it was written down already.
    for _ in 0..2 {
        w.gateway(
            "refunds",
            None,
            refund("refunded", Some("rf_2"), "pay_1", 2000),
        )
        .await;
    }
    w.managed(&path, json!({ "method": "card", "amount": 30 }))
        .await;
    w.gateway(
        "refunds",
        None,
        refund("refunded", Some("rf_3"), "pay_1", 3000),
    )
    .await;
    for (payment, amount) in [("pay_9", 1000), ("pay_1", 900_000)] {
        w.gateway(
            "refunds",
            None,
            refund("refunded", Some("rf_4"), payment, amount),
        )
        .await;
    }
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(o["record"]["values"]["refunded"], 130.0);
    assert_eq!(o["toOriginal"], 70);

    // Cancelling gives the rest back by itself, when the shop wants that.
    w.settings(json!({ "onlineRefunds": "auto" })).await;
    w.done(&format!("/orders/{id}/cancel"), json!({})).await;
    let (last, asked) = w.wanted("refund").await;
    assert_eq!(asked["amount"], 7000);
    // Its number comes without our own name on it.
    w.gateway(
        "refunds",
        None,
        refund("refunded", Some("rf_5"), "pay_1", 7000),
    )
    .await;
    w.gateway(
        "refunds",
        Some(&last),
        refund("refunded", Some("rf_5"), "pay_1", 7000),
    )
    .await;
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(
        (&o["record"]["values"]["paymentStatus"], &o["refunding"]),
        (&json!("refunded"), &json!(0))
    );
    assert_eq!(o["record"]["values"]["refunded"], 200.0);

    w.settings(json!({ "onlineRefunds": "off" })).await;
    let (_, id) = w.bought(2, "pay_2").await;
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/orders/{id}/refunds"),
            Some(all),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    assert_eq!(w.get(&format!("/orders/{id}")).await["toOriginal"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_return_waits_for_its_money() {
    let w = online_shop().await;
    let (_, id) = w.bought(1, "pay_1").await;
    w.done(
        &format!("/orders/{id}/status"),
        json!({ "status": "delivered" }),
    )
    .await;
    let r = w
        .done(
            "/returns",
            json!({ "order": id, "lines": [{ "variant": "MUG", "quantity": 1 }] }),
        )
        .await;
    let rid = id_of(&r);
    for status in ["approved", "received"] {
        w.done(
            &format!("/returns/{rid}/status"),
            json!({ "status": status }),
        )
        .await;
    }
    let r = w.get(&format!("/returns/{rid}")).await;
    assert_eq!((&r["worth"], &r["toOriginal"]), (&json!(100), &json!(true)));
    let body = json!({ "method": "original" });
    let r = w.managed(&format!("/returns/{rid}/refund"), body).await;
    assert_eq!(r["record"]["values"]["status"], "refunded");
    let (one, asked) = w.wanted("refund").await;
    assert_eq!(asked["amount"], 10_000);
    w.gateway(
        "refunds",
        Some(&one),
        refund("failed", None, "pay_1", 10_000),
    )
    .await;
    let r = w.values("returns", &rid).await;
    assert_eq!(
        (&r["status"], &r["refundedAt"]),
        (&json!("received"), &Value::Null)
    );
    let failed = w.get("/online?status=refund-failed").await;
    let t = failed["items"][0]["id"].as_str().unwrap().to_owned();
    w.managed(&format!("/online/{t}/retry"), json!({})).await;
    assert_eq!(w.values("returns", &rid).await["status"], "refunded");
    // It went through at the first time, after all: counted, and the question that is open is answered by that.
    w.gateway(
        "refunds",
        Some(&one),
        refund("refunded", Some("rf_1"), "pay_1", 10_000),
    )
    .await;
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(
        (&o["record"]["values"]["refunded"], &o["refunding"]),
        (&json!(100.0), &json!(0))
    );
    // A refund that says yes after it said no.
    let path = format!("/orders/{id}/refunds");
    w.managed(&path, json!({ "method": "original", "amount": 10 }))
        .await;
    let (two, _) = w.wanted("refund").await;
    w.gateway("refunds", Some(&two), refund("failed", None, "pay_1", 1000))
        .await;
    w.gateway(
        "refunds",
        Some(&two),
        refund("refunded", Some("rf_2"), "pay_1", 1000),
    )
    .await;
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(o["record"]["values"]["refunded"], 110.0);
    w.h.drop().await;
}

#[tokio::test]
async fn the_log_belongs_to_one_shop() {
    let w = online_shop().await;
    let (number, id) = w.waiting(1).await;
    let list = w.get("/online").await;
    assert_eq!((&list["total"], &list["open"]), (&json!(1), &json!(1)));
    let find = format!("/online?q={}", number.as_str().unwrap());
    assert_eq!(w.get(&find).await["total"], 1);
    for status in ["open", "paid", "failed", "refunds"] {
        let n = w.get(&format!("/online?status={status}")).await["total"].clone();
        assert_eq!(n, json!(i32::from(status == "open")), "{status}");
    }
    assert_eq!(
        w.call(&w.member, Method::GET, "/online?status=x", None)
            .await
            .0,
        INVALID
    );
    // Another organization sees nothing of it, under its own name or this one.
    for path in ["/online".to_owned(), format!("/online/{id}")] {
        assert_ne!(w.call(&w.other, Method::GET, &path, None).await.0, OK);
        let theirs = format!("/api/o/other/shop{path}");
        let (_, v) = w.h.call(Method::GET, &theirs, None, Some(&w.other)).await;
        assert!(!v.to_string().contains("Asha"), "{v}");
    }
    let theirs = format!("/api/o/other/shop/online/{id}/check");
    let body = Some(json!({}));
    let (s, _) = w.h.call(Method::POST, &theirs, body, Some(&w.other)).await;
    assert_eq!(s, NOT_FOUND);

    // Asking again is the same question, and not at every click.
    let check = format!("/online/{id}/check");
    w.done(&check, json!({})).await;
    assert_eq!(w.many("checkout").await, 1);
    w.later(1).await;
    w.done(&check, json!({})).await;
    assert_eq!(w.many("checkout").await, 2);
    let mut t = Tools(w.h.mcp().await);
    let one = t.read("get_online_payment", json!({ "id": id })).await;
    assert_eq!(one["canAsk"], true);
    t.write("check_online_payment", json!({ "id": id })).await;
    w.captured(&id, "pay_1", 20_000).await;
    assert_eq!(w.post(&check, json!({})).await.0, CONFLICT);
    let order = json!({ "order": number, "refund": { "method": "original", "amount": 20 } });
    t.confirmed("refund_order", order).await;
    let (back, _) = w.wanted("refund").await;
    w.gateway(
        "refunds",
        Some(&back),
        refund("failed", None, "pay_1", 2000),
    )
    .await;
    let failed = t
        .read("list_online_payments", json!({ "status": "refund-failed" }))
        .await;
    let args = json!({ "id": failed["items"][0]["id"] });
    t.confirmed("retry_online_refund", args).await;
    w.later(70).await;
    w.clock_runs().await;
    assert_eq!(w.many("refund").await, 3, "asked about after an hour");
    w.h.drop().await;
}

#[tokio::test]
async fn who_pays_at_the_door_proves_the_number() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 10).await;
    let phone = json!({ "key": key(1), "phone": "098765 43210" });
    assert_eq!(w.form("/phone", phone.clone()).await.0, CONFLICT);
    w.settings(json!({ "codCode": "whatsapp", "phoneCountry": "+91" }))
        .await;
    assert_eq!(w.seen("").await["codCode"], true);
    let mut c = checkout(&key(1), &[("MUG", 1)]);
    c["phone"] = json!("098765 43210");
    let (s, v) = w.form("/orders", c.clone()).await;
    assert_eq!(s, INVALID);
    assert!(v["fields"]["phoneCode"].is_string(), "{v}");
    let mut no = phone.clone();
    no["key"] = json!("short");
    assert_eq!(w.form("/phone", no).await.0, BAD);
    let check = w.sent("/phone", phone.clone()).await;
    assert_eq!(check["status"], "asked");
    // Not a second code in the same moment.
    assert_eq!(w.sent("/phone", phone.clone()).await["id"], check["id"]);
    let all = w.requests(CODES).await;
    assert_eq!(all.len(), 1);
    assert_eq!(
        (&all[0].1["identifier"], &all[0].1["channel"]),
        (&json!("+919876543210"), &json!("whatsapp"))
    );
    let id = check["id"].as_str().unwrap().to_owned();
    let news = |from: &str, org: &str, values: Value| {
        let source = format!("ecomm.otp-requests:{id}");
        let data =
            json!({ "id": "l1", "title": "", "values": values, "changed": [], "source": source });
        let kind = "communications.otp-logs.updated";
        Envelope::new(kind, from, org, "system", 1, data)
    };
    let state = async |key: String| {
        let body = json!({ "key": key, "id": id });
        w.form("/phone/state", body).await
    };
    let good = json!({ "status": "verified" });
    w.h.send(news("client", ORG, good.clone())).await;
    w.h.send(news("communications", "other", good.clone()))
        .await;
    w.h.send(news("communications", ORG, json!({ "status": "queued" })))
        .await;
    assert_eq!(state(key(1)).await.1["status"], "asked");
    let sent = json!({ "status": "sent", "page": "https://codes.example/1" });
    w.h.send(news("communications", ORG, sent)).await;
    assert_eq!(state(key(1)).await.1["page"], "https://codes.example/1");
    assert_eq!(state(key(2)).await.0, NOT_FOUND);
    w.h.send(news("communications", ORG, good)).await;
    w.h.send(news("communications", ORG, json!({ "status": "expired" })))
        .await;
    assert_eq!(state(key(1)).await.1["status"], "verified");
    assert_eq!(w.sent("/phone", phone).await["status"], "verified");
    // It counts for this number and this browser only.
    let mut other = c.clone();
    other["phone"] = json!("98765 00000");
    assert_eq!(w.form("/orders", other).await.0, INVALID);
    let mut other = c.clone();
    other["key"] = json!(key(2));
    assert_eq!(w.form("/orders", other).await.0, INVALID);
    w.sent("/orders", c).await;
    assert_eq!(w.list("orders").await[0]["phone"], "+919876543210");
    // Five codes an hour for one number.
    for n in 3..7 {
        let body = json!({ "key": key(n), "phone": "+919876543210" });
        w.sent("/phone", body).await;
    }
    let body = json!({ "key": key(9), "phone": "+919876543210" });
    assert_eq!(w.form("/phone", body).await.0, INVALID);
    assert_eq!(w.requests(CODES).await.len(), 5);
    let checks = w.h.records.db.collection::<Document>(phones::COLL);
    assert_eq!(checks.count_documents(doc! {}).await.unwrap(), 5);
    w.h.drop().await;
}

#[tokio::test]
async fn a_subscription_is_paid_online_each_time() {
    let w = shop_with_accounts().await;
    w.settings(json!({ "subscriptionsOn": true, "onlineOn": true }))
        .await;
    let mug = w.seen("/products/mug").await["id"].clone();
    let path = format!("/products/{}", mug.as_str().unwrap());
    let on = json!({ "subscribe": { "on": true } });
    let (s, _) = w.call(&w.member, Method::PUT, &path, Some(on)).await;
    assert_eq!(s, OK);
    let (asha, _) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    let mine = "/account/subscriptions";
    assert_eq!(w.shopper(&asha, mine, None).await["online"], true);
    let want = json!({
        "variant": "MUG", "quantity": 2, "weeks": 4, "how": "online", "name": "Asha Rao", "phone": "+91 98765 43210",
        "delivery": { "line1": "1 High Street", "city": "Pune", "country": "India", "postalCode": "411001" },
    });
    let sub = w.shopper(&asha, mine, Some(want)).await;
    let number = sub["order"].clone();
    assert!(number.is_string(), "{sub}");
    // She gets a link, and the page is opened when she wants to pay.
    let letter = w.letter("subscription", "asha@example.com").await;
    assert!(
        letter.contains("Pay now") && letter.contains("3 days"),
        "{letter}"
    );
    assert_eq!(w.many("checkout").await, 0);
    let pay = async |number: &Value| {
        let body = json!({ "proof": { "order": number } });
        w.shopper(&asha, "/orders/pay", Some(body)).await;
        w.wanted("checkout").await.0
    };
    let id = pay(&number).await;
    w.later(60).await;
    w.clock_runs().await;
    assert_eq!(
        w.newest().await["record"]["values"]["status"],
        "pending",
        "its days are not over"
    );
    w.captured(&id, "pay_1", 18_000).await;
    assert_eq!(w.newest().await["record"]["values"]["status"], "paid");
    let state = async || w.shopper(&asha, mine, None).await["items"][0].clone();

    // Three orders that nobody pays, and it pauses; one that is paid lets it begin again.
    let next = async || {
        w.older(subscriptions::COLL, "nextAt", 1).await;
        subscriptions::sweep(w.h.records.clone()).await.unwrap();
        w.newest().await["record"]["values"]["number"].clone()
    };
    let lost = async || {
        next().await;
        w.later(73 * 60).await;
        w.clock_runs().await;
        assert_eq!(w.newest().await["record"]["values"]["status"], "cancelled");
    };
    lost().await;
    lost().await;
    let number = next().await;
    let id = pay(&number).await;
    w.captured(&id, "pay_2", 18_000).await;
    for _ in 0..3 {
        assert_eq!(state().await["status"], "active");
        lost().await;
    }
    assert_eq!(state().await["status"], "paused");
    w.settings(json!({ "onlineOn": false })).await;
    let change = json!({ "id": sub["id"], "change": { "what": "save", "how": "online" } });
    let (s, v) = w
        .as_shopper(&asha, "/account/subscriptions/change", Some(change))
        .await;
    assert_eq!(s, INVALID, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_subscription_paid_at_the_door_needs_a_proven_number() {
    let w = shop_with_accounts().await;
    w.settings(
        json!({ "subscriptionsOn": true, "codOn": true, "codCode": "sms", "phoneCountry": "91" }),
    )
    .await;
    let mug = w.seen("/products/mug").await["id"].clone();
    let path = format!("/products/{}", mug.as_str().unwrap());
    let on = json!({ "subscribe": { "on": true } });
    w.call(&w.member, Method::PUT, &path, Some(on)).await;
    let (asha, _) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    let mine = "/account/subscriptions";
    let mut want = json!({
        "variant": "MUG", "quantity": 1, "weeks": 4, "how": "delivery", "name": "Asha Rao", "phone": "98765 43210",
        "delivery": { "line1": "1 High Street", "city": "Pune", "country": "India", "postalCode": "411001" },
    });
    let (s, v) = w.as_shopper(&asha, mine, Some(want.clone())).await;
    assert_eq!(s, INVALID);
    assert!(v["fields"]["phoneCode"].is_string(), "{v}");
    let prove = async |n: usize, phone: &str| {
        let asked = json!({ "key": key(n), "phone": phone });
        let check = w.sent("/phone", asked).await;
        let source = format!("ecomm.otp-requests:{}", check["id"].as_str().unwrap());
        let data = json!({ "id": "l1", "title": "", "values": { "status": "verified" }, "changed": [], "source": source });
        let kind = "communications.otp-logs.updated";
        let ev = Envelope::new(kind, "communications", ORG, "system", 1, data);
        w.h.send(ev).await;
    };
    prove(1, "98765 43210").await;
    want["key"] = json!(key(1));
    let sub = w.shopper(&asha, mine, Some(want)).await;
    assert_eq!(sub["phone"], "+919876543210");
    assert!(sub["order"].is_string(), "{sub}");

    // Another number needs its own code; everything else can change without one.
    let change =
        |change: Value, n: usize| json!({ "id": sub["id"], "change": change, "key": key(n) });
    let at = "/account/subscriptions/change";
    let more = json!({ "what": "save", "quantity": 2, "phone": "+919876543210" });
    w.shopper(&asha, at, Some(change(more, 9))).await;
    let other = json!({ "what": "save", "phone": "98765 00000" });
    let (s, _) = w
        .as_shopper(&asha, at, Some(change(other.clone(), 1)))
        .await;
    assert_eq!(s, INVALID);
    prove(2, "98765 00000").await;
    let sub = w.shopper(&asha, at, Some(change(other, 2))).await;
    assert_eq!(sub["phone"], "+919876500000");
    w.h.drop().await;
}

#[tokio::test]
async fn gift_cards_are_paid_online() {
    let w = shop_with_accounts().await;
    let on = json!({ "giftCardsOn": true, "onlineOn": true, "payLaterOn": false, "payNote": "", "customerEmails": true, "teamEmail": "team@acme.com" });
    w.settings(on).await;
    let buy = |n: usize, to: &str| {
        json!({ "key": key(n), "card": { "amount": 500, "quantity": 2, "toEmail": to,
            "fromName": "Asha", "fromEmail": "asha@example.com" } })
    };
    let mine = |n: usize| json!({ "key": key(n) });
    let (pay, state) = ("/gift-cards/pay", "/gift-cards/pay/state");
    let v = w.sent("/gift-cards", buy(1, "bela@example.com")).await;
    assert_eq!((&v["online"], &v["total"]), (&json!(true), &json!(1000)));
    let told = w.letter("gift-card", "asha@example.com").await;
    assert!(told.contains(&format!("/gift-cards?pay={}", key(1))));
    assert_eq!(w.sent(state, mine(1)).await["status"], "none");
    assert_eq!(w.form(state, mine(9)).await.0, NOT_FOUND);
    assert_eq!(w.form(state, json!({ "key": "a&b" })).await.0, INVALID);

    let v = w.sent(pay, mine(1)).await;
    assert_eq!((&v["status"], &v["url"]), (&json!("waiting"), &Value::Null));
    let (id, asked) = w.wanted("checkout").await;
    assert_eq!(
        (&asked["amount"], &asked["reference"]),
        (&json!(100_000), &json!("GIFT-1001"))
    );
    let back = asked["returnUrl"].as_str().unwrap();
    assert!(back.ends_with(&format!("/p/acme/gift-cards?pay={}&back=1", key(1))));
    w.opened(&id).await;
    let v = w.sent(pay, mine(1)).await;
    assert_eq!((&v["status"], &v["url"]), (&json!("open"), &json!(PAGE)));
    assert_eq!(w.many("checkout").await, 1, "the open page is given again");
    let early = w.letters("gift-card", "bela@example.com").await;
    assert!(early.is_empty(), "no code before the money");
    for _ in 0..2 {
        w.captured(&id, "pay_1", 100_000).await;
    }
    assert_eq!(w.sent(state, mine(1)).await["status"], "paid");
    assert_eq!(w.sent(pay, mine(1)).await["status"], "paid");
    assert_eq!(w.letters("gift-card", "bela@example.com").await.len(), 2);
    let money = w.list("payments").await;
    assert_eq!(money.len(), 1, "told twice, counted once");
    assert_eq!(
        (
            &money[0]["orderNumber"],
            &money[0]["amount"],
            &money[0]["reference"]
        ),
        (&json!("GIFT-1001"), &json!(1000.0), &json!("pay_1"))
    );

    // The shop cancels one card while its buyer pays: the team hears what is too much.
    w.sent("/gift-cards", buy(2, "chen@example.com")).await;
    w.sent(pay, mine(2)).await;
    let (id, _) = w.wanted("checkout").await;
    let all = w.get("/gift-cards?status=waiting").await;
    let one = all["items"][0]["id"].as_str().unwrap();
    let path = format!("/gift-cards/{one}/cancel");
    w.managed(&path, json!({ "note": "Too many" })).await;
    w.captured(&id, "pay_2", 100_000).await;
    assert_eq!(w.letters("gift-card", "chen@example.com").await.len(), 1);
    let team = w.letters("team", "team@acme.com").await;
    assert!(team.iter().any(|t| t.contains("pay_2")), "{team:?}");

    // Paid, but the cards still wait: the clock sends them.
    w.sent("/gift-cards", buy(3, "dora@example.com")).await;
    w.sent(pay, mine(3)).await;
    w.sent("/gift-cards", buy(4, "eve@example.com")).await;
    let pages = w.h.records.db.collection::<Document>("_checkouts");
    let paid = doc! { "$set": { "status": "paid" } };
    pages
        .update_one(doc! { "about": "GIFT-1003" }, paid)
        .await
        .unwrap();
    assert_eq!(w.sent(pay, mine(3)).await["status"], "checking");
    crate::giftcards::sweep(w.h.records.clone()).await.unwrap();
    assert_eq!(w.sent(state, mine(3)).await["status"], "paid");
    assert_eq!(w.sent(state, mine(4)).await["status"], "none");

    w.settings(json!({ "onlineOn": false, "payNote": "Account 12-34" }))
        .await;
    let (s, _) = w.form(pay, mine(4)).await;
    assert_eq!(s, CONFLICT);
    let all = w.get("/gift-cards?status=waiting").await;
    for c in all["items"].as_array().unwrap() {
        let path = format!("/gift-cards/{}/cancel", c["id"].as_str().unwrap());
        w.managed(&path, json!({ "note": "Closed" })).await;
    }
    assert_eq!(w.sent(state, mine(4)).await["status"], "cancelled");
}
