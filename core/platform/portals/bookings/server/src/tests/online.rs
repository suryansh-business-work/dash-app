//! Paying on a page of the payment gateway, and money that goes back the same way.

use super::*;
use portal_engine::events::Envelope;

/// What Integrations says, about the request `source` when there is one.
fn news(kind: &str, request: Option<&str>, v: Value) -> Envelope {
    let source = request.map(|r| format!("bookings.payment-requests:{r}"));
    let data = json!({ "id": "n", "title": "", "values": v, "changed": [], "source": source });
    let by = "integrations@events";
    Envelope::new(kind, "integrations", ORG, by, 0, data)
}

fn page_open(request: &str) -> Envelope {
    let v = json!({ "status": "open", "url": format!("https://pay.gateway.test/{request}") });
    news(crate::online::PAGES, Some(request), v)
}

fn paid(request: Option<&str>, number: &Value, id: &str, amount: i64) -> Envelope {
    let v = json!({ "status": "captured", "reference": number, "amount": amount, "currency": "INR", "providerPaymentId": id });
    news(crate::clock::PAID, request, v)
}

fn refund(request: Option<&str>, status: &str, v: Value) -> Envelope {
    let mut all = json!({ "status": status, "currency": "INR", "error": "No money left." });
    all.as_object_mut().unwrap().extend(values(v));
    news(crate::online::REFUNDS, request, all)
}

impl World {
    /// What was asked of Integrations, of one kind, the oldest first.
    async fn asked(&self, kind: &str) -> Vec<Values> {
        let all = self.h.told("bookings.payment-requests.created").await;
        let all = all.into_iter().map(values);
        all.filter(|v| v.s("kind") == kind).collect()
    }

    /// A booking of 15 that has to be paid before; its record's id, number and private key.
    async fn unpaid(&self, service: &str, email: &str, time: &str) -> (String, Value, String) {
        let start = self.at(&monday(), time).await;
        let wish = json!({ "service": service, "start": start });
        let made = ok(self.book(email, wish).await);
        let k = made["key"].as_str().unwrap().to_owned();
        (self.id_of(&made["number"]).await, made["number"].clone(), k)
    }

    async fn id_of(&self, number: &Value) -> String {
        let of = doc! { "values.number": number.as_str().unwrap() };
        let found = self.h.records.coll("bookings").find_one(of).await.unwrap();
        found.unwrap().get_str("_id").unwrap().to_owned()
    }

    async fn pay(&self, key: &str) -> Said {
        self.visit(Method::POST, "/my/pay", json!({}), key).await
    }

    /// Opens a page to pay on, and answers its number.
    async fn page_for(&self, key: &str) -> String {
        ok(self.pay(key).await);
        let asked = self.asked("checkout").await;
        asked.last().unwrap().s("requestId").to_owned()
    }

    /// Lets the next try of every refund be now, and the clock look.
    async fn later(&self, id: &str) {
        self.set(
            "bookings",
            id,
            doc! { "detail.backs.$[].at": now() - 2 * crate::cx::HOUR },
        )
        .await;
        self.tick().await;
    }

    async fn before(&self) -> String {
        let more = json!({ "payment": "before", "price": 15 });
        self.service("Haircut", more, &[]).await
    }
}

#[tokio::test]
async fn a_booking_is_paid_on_the_gateways_page() {
    let w = World::new().await;
    let cut = w.before().await;
    let (id, number, k) = w.unpaid(&cut, "a@x.test", "10:00").await;
    let mail = w.mails("pending", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("Pay, see or cancel it"));

    // Nobody without the private key can ask for a page.
    assert_eq!(w.pay("nope").await.0, 404);
    let first = ok(w.pay(&k).await);
    assert_eq!(
        first["payPage"],
        json!({ "on": true, "status": "waiting", "url": "" })
    );
    let asked = w.asked("checkout").await;
    assert_eq!(asked.len(), 1);
    let ask = &asked[0];
    assert_eq!(
        (ask.n("amount"), ask.s("currency"), ask.s("reference")),
        (1500, "INR", number.as_str().unwrap())
    );
    let back = ask.s("returnUrl");
    assert!(back.ends_with("/p/aurora/my?paid=1"), "{back}");
    assert!(!ask.values().any(|v| v.to_string().contains(&k)), "no key");

    // The page comes, and is given again as long as it is open.
    let r = ask.s("requestId").to_owned();
    w.h.send(page_open(&r)).await;
    let page = ok(w.pay(&k).await)["payPage"].clone();
    assert_eq!(page["url"], format!("https://pay.gateway.test/{r}"));
    assert_eq!(w.asked("checkout").await.len(), 1);

    // Forged: another portal says it, or nobody knows the booking, or the payment has no number.
    let mut forged = paid(Some(&r), &number, "pay_x", 1500);
    forged.source = "crm".into();
    w.h.send(forged).await;
    w.h.send(paid(Some(&r), &json!("BK-NOBODY"), "pay_x", 1500))
        .await;
    w.h.send(paid(Some(&r), &number, "", 1500)).await;
    assert_eq!(w.values("bookings", &id).await.s("status"), "pending");

    // Told three times, counted once.
    for _ in 0..3 {
        w.h.send(paid(Some(&r), &number, "pay_1", 1500)).await;
    }
    let v = w.values("bookings", &id).await;
    assert_eq!(
        (v.s("status"), v.cents("paid"), v.cents("refundDue")),
        ("confirmed", 1500, 0)
    );
    assert_eq!(w.h.told("bookings.payments.created").await.len(), 1);
    let again = w.pay(&k).await;
    assert_eq!(again.0, 409, "{}", again.1);
    let mine = ok(w.visit(Method::GET, "/my", Value::Null, &k).await);
    assert_eq!(
        mine["payPage"],
        json!({ "on": false, "status": "paid", "url": "" })
    );

    // Cancelled in time: everything goes back through the gateway.
    let gone = ok(w.visit(Method::POST, "/my/cancel", json!({}), &k).await);
    assert_eq!(gone["refundDue"], 15.0);
    let asked = w.asked("refund").await;
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (asked[0].s("paymentId"), asked[0].n("amount")),
        ("pay_1", 1500)
    );
    let path = format!("bookings/bookings/{id}");
    let full = w.get(&path).await;
    assert_eq!(
        (&full["flying"], &full["kept"]),
        (&json!(15.0), &json!(0.0))
    );
    // Meanwhile nobody gives it back a second time by hand.
    let twice = json!({ "amount": 15 });
    let twice = w.boss(Method::POST, &format!("{path}/refund"), twice).await;
    assert!(
        field(&twice, "amount").contains("on its way back"),
        "{}",
        twice.1
    );
    let r = asked[0].s("requestId");
    w.h.send(refund(Some(r), "processing", json!({}))).await;
    let done = json!({ "providerRefundId": "rf_1", "providerPaymentId": "pay_1", "amount": 1500 });
    for source in [Some(r), Some(r), None] {
        w.h.send(refund(source, "refunded", done.clone())).await;
    }
    let v = w.values("bookings", &id).await;
    assert_eq!(
        (v.cents("refunded"), v.cents("refundDue"), v.s("payment")),
        (1500, 0, "refunded")
    );
    let money = w.h.told("bookings.payments.created").await;
    assert_eq!(money.len(), 2);
    assert_eq!(money[1]["reference"], "rf_1");
    let mail = w.mails("payment", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("card or account it came from"));
    w.h.drop().await;
}

#[tokio::test]
async fn without_a_gateway_the_own_link_is_left() {
    let w = World::new().await;
    w.settings(json!({ "payLink": "https://pay.test/{number}" }))
        .await;
    let cut = w.before().await;
    let (id, _, k) = w.unpaid(&cut, "a@x.test", "10:00").await;
    let r = w.page_for(&k).await;
    let v = json!({ "status": "failed", "error": "No gateway." });
    w.h.send(news(crate::online::PAGES, Some(&r), v)).await;
    let mine = ok(w.visit(Method::GET, "/my", Value::Null, &k).await);
    assert_eq!(mine["payPage"]["status"], "failed");
    assert!(
        mine["payLink"]
            .as_str()
            .unwrap()
            .starts_with("https://pay.test/BK-")
    );

    // The hold is over, though the clock has not seen it yet.
    let late = doc! { "values.holdUntil": iso(now() - 1000) };
    w.set("bookings", &id, late).await;
    assert_eq!(w.pay(&k).await.0, 409);

    // Turned off, there is only the own link.
    w.settings(json!({ "payOnline": false })).await;
    let (_, _, k) = w.unpaid(&cut, "b@x.test", "12:00").await;
    let mine = ok(w.visit(Method::GET, "/my", Value::Null, &k).await);
    assert_eq!(mine["payPage"]["on"], false);
    assert_eq!(w.pay(&k).await.0, 409);

    // A currency without smaller coins cannot say 15.50: the gateway is not asked.
    let v = json!({ "id": "s", "title": "App settings", "values": { "currency": "JPY" } });
    let by = "admin@events";
    let kind = "admin.app-settings.updated";
    w.h.send(Envelope::new(kind, "admin", ORG, by, 0, v)).await;
    w.settings(json!({ "payOnline": true })).await;
    let more = json!({ "payment": "before", "price": 15.5 });
    let wash = w.service("Wash", more, &[]).await;
    let (_, _, k) = w.unpaid(&wash, "c@x.test", "14:00").await;
    let before = w.asked("checkout").await.len();
    assert_eq!(ok(w.pay(&k).await)["payPage"]["status"], "failed");
    assert_eq!(w.asked("checkout").await.len(), before);
    w.h.drop().await;
}

#[tokio::test]
async fn late_and_double_payments_go_back_by_themselves() {
    let w = World::new().await;
    w.settings(json!({ "teamEmail": "desk@aurora.test" })).await;
    let cut = w.before().await;
    let (id, number, k) = w.unpaid(&cut, "a@x.test", "10:00").await;
    let r = w.page_for(&k).await;
    w.h.send(page_open(&r)).await;
    let late = doc! { "values.holdUntil": iso(now() - 1000) };
    w.set("bookings", &id, late).await;
    w.tick().await;
    assert_eq!(w.values("bookings", &id).await.s("status"), "cancelled");
    for _ in 0..2 {
        w.h.send(paid(Some(&r), &number, "pay_1", 1500)).await;
    }
    let v = w.values("bookings", &id).await;
    assert_eq!((v.s("status"), v.cents("refundDue")), ("cancelled", 1500));
    let mail = w.mails("payment", "a@x.test").await.pop().unwrap();
    assert!(mail.s("body").contains("you get it back"));

    // The gateway says no: three tries, each asked once, then a person has to do it.
    for n in 1..=3 {
        let asked = w.asked("refund").await;
        assert_eq!(asked.len(), n);
        let r = asked[n - 1].s("requestId").to_owned();
        w.h.send(refund(Some(&r), "failed", json!({}))).await;
        w.h.send(refund(Some(&r), "failed", json!({}))).await;
        w.tick().await;
        assert_eq!(w.asked("refund").await.len(), n, "not before its time");
        w.later(&id).await;
    }
    assert_eq!(w.asked("refund").await.len(), 3);
    let team = w.mails("team", "desk@aurora.test").await;
    let told = team
        .iter()
        .filter(|m| m.s("subject").starts_with("Money to give back"));
    assert_eq!(told.count(), 1);
    assert_eq!(w.get("bookings/today").await["refundsDue"], 15.0);
    let path = format!("bookings/bookings/{id}/refund");
    w.post(&path, json!({ "amount": 15, "reference": "UPI 1" }))
        .await;
    // The gateway did it after all: it is written down, and not counted twice.
    let asked = w.asked("refund").await;
    let r = asked[2].s("requestId");
    let done = json!({ "providerRefundId": "rf_9", "amount": 1500 });
    w.h.send(refund(Some(r), "refunded", done)).await;
    let v = w.values("bookings", &id).await;
    assert_eq!((v.cents("refunded"), v.cents("refundDue")), (1500, 0));
    let log = w.get(&format!("bookings/bookings/{id}")).await["log"].to_string();
    assert!(log.contains("rf_9"), "{log}");

    // Paid twice, on two pages: the second one goes back, and the booking stays.
    let (id, number, k) = w.unpaid(&cut, "b@x.test", "12:00").await;
    let r = w.page_for(&k).await;
    w.h.send(paid(Some(&r), &number, "pay_2", 1500)).await;
    w.h.send(paid(Some(&r), &number, "pay_3", 1500)).await;
    let v = w.values("bookings", &id).await;
    assert_eq!(
        (v.s("status"), v.cents("paid"), v.cents("refundDue")),
        ("confirmed", 3000, 1500)
    );
    let back = w.asked("refund").await.pop().unwrap();
    assert_eq!((back.s("paymentId"), back.n("amount")), ("pay_3", 1500));
    // Cancelled while that is on its way: the rest goes back as well, and no more than that.
    ok(w.visit(Method::POST, "/my/cancel", json!({}), &k).await);
    let v = w.values("bookings", &id).await;
    assert_eq!(v.cents("refundDue"), 3000);
    let back = w.asked("refund").await.pop().unwrap();
    assert_eq!((back.s("paymentId"), back.n("amount")), ("pay_2", 1500));
    w.h.drop().await;
}

#[tokio::test]
async fn refunds_made_elsewhere_and_silence_of_the_gateway() {
    let w = World::new().await;
    w.settings(json!({ "teamEmail": "desk@aurora.test" })).await;
    let cut = w.before().await;
    let (id, number, k) = w.unpaid(&cut, "a@x.test", "10:00").await;
    let r = w.page_for(&k).await;
    // Another currency is not counted; the team hears of it once.
    let mut other = paid(Some(&r), &number, "pay_e", 1500);
    other.data["values"]["currency"] = json!("EUR");
    w.h.send(other.clone()).await;
    other.id = "again".into();
    w.h.send(other).await;
    assert_eq!(w.values("bookings", &id).await.cents("paid"), 0);
    let looks = w.mails("team", "desk@aurora.test").await;
    let looks = looks.iter().filter(|m| m.s("subject").contains("Look at"));
    assert_eq!(looks.count(), 1);

    w.h.send(paid(Some(&r), &number, "pay_1", 1500)).await;
    // Somebody gives a part back at the gateway itself.
    let part = json!({ "providerRefundId": "rf_1", "providerPaymentId": "pay_1", "amount": 500 });
    for _ in 0..2 {
        w.h.send(refund(None, "refunded", part.clone())).await;
    }
    w.h.send(refund(
        None,
        "refunded",
        json!({ "providerPaymentId": "pay_1", "amount": 500 }),
    ))
    .await;
    w.h.send(refund(
        None,
        "refunded",
        json!({ "providerPaymentId": "pay_0", "amount": 500 }),
    ))
    .await;
    w.h.send(refund(None, "refunded", json!({}))).await;
    assert_eq!(w.values("bookings", &id).await.cents("refunded"), 500);

    // The rest is due after the team cancels. Nothing is heard for an hour: it is asked again under the same number.
    w.post(&format!("bookings/bookings/{id}/cancel"), json!({}))
        .await;
    let first = w.asked("refund").await;
    assert_eq!((first.len(), first[0].n("amount")), (1, 1000));
    w.later(&id).await;
    let twice = w.asked("refund").await;
    assert_eq!(twice.len(), 2);
    assert_eq!(first[0].s("requestId"), twice[1].s("requestId"));
    // Refused, and given back in Finance before the next try: there is no next try.
    w.h.send(refund(
        Some(first[0].s("requestId")),
        "failed",
        json!({ "providerPaymentId": "pay_1" }),
    ))
    .await;
    w.set("bookings", &id, doc! { "values.refundDue": 0 }).await;
    w.later(&id).await;
    w.later(&id).await;
    assert_eq!(w.asked("refund").await.len(), 2);

    // The refund of ours is told by its payment only: it is that one, once.
    let (id, number, k) = w.unpaid(&cut, "b@x.test", "12:00").await;
    let r = w.page_for(&k).await;
    w.h.send(paid(Some(&r), &number, "pay_2", 1500)).await;
    ok(w.visit(Method::POST, "/my/cancel", json!({}), &k).await);
    let ours = w.asked("refund").await.pop().unwrap();
    let all = json!({ "providerRefundId": "rf_2", "providerPaymentId": "pay_2", "amount": 1500 });
    w.h.send(refund(None, "refunded", all.clone())).await;
    w.h.send(refund(Some(ours.s("requestId")), "refunded", all))
        .await;
    let v = w.values("bookings", &id).await;
    assert_eq!((v.cents("refunded"), v.cents("refundDue")), (1500, 0));
    assert_eq!(
        w.get(&format!("bookings/bookings/{id}")).await["flying"],
        0.0
    );
    w.h.drop().await;
}
