//! Parcels: what is asked of Integrations, and what its answers and news do to an order.

use super::tools::Tools;
use super::*;
use portal_engine::events::Envelope;

const ASKED: &str = "ecomm.shipping-requests.created";

/// A shop that books couriers, in the courier's currency.
pub(super) async fn sending() -> World {
    let w = shop().await;
    w.settings(json!({ "shippingOn": true, "parcelWeight": 400, "pickupName": "Main", "pickupPostcode": "411001" }))
        .await;
    w.product("Mug", "MUG", "100", 10).await;
    w
}

fn home() -> Value {
    json!({ "name": "Asha Rao", "phone": "+91 98765 43210", "line1": "1 Park Street", "city": "Pune", "region": "MH", "postalCode": "411045", "country": "India" })
}

impl World {
    /// A paid order of two mugs with a whole address: its id and number.
    pub(super) async fn to_send(&self, cod: bool) -> (String, String) {
        self.sent_of("MUG", cod).await
    }

    /// [`Self::to_send`] with two of another product, paid.
    pub(super) async fn to_send_of(&self, sku: &str) -> (String, String) {
        self.sent_of(sku, false).await
    }

    async fn sent_of(&self, sku: &str, cod: bool) -> (String, String) {
        let mut body = json!({
            "name": "Asha Rao", "email": "asha@example.com", "phone": "+91 98765 43210", "delivery": home(),
            "lines": [{ "variant": sku, "quantity": 2 }], "payOnDelivery": cod,
        });
        if !cod {
            body["payment"] = json!({ "method": "card" });
        }
        let o = self.done("/orders", body).await;
        let number = o["record"]["values"]["number"].as_str().unwrap().to_owned();
        (id_of(&o), number)
    }

    /// What Integrations was asked last: the request's id and its values.
    pub(super) async fn asked(&self) -> (String, Value) {
        let last = self
            .h
            .records
            .db
            .collection::<Document>("_outbox")
            .find_one(doc! { "routingKey": ASKED })
            .sort(doc! { "$natural": -1 })
            .await
            .unwrap()
            .expect("a request");
        let body: Value = serde_json::from_str(last.get_str("body").unwrap()).unwrap();
        let data = &body["data"];
        (
            data["id"].as_str().unwrap().to_owned(),
            data["values"].clone(),
        )
    }

    /// Integrations answers the last request.
    pub(super) async fn answer(&self, outcome: Result<Value, &str>) {
        let (id, asked) = self.asked().await;
        self.h.send(answer_to(ORG, &id, &asked, outcome)).await;
    }

    pub(super) async fn news(&self, number: &str, status: &str, awb: &str) {
        let values = json!({ "portal": "ecomm", "order": number, "status": status, "awb": awb, "statusText": "Seen", "courier": "Own delivery" });
        self.h.send(shipment(ORG, values)).await;
    }

    pub(super) async fn order_now(&self, id: &str) -> Value {
        self.get(&format!("/orders/{id}")).await
    }

    /// Asks for prices, gets them and books.
    pub(super) async fn booked(&self, id: &str, awb: &str) {
        self.done(&format!("/orders/{id}/parcel/rates"), json!({}))
            .await;
        self.answer(Ok(prices("INR"))).await;
        self.done(&format!("/orders/{id}/parcel/book"), json!({}))
            .await;
        self.answer(Ok(at_courier("booked", awb))).await;
    }
}

pub(super) fn answer_to(
    org: &str,
    id: &str,
    asked: &Value,
    outcome: Result<Value, &str>,
) -> Envelope {
    let values = json!({
        "kind": asked["kind"], "order": asked["order"], "status": if outcome.is_ok() { "completed" } else { "failed" },
        "error": outcome.as_ref().err(), "data": outcome.as_ref().ok(),
    });
    let source = format!("ecomm.shipping-requests:{id}");
    let data =
        json!({ "id": "a1", "title": "", "values": values, "changed": [], "source": source });
    let kind = "integrations.shipping-answers.created";
    Envelope::new(kind, "integrations", org, "system", 1, data)
}

fn shipment(org: &str, values: Value) -> Envelope {
    let data = json!({ "id": "s1", "title": "", "values": values, "changed": [], "source": "ecomm.shipping-requests:x" });
    let kind = "integrations.shipments.updated";
    Envelope::new(kind, "integrations", org, "system", 1, data)
}

pub(super) fn prices(currency: &str) -> Value {
    json!({ "currency": currency, "rates": [
        { "courier": "7", "name": "Fast", "price": 90.5, "days": 2, "cod": false, "recommended": true },
        { "courier": "9", "name": "Own delivery", "price": 60, "days": null, "cod": true, "recommended": false },
    ] })
}

pub(super) fn at_courier(status: &str, awb: &str) -> Value {
    json!({
        "status": status, "statusText": "Booked", "courier": "Own delivery", "awb": awb, "trackingUrl": format!("https://track.example/{awb}"),
        "labelUrl": "https://label.example/1.pdf", "eta": "2026-12-22", "error": "",
    })
}

#[tokio::test]
async fn an_order_goes_out_with_a_courier() {
    let w = sending().await;
    let (id, number) = w.to_send(true).await;
    let path = |what: &str| format!("/orders/{id}/parcel/{what}");
    let o = w.order_now(&id).await;
    assert_eq!(
        o["parcel"]["size"],
        json!({ "weight": 800, "length": 20, "width": 15, "height": 10 })
    );
    assert_eq!(
        (&o["parcel"]["can"]["rates"], &o["parcel"]["can"]["book"]),
        (&json!(true), &json!(false))
    );
    let why = w.refused(&path("book"), json!({}), CONFLICT, "").await;
    assert!(why.contains("prices first"), "{why}");
    let heavy = json!({ "weight": 0, "height": 301 });
    w.refused(&path("rates"), heavy, INVALID, "height").await;

    let o = w.done(&path("rates"), json!({ "weight": 1250 })).await;
    assert_eq!(o["parcel"]["waiting"], "rates");
    let (_, asked) = w.asked().await;
    assert_eq!(
        (&asked["kind"], &asked["status"]),
        (&json!("rates"), &json!("queued"))
    );
    assert_eq!(
        (&asked["order"], &asked["toPostcode"]),
        (&json!(number), &json!("411045"))
    );
    assert_eq!(
        (&asked["fromPostcode"], &asked["weightKg"]),
        (&json!("411001"), &json!(1.25))
    );
    assert_eq!(asked["cod"], 200, "what is still to be paid");
    w.answer(Ok(prices("INR"))).await;
    let o = w.order_now(&id).await;
    assert_eq!(o["parcel"]["waiting"], Value::Null);
    assert_eq!(o["parcel"]["prices"]["rates"][1]["price"], 60.0);
    assert_eq!(o["parcel"]["size"]["weight"], 1250);

    // The recommended one does not collect money.
    let fast = json!({ "courier": "7" });
    w.refused(&path("book"), fast, INVALID, "courier").await;
    let nobody = json!({ "courier": "0" });
    w.refused(&path("book"), nobody, INVALID, "courier").await;
    let o = w.done(&path("book"), json!({})).await;
    assert_eq!(
        (&o["parcel"]["status"], &o["parcel"]["price"]),
        (&json!("asked"), &json!(60.0))
    );
    assert_eq!(o["record"]["values"]["status"], "pending");
    let (_, asked) = w.asked().await;
    assert_eq!(
        (&asked["kind"], &asked["courier"]),
        (&json!("book"), &json!("9"))
    );
    assert_eq!(asked["to"]["state"], "MH");
    assert_eq!(
        (&asked["items"][0]["sku"], &asked["items"][0]["quantity"]),
        (&json!("MUG"), &json!(2))
    );

    // Not twice, and nothing under it changes while it is being booked.
    for what in ["book", "rates"] {
        let why = w.refused(&path(what), json!({}), CONFLICT, "").await;
        assert!(why.contains("already has a parcel"), "{why}");
    }
    let cancel = format!("/orders/{id}/cancel");
    let why = w
        .refused(&cancel, json!({ "why": "other" }), CONFLICT, "")
        .await;
    assert!(why.contains("being booked at this moment"), "{why}");
    let contact = format!("/orders/{id}/contact");
    let mut moved = home();
    moved["city"] = json!("Mumbai");
    w.refused(&contact, json!({ "delivery": moved }), CONFLICT, "")
        .await;
    w.done(
        &contact,
        json!({ "delivery": home(), "note": "Ring twice" }),
    )
    .await;
    assert_eq!(w.events(ASKED).await, 2);

    let before = w.events("ecomm.orders.updated").await;
    for _ in 0..2 {
        w.answer(Ok(at_courier("booked", "AWB1"))).await;
    }
    assert_eq!(
        w.events("ecomm.orders.updated").await,
        before + 1,
        "said twice, heard once"
    );
    let o = w.order_now(&id).await;
    let v = &o["record"]["values"];
    assert_eq!(
        (&v["status"], &v["trackingNumber"]),
        (&json!("packed"), &json!("AWB1"))
    );
    assert_eq!(v["courier"], "own-delivery", "named as in the shop's list");
    assert_eq!(o["parcel"]["labelUrl"], "https://label.example/1.pdf");
    assert_eq!(o["parcel"]["can"]["cancel"], true);

    for (status, then) in [
        ("in-transit", "shipped"),
        ("booked", "shipped"),
        ("out-for-delivery", "shipped"),
        ("delivered", "delivered"),
        ("returned", "delivered"),
    ] {
        w.news(&number, status, "AWB1").await;
        let v = w.values("orders", &id).await;
        assert_eq!(v["status"], then, "{status}");
    }
    let o = w.order_now(&id).await;
    assert_eq!(o["parcel"]["status"], "delivered");
    let told: Vec<&str> = o["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert!(told.contains(&"Out for delivery"), "{told:?}");
    assert!(told.contains(&"Shipped, tracking number AWB1"), "{told:?}");
    let why = w.refused(&path("label"), json!({}), CONFLICT, "").await;
    assert!(why.contains("end"), "{why}");
    w.refused(&path("rates"), json!({}), CONFLICT, "").await;
    w.refused(&path("paint"), json!({}), NOT_FOUND, "").await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_parcel_is_called_back_and_booked_again() {
    let w = sending().await;
    let (id, number) = w.to_send(false).await;
    let path = |what: &str| format!("/orders/{id}/parcel/{what}");
    let why = w.refused(&path("track"), json!({}), CONFLICT, "").await;
    assert!(why.contains("no parcel"), "{why}");
    // A courier that says no can be asked again.
    w.done(&path("rates"), json!({})).await;
    w.answer(Ok(prices("INR"))).await;
    w.done(&path("book"), json!({ "courier": "9" })).await;
    w.answer(Err("The wallet is empty.")).await;
    let o = w.order_now(&id).await;
    assert_eq!(
        (&o["parcel"]["status"], &o["parcel"]["error"]),
        (&json!("failed"), &json!("The wallet is empty."))
    );
    assert_eq!(o["record"]["values"]["status"], "paid");
    w.done(&path("book"), json!({})).await;
    assert_eq!(w.asked().await.1["courier"], "7", "the recommended one");
    w.answer(Ok(at_courier("booked", "AWB1"))).await;

    w.done(&path("label"), json!({})).await;
    let why = w.refused(&path("cancel"), json!({}), CONFLICT, "").await;
    assert!(why.contains("not answered yet"), "{why}");
    w.answer(Err("No label yet.")).await;
    let o = w.order_now(&id).await;
    assert_eq!(
        (&o["parcel"]["status"], &o["parcel"]["error"]),
        (&json!("booked"), &json!("No label yet."))
    );
    w.done(&path("cancel"), json!({})).await;
    w.answer(Ok(at_courier("cancelled", "AWB1"))).await;
    let o = w.order_now(&id).await;
    assert_eq!(o["parcel"]["status"], "cancelled");
    let v = &o["record"]["values"];
    assert_eq!(
        (&v["status"], &v["trackingNumber"]),
        (&json!("packed"), &Value::Null)
    );
    w.news(&number, "in-transit", "AWB1").await;
    assert_eq!(
        w.order_now(&id).await["parcel"]["status"],
        "cancelled",
        "late news of the old one"
    );

    w.booked(&id, "AWB2").await;
    let o = w.order_now(&id).await;
    assert_eq!(o["record"]["values"]["trackingNumber"], "AWB2");
    w.news(&number, "picked-up", "AWB2").await;
    let why = w.refused(&path("cancel"), json!({}), CONFLICT, "").await;
    assert!(why.contains("already has the parcel"), "{why}");
    w.settings(json!({ "teamEmail": "team@acme.com" })).await;
    w.news(&number, "failed-delivery", "AWB2").await;
    w.done(&path("track"), json!({})).await;
    let mut seen = at_courier("failed-delivery", "AWB2");
    seen["steps"] =
        json!([{ "at": "2026-12-20 10:00", "text": "Nobody at home", "place": "Pune" }]);
    w.answer(Ok(seen)).await;
    let o = w.order_now(&id).await;
    assert_eq!(o["parcel"]["steps"][0]["text"], "Nobody at home");
    let letters = w.list("notices").await;
    assert_eq!(letters.len(), 1, "{letters:?}");
    assert!(
        letters[0]["subject"]
            .as_str()
            .unwrap()
            .ends_with("Could not be delivered")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn only_orders_that_may_go_are_booked() {
    let w = sending().await;
    let no = |id: &str| format!("/orders/{id}/parcel/rates");
    let o = id_of(&w.order(&[("MUG", 1)], false).await);
    let why = w.refused(&no(&o), json!({}), CONFLICT, "").await;
    assert!(why.contains("not paid"), "{why}");
    let o = id_of(&w.order(&[("MUG", 1)], true).await);
    let why = w.refused(&no(&o), json!({}), CONFLICT, "").await;
    assert!(
        why.contains("the address, the city, the state, the postal code"),
        "{why}"
    );
    let o = id_of(&w.delivered(&[("MUG", 1)]).await);
    let why = w.refused(&no(&o), json!({}), CONFLICT, "").await;
    assert!(why.contains("already sent"), "{why}");

    // Prices count for the order as it was, and in the shop's currency.
    let (id, _) = w.to_send(false).await;
    let book = format!("/orders/{id}/parcel/book");
    w.done(&no(&id), json!({})).await;
    w.answer(Ok(prices("USD"))).await;
    let why = w.refused(&book, json!({}), CONFLICT, "").await;
    assert!(why.contains("counts in USD"), "{why}");
    w.done(&no(&id), json!({})).await;
    w.answer(Ok(json!({ "currency": "INR", "rates": [] })))
        .await;
    let why = w.refused(&book, json!({}), CONFLICT, "").await;
    assert!(why.contains("No courier takes"), "{why}");
    w.done(
        &format!("/orders/{id}/contact"),
        json!({ "note": "Blue door" }),
    )
    .await;
    let why = w.refused(&book, json!({}), CONFLICT, "").await;
    assert!(why.contains("prices first"), "{why}");

    // Nobody answered: the page says so and the order is free again.
    w.done(&no(&id), json!({})).await;
    w.answer(Ok(prices("INR"))).await;
    w.done(&book, json!({})).await;
    let old = doc! { "$set": { "waiting.at": 0_i64 } };
    let rows = w.h.records.db.collection::<Document>("_shop_parcels");
    rows.update_one(doc! { "_id": &id }, old).await.unwrap();
    let o = w.order_now(&id).await;
    assert_eq!(o["parcel"]["status"], "failed");
    assert!(o["parcel"]["error"].as_str().unwrap().contains("No answer"));
    let stop = json!({ "why": "other" });
    w.done(&format!("/orders/{id}/cancel"), stop).await;
    // An answer after all: the order stays cancelled, the parcel can be called back.
    w.answer(Ok(at_courier("booked", "AWB9"))).await;
    let o = w.order_now(&id).await;
    let v = &o["record"]["values"];
    assert_eq!(
        (&v["status"], &v["trackingNumber"]),
        (&json!("cancelled"), &Value::Null)
    );
    assert_eq!(o["parcel"]["can"]["cancel"], true);

    w.settings(json!({ "shippingOn": false })).await;
    let (id, _) = w.to_send(false).await;
    let why = w.refused(&no(&id), json!({}), CONFLICT, "").await;
    assert!(why.contains("settings first"), "{why}");
    w.h.drop().await;
}

#[tokio::test]
async fn two_at_once_book_one_parcel() {
    let w = sending().await;
    let (id, _) = w.to_send(false).await;
    w.done(&format!("/orders/{id}/parcel/rates"), json!({}))
        .await;
    w.answer(Ok(prices("INR"))).await;
    let book = format!("/orders/{id}/parcel/book");
    let stop = format!("/orders/{id}/cancel");
    let (a, b, c) = tokio::join!(
        w.post(&book, json!({})),
        w.post(&book, json!({})),
        w.post(&stop, json!({ "why": "other" })),
    );
    let done = [&a, &b, &c].iter().filter(|(s, _)| *s == OK).count();
    assert_eq!(done, 1, "{a:?} {b:?} {c:?}");
    let booked = u64::from(c.0 != OK);
    assert_eq!(w.events(ASKED).await, 1 + booked);
    w.h.drop().await;
}

#[tokio::test]
async fn others_neither_see_nor_change_it() {
    let w = sending().await;
    let (id, number) = w.to_send(false).await;
    let path = format!("/api/o/{ORG}/shop/orders/{id}/parcel/rates");
    let (s, _) =
        w.h.call(Method::POST, &path, Some(json!({})), Some(&w.other))
            .await;
    assert!(!s.is_success(), "{s}");
    let (s, _) = w.h.call(Method::POST, &path, Some(json!({})), None).await;
    assert!(!s.is_success(), "{s}");
    w.done(&format!("/orders/{id}/parcel/rates"), json!({}))
        .await;
    let (request, asked) = w.asked().await;
    // The same number in another organization, another portal's parcel, an answer to another portal, and a broken one.
    let elsewhere = answer_to("other", &request, &asked, Ok(prices("INR")));
    w.h.send(elsewhere).await;
    let foreign = json!({ "portal": "support", "order": number, "status": "booked", "awb": "X1" });
    w.h.send(shipment(ORG, foreign)).await;
    let mut ev = answer_to(ORG, &request, &asked, Ok(prices("INR")));
    ev.data["source"] = json!(format!("support.shipping-requests:{request}"));
    w.h.send(ev).await;
    let kind = "integrations.shipments.updated";
    w.h.send(Envelope::new(
        kind,
        "integrations",
        ORG,
        "system",
        1,
        json!({}),
    ))
    .await;
    let o = w.order_now(&id).await;
    assert_eq!(
        (&o["parcel"]["status"], &o["parcel"]["waiting"]),
        (&json!(""), &json!("rates"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_shopper_follows_it() {
    let w = sending().await;
    w.settings(json!({ "pageOn": true })).await;
    let (id, number) = w.to_send(false).await;
    let mine = json!({ "order": number, "email": "asha@example.com", "phone": "9876543210" });
    let find = |body: Value| {
        let path = format!(
            "/api/public/shop/{ORG}/orders/{}",
            body["do"].as_str().unwrap()
        );
        let body = body["body"].clone();
        async {
            let path = path;
            w.h.call(Method::POST, &path, Some(body), None).await
        }
    };
    let look = json!({ "do": "find", "body": mine });
    let (s, o) = find(look.clone()).await;
    assert_eq!(s, OK, "{o}");
    assert_eq!(
        (&o["parcel"], &o["canCancel"]),
        (&Value::Null, &json!(true))
    );
    w.done(&format!("/orders/{id}/parcel/rates"), json!({}))
        .await;
    w.answer(Ok(prices("INR"))).await;
    w.done(&format!("/orders/{id}/parcel/book"), json!({}))
        .await;
    let (_, o) = find(look.clone()).await;
    assert_eq!(
        (&o["parcel"], &o["canCancel"]),
        (&Value::Null, &json!(false))
    );
    let stop = json!({ "do": "cancel", "body": { "proof": mine } });
    let (s, v) = find(stop).await;
    assert_eq!(s, CONFLICT, "{v}");
    w.answer(Ok(at_courier("booked", "AWB1"))).await;
    w.news(&number, "out-for-delivery", "AWB1").await;
    let (_, o) = find(look).await;
    assert_eq!(
        (&o["parcel"]["status"], &o["parcel"]["eta"]),
        (&json!("out-for-delivery"), &json!("2026-12-22"))
    );
    assert_eq!(o["parcel"]["price"], Value::Null, "what it cost the shop");
    assert_eq!(o["trackingUrl"], "https://track.example/AWB1");
    let hidden = o["events"].as_array().unwrap();
    assert!(hidden.iter().all(|e| e["kind"] != "parcel"), "{hidden:?}");
    w.h.drop().await;
}

#[tokio::test]
async fn tools_book_a_parcel() {
    let w = sending().await;
    let (_, number) = w.to_send(false).await;
    let mut t = Tools(w.h.mcp().await);
    let one = json!({ "order": number });
    let heavy = json!({ "order": number, "parcel": { "weight": 900 } });
    let o = t.write("ask_parcel_prices", heavy).await;
    assert_eq!(o["parcel"]["waiting"], "rates");
    w.answer(Ok(prices("INR"))).await;
    let why = json!({ "reason": "A test" });
    for tool in ["book_parcel", "cancel_parcel"] {
        let e = t.tried(tool, one.clone(), why.clone()).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
    }
    let fast = json!({ "order": number, "book": { "courier": "7" } });
    t.confirmed("book_parcel", fast).await;
    w.answer(Ok(at_courier("booked", "AWB1"))).await;
    for (tool, kind) in [("get_parcel_label", "label"), ("track_parcel", "track")] {
        let o = t.write(tool, one.clone()).await;
        assert_eq!(o["parcel"]["waiting"], kind);
        w.answer(Ok(at_courier("booked", "AWB1"))).await;
    }
    t.confirmed("cancel_parcel", one.clone()).await;
    w.answer(Ok(at_courier("cancelled", "AWB1"))).await;
    let o = t.read("get_order", one).await;
    assert_eq!(o["parcel"]["status"], "cancelled");
    w.h.drop().await;
}

#[tokio::test]
async fn the_customer_hears_that_it_comes_today() {
    let w = sending().await;
    w.settings(json!({ "customerEmails": true })).await;
    let (id, number) = w.to_send(true).await;
    w.booked(&id, "AWB1").await;
    for _ in 0..2 {
        w.news(&number, "out-for-delivery", "AWB1").await;
    }
    let all = w.letters("shipped", "asha@example.com").await;
    let today: Vec<_> = all.iter().filter(|l| l.contains("today")).collect();
    assert_eq!(today.len(), 1, "{all:?}");
    assert!(today[0].contains("ready"), "{today:?}");
    w.h.drop().await;
}

#[tokio::test]
async fn the_customer_hears_that_nobody_was_home() {
    let w = sending().await;
    w.settings(json!({ "customerEmails": true })).await;
    let (id, number) = w.to_send(true).await;
    w.booked(&id, "AWB1").await;
    for status in ["out-for-delivery", "failed-delivery", "failed-delivery"] {
        w.news(&number, status, "AWB1").await;
    }
    let all = w.letters("shipped", "asha@example.com").await;
    let missed: Vec<_> = all.iter().filter(|l| l.contains("next try")).collect();
    assert_eq!(missed.len(), 1, "{all:?}");
    assert!(missed[0].contains("ready"), "{missed:?}");
    let v = w.values("orders", &id).await;
    assert!(v["deliveryFailedAt"].is_string(), "{v:?}");
    assert!(v["outForDeliveryAt"].is_string(), "{v:?}");
    w.h.drop().await;
}

#[tokio::test]
async fn an_order_closes_when_its_parcel_came_back() {
    let w = sending().await;
    w.settings(json!({ "customerEmails": true, "teamEmail": "team@acme.com" }))
        .await;
    let (id, number) = w.to_send(false).await;
    assert_eq!(w.list("products").await[0]["stock"], json!(8));
    w.booked(&id, "AWB1").await;
    for status in ["failed-delivery", "returning"] {
        w.news(&number, status, "AWB1").await;
    }
    assert_eq!(w.values("orders", &id).await["status"], "shipped");
    for _ in 0..2 {
        w.news(&number, "returned", "AWB1").await;
    }
    let v = w.values("orders", &id).await;
    assert_eq!(
        (&v["status"], &v["cancelReason"]),
        (&json!("cancelled"), &json!("not-delivered"))
    );
    assert_eq!(w.list("products").await[0]["stock"], json!(10));
    let told = w.letters("cancelled", "asha@example.com").await;
    assert!(told.len() == 1 && told[0].contains("came back"), "{told:?}");
    let team = w.letters("team", "team@acme.com").await;
    assert!(team.last().unwrap().contains("give the money back"));

    // Nothing was paid at the door, and a shop may count its goods itself.
    w.settings(json!({ "restockOnCancel": false })).await;
    let (id, number) = w.to_send(true).await;
    w.booked(&id, "AWB2").await;
    w.news(&number, "returned", "AWB2").await;
    assert_eq!(w.values("orders", &id).await["due"], json!(0.0));
    assert_eq!(w.list("products").await[0]["stock"], json!(8));
    let team = w.letters("team", "team@acme.com").await;
    assert!(!team.last().unwrap().contains("give the money back"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_desk_says_how_the_courier_connection_stands() {
    let w = sending().await;
    let line = async || w.get("/shipping").await["courier"].clone();
    let tell = async |what: &str, at: &str, values: Value| {
        let data = json!({ "id": "c1", "title": "", "values": values, "changed": [] });
        let kind = format!("integrations.{what}");
        let mut ev = Envelope::new(&kind, "integrations", ORG, "system", 0, data);
        ev.occurred_at = at.to_owned();
        w.h.send(ev).await;
    };
    let slot = |state: &str, message: &str| json!({ "slot": "shipping", "name": "Shipping", "state": state, "message": message, "provider": "Shiprocket", "connection": "Main", "connections": 1 });
    let alert = |kind: &str, chosen: bool| json!({ "kind": kind, "slot": "shipping", "message": "Main has 12.00 INR left.", "isDefault": chosen });
    assert_eq!(line().await, Value::Null);

    let news = "slots.created";
    let mut mail = slot("off", "Email is off.");
    mail["slot"] = json!("email");
    tell(news, "2026-12-01T10:00:00.000Z", mail).await;
    tell(
        "alerts.created",
        "2026-12-01T10:00:00.000Z",
        alert("low-balance", false),
    )
    .await;
    tell(
        "alerts.created",
        "2026-12-01T10:00:00.000Z",
        alert("expiring", true),
    )
    .await;
    assert_eq!(line().await, Value::Null);

    tell(
        news,
        "2026-12-01T10:00:00.000Z",
        slot("working", "Sends through Main."),
    )
    .await;
    let now = line().await;
    assert_eq!(
        (&now["state"], &now["low"]),
        (&json!("working"), &Value::Null)
    );
    tell(
        "alerts.created",
        "2026-12-02T10:00:00.000Z",
        alert("low-balance", true),
    )
    .await;
    let news = "slots.updated";
    tell(
        news,
        "2026-12-02T10:01:00.000Z",
        slot("attention", "Main is low on credit."),
    )
    .await;
    // Older news that comes late changes nothing.
    tell(
        news,
        "2026-12-01T09:00:00.000Z",
        slot("off", "Main is switched off."),
    )
    .await;
    let now = line().await;
    assert_eq!(
        (&now["state"], &now["low"]["text"]),
        (&json!("attention"), &json!("Main has 12.00 INR left."))
    );
    assert_eq!(
        w.h.records
            .db
            .collection::<Document>("_shop_courier_lines")
            .count_documents(doc! {})
            .await
            .unwrap(),
        1
    );

    tell(
        news,
        "2026-12-03T10:00:00.000Z",
        slot("working", "Sends through Main."),
    )
    .await;
    assert_eq!(
        line().await,
        json!({ "state": "working", "message": "Sends through Main.", "provider": "Shiprocket", "low": null })
    );
    w.h.drop().await;
}
