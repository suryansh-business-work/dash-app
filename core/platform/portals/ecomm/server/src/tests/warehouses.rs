//! Warehouses: where products lie, an address the courier knows, and orders that go out in several parcels.

use super::parcels::{answer_to, at_courier, prices, sending};
use super::tools::Tools;
use super::*;

const ASKED: &str = "ecomm.shipping-requests.created";

fn house(name: &str, code: &str) -> Value {
    json!({
        "name": name, "email": "store@acme.com",
        "address": { "name": "Ravi", "phone": "+91 98765 00000", "line1": "7 Dock Road", "city": "Pune", "region": "MH", "postalCode": code, "country": "India" },
    })
}

impl World {
    /// A warehouse an owner adds: its id.
    pub(super) async fn warehouse(&self, name: &str, code: &str) -> String {
        let v = self.managed("/warehouses", house(name, code)).await;
        let all = v["items"].as_array().unwrap();
        let one = all.iter().find(|w| w["name"] == json!(name)).unwrap();
        one["id"].as_str().unwrap().to_owned()
    }

    async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.owner, Method::PUT, path, Some(body)).await
    }

    /// The newest request of `kind` about `order`: its id and values.
    async fn asked_about(&self, kind: &str, order: &str) -> (String, Value) {
        let outbox = self.h.records.db.collection::<Document>("_outbox");
        let mut found = outbox
            .find(doc! { "routingKey": ASKED })
            .sort(doc! { "$natural": -1 })
            .await
            .unwrap();
        while found.advance().await.unwrap() {
            let row = found.deserialize_current().unwrap();
            let body: Value = serde_json::from_str(row.get_str("body").unwrap()).unwrap();
            let v = &body["data"]["values"];
            if v["kind"] == json!(kind) && v["order"].as_str().unwrap_or_default() == order {
                return (body["data"]["id"].as_str().unwrap().to_owned(), v.clone());
            }
        }
        panic!("nobody asked for {kind} of {order}");
    }

    async fn answer_about(&self, kind: &str, order: &str, outcome: Result<Value, &str>) {
        let (id, asked) = self.asked_about(kind, order).await;
        self.h.send(answer_to(ORG, &id, &asked, outcome)).await;
    }

    async fn status(&self, id: &str) -> String {
        let v = self.values("orders", id).await;
        v["status"].as_str().unwrap().to_owned()
    }
}

/// Mugs in the main warehouse, lamps in another one, and an order of both: its id and number, and the lamps' warehouse.
async fn two_places() -> (World, String, String, String) {
    let w = sending().await;
    w.warehouse("North", "411001").await;
    let south = w.warehouse("South", "560001").await;
    let lamp = w.product("Lamp", "LAMP", "300", 10).await;
    let (s, v) = w
        .put(&format!("/products/{lamp}"), json!({ "warehouse": south }))
        .await;
    assert_eq!((s, &v["warehouseName"]), (OK, &json!("South")), "{v}");
    let (id, number) = both(&w, true).await;
    (w, id, number, south)
}

/// An order of two mugs and one lamp, 500 in all.
async fn both(w: &World, cod: bool) -> (String, String) {
    let mut body = json!({
        "name": "Asha Rao", "email": "asha@example.com", "phone": "+91 98765 43210", "payOnDelivery": cod,
        "delivery": { "line1": "1 Park Street", "city": "Pune", "region": "MH", "postalCode": "411045", "country": "India" },
        "lines": [{ "variant": "MUG", "quantity": 2 }, { "variant": "LAMP", "quantity": 1 }],
    });
    if !cod {
        body["payment"] = json!({ "method": "card" });
    }
    let o = w.done("/orders", body).await;
    let number = o["record"]["values"]["number"].as_str().unwrap().to_owned();
    (id_of(&o), number)
}

#[tokio::test]
async fn one_is_always_the_main_one() {
    let w = shop().await;
    w.refused("/warehouses", house("North", "411001"), FORBIDDEN, "")
        .await;
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            "/warehouses",
            Some(json!({ "email": "x" })),
        )
        .await;
    assert_eq!(s, INVALID);
    for field in [
        "name",
        "email",
        "address.phone",
        "address.city",
        "address.postalCode",
    ] {
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let north = w.warehouse("North", "411001").await;
    let south = w.warehouse("South", "560001").await;
    let main = async || -> Vec<(String, bool)> {
        let v = w.get("/warehouses").await;
        let all = v["items"].as_array().unwrap().iter();
        all.map(|x| {
            (
                x["name"].as_str().unwrap().to_owned(),
                x["main"] == json!(true),
            )
        })
        .collect()
    };
    assert_eq!(
        main().await,
        [("North".into(), true), ("South".into(), false)]
    );
    let at = |id: &str| format!("/warehouses/{id}");
    let (s, v) = w.put(&at(&north), house("North", "411001")).await;
    assert_eq!((s, v["fields"]["main"].is_string()), (INVALID, true), "{v}");
    let (s, v) = w.put(&at(&south), house("NORTH", "1234")).await;
    assert_eq!((s, v["fields"]["name"].is_string()), (INVALID, true), "{v}");

    // Both want to be the main one in the same moment: one of them is.
    let first = |name: &str| {
        let mut h = house(name, "411001");
        h["main"] = json!(true);
        h
    };
    let (one, two) = (at(&north), at(&south));
    let (a, b) = tokio::join!(w.put(&one, first("North")), w.put(&two, first("South")),);
    assert_eq!((a.0, b.0), (OK, OK), "{a:?} {b:?}");
    assert_eq!(main().await.iter().filter(|m| m.1).count(), 1);
    w.put(&at(&south), first("South")).await;

    // What lies there keeps it.
    let mug = w.product("Mug", "MUG", "100", 5).await;
    w.done(
        "/products/bulk",
        json!({ "ids": [mug], "warehouse": north }),
    )
    .await;
    let delete = async |id: &str| w.call(&w.owner, Method::DELETE, &at(id), None).await;
    let (s, v) = delete(&north).await;
    assert_eq!(s, CONFLICT);
    assert!(
        v["error"].as_str().unwrap().contains("1 product lies"),
        "{v}"
    );
    assert!(
        delete(&south).await.1["error"]
            .as_str()
            .unwrap()
            .contains("main one first")
    );
    let wrong = json!({ "ids": [mug], "warehouse": "nowhere" });
    let v = w.done("/products/bulk", wrong).await;
    assert_eq!(v["results"][0]["ok"], json!(false), "{v}");
    let (s, v) = w
        .put(
            &format!("/products/{mug}"),
            json!({ "warehouse": "nowhere" }),
        )
        .await;
    assert_eq!(
        (s, v["fields"]["warehouse"].is_string()),
        (INVALID, true),
        "{v}"
    );
    let o = id_of(&w.order(&[("MUG", 1)], true).await);
    w.done("/products/bulk", json!({ "ids": [mug], "warehouse": "" }))
        .await;
    let (_, v) = delete(&north).await;
    assert!(v["error"].as_str().unwrap().contains("1 order is"), "{v}");
    w.done(&format!("/orders/{o}/cancel"), json!({ "why": "other" }))
        .await;
    assert_eq!(delete(&north).await.0, OK);
    assert_eq!(delete(&south).await.0, OK, "the last one may go");
    assert_eq!(delete(&south).await.0, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn others_see_none_of_them() {
    let w = shop().await;
    let north = w.warehouse("North", "411001").await;
    let theirs = |path: &str| format!("/api/o/other/shop{path}");
    let get = async |path: &str| {
        w.h.call(Method::GET, &theirs(path), None, Some(&w.other))
            .await
    };
    assert_eq!(get("/warehouses").await.1["items"], json!([]));
    let path = theirs(&format!("/warehouses/{north}"));
    let (s, _) =
        w.h.call(
            Method::PUT,
            &path,
            Some(house("Mine", "1234")),
            Some(&w.other),
        )
        .await;
    assert_eq!(s, NOT_FOUND);
    let (s, _) = w.h.call(Method::DELETE, &path, None, Some(&w.other)).await;
    assert_eq!(s, NOT_FOUND);
    let body =
        json!({ "values": { "name": "Cup" }, "variants": [{ "price": 1 }], "warehouse": north });
    let (s, v) =
        w.h.call(
            Method::POST,
            &theirs("/products"),
            Some(body),
            Some(&w.other),
        )
        .await;
    assert_eq!(
        (s, v["fields"]["warehouse"].is_string()),
        (INVALID, true),
        "{v}"
    );
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/shop/warehouses"),
            None,
            Some(&w.other),
        )
        .await;
    assert!(!s.is_success());
    w.h.drop().await;
}

#[tokio::test]
async fn a_product_can_be_asked_to_lie_somewhere() {
    let w = shop().await;
    w.settings(json!({ "publishNeeds": ["warehouse"] })).await;
    let mug = json!({ "values": { "name": "Mug", "status": "active" }, "variants": [{ "sku": "MUG", "price": 100 }] });
    let why = w.refused("/products", mug.clone(), INVALID, "status").await;
    assert!(why.contains("a warehouse couriers fetch it from"), "{why}");
    let mut draft = mug.clone();
    draft["values"]["status"] = json!("draft");
    let p = w.done("/products", draft).await;
    let check = |p: &Value| {
        let all = p["checks"].as_array().unwrap().iter();
        all.clone().find(|c| c["id"] == "warehouse").unwrap()["ok"].clone()
    };
    assert_eq!(check(&p), json!(false));
    let on = json!({ "ids": [id_of(&p)], "status": "active" });
    let v = w.done("/products/status", on.clone()).await;
    assert_eq!(v["results"][0]["ok"], json!(false), "{v}");
    w.warehouse("North", "411001").await;
    let v = w.done("/products/status", on).await;
    assert_eq!(v["results"][0]["ok"], json!(true), "{v}");
    assert_eq!(
        check(&w.get(&format!("/products/{}", id_of(&p))).await),
        json!(true)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_courier_is_told_the_address() {
    let w = shop().await;
    let north = w.warehouse("North", "411001").await;
    let ask = format!("/warehouses/{north}/register");
    let (s, _) = w.call(&w.owner, Method::POST, &ask, Some(json!({}))).await;
    assert_eq!(s, CONFLICT, "couriers are off");
    w.settings(json!({ "shippingOn": true, "parcelWeight": 400, "pickupName": "Main", "pickupPostcode": "411001" }))
        .await;
    w.refused(&ask, json!({}), FORBIDDEN, "").await;
    let v = w.managed(&ask, json!({})).await;
    assert_eq!(v["items"][0]["waiting"], json!(true));
    let (s, _) = w.call(&w.owner, Method::POST, &ask, Some(json!({}))).await;
    assert_eq!(s, CONFLICT, "not twice");
    let (request, asked) = w.asked_about("pickup", "").await;
    assert_eq!(
        (&asked["pickup"], &asked["state"], &asked["postcode"]),
        (&json!("North"), &json!("MH"), &json!("411001"))
    );
    let state = async || {
        let w = w.get("/warehouses").await["items"][0].clone();
        (
            w["courier"].clone(),
            w["note"].clone(),
            w["waiting"].clone(),
        )
    };
    let done = Ok(json!({ "status": "waiting", "note": "Check your phone." }));
    // An answer meant for another organization changes nothing.
    w.h.send(answer_to("other", &request, &asked, done.clone()))
        .await;
    assert_eq!(state().await.2, json!(true));
    w.h.send(answer_to(ORG, &request, &asked, done)).await;
    assert_eq!(
        state().await,
        (json!("waiting"), json!("Check your phone."), json!(false))
    );
    w.managed(&ask, json!({})).await;
    w.answer_about("pickup", "", Err("No such account.")).await;
    assert_eq!(
        state().await,
        (json!("failed"), json!("No such account."), json!(false))
    );
    w.managed(&ask, json!({})).await;
    w.answer_about("pickup", "", Ok(json!({ "status": "ready" })))
        .await;
    assert_eq!(state().await.0, json!("ready"));
    // Somewhere else: the courier does not know that yet.
    let mut moved = house("North", "411099");
    moved["main"] = json!(true);
    w.put(&format!("/warehouses/{north}"), moved).await;
    assert_eq!(state().await.0, json!(""));
    // Nobody answers.
    w.managed(&ask, json!({})).await;
    let rows = w.h.records.db.collection::<Document>("_shop_warehouses");
    let old = doc! { "$set": { "asked.at": 1_i64 } };
    rows.update_one(doc! { "_id": &north }, old).await.unwrap();
    let (courier, note, waiting) = state().await;
    assert_eq!((courier, waiting), (json!("failed"), json!(false)));
    assert!(note.as_str().unwrap().contains("No answer"));
    w.h.drop().await;
}

#[tokio::test]
async fn an_order_goes_out_in_a_parcel_per_warehouse() {
    let (w, id, number, south) = two_places().await;
    w.settings(json!({ "pageOn": true })).await;
    let second = format!("{number}-2");
    let o = w.order_now(&id).await;
    let (a, b) = (&o["parcel"], &o["otherParcels"][0]);
    assert_eq!(
        (&a["warehouse"], &b["warehouse"]),
        (&json!("North"), &json!("South"))
    );
    assert_eq!((&a["collect"], &b["collect"]), (&json!(200), &json!(300)));
    assert_eq!(
        b["lines"],
        json!([{ "title": "Lamp", "sku": "LAMP", "quantity": 1 }])
    );
    assert_eq!((&b["number"], &b["n"]), (&json!(second), &json!(2)));

    // The second one starts at its own warehouse, with its own share of the money.
    let path = |what: &str, n: u8| format!("/orders/{id}/parcel/{what}?n={n}");
    w.refused(&path("rates", 3), json!({}), NOT_FOUND, "").await;
    for n in [1, 2] {
        w.done(&path("rates", n), json!({})).await;
    }
    let (_, asked) = w.asked_about("rates", &second).await;
    assert_eq!(
        (&asked["fromPostcode"], &asked["pickup"], &asked["cod"]),
        (&json!("560001"), &json!("South"), &json!(300))
    );
    for order in [&number, &second] {
        w.answer_about("rates", order, Ok(prices("INR"))).await;
    }
    for n in [1, 2] {
        w.done(&path("book", n), json!({})).await;
    }
    let (_, asked) = w.asked_about("book", &second).await;
    assert_eq!(asked["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&asked["pickup"], &asked["value"]),
        (&json!("South"), &json!(300))
    );

    // It is packed, shipped and delivered once both are.
    for (status, then) in [
        ("booked", ["pending", "packed"]),
        ("in-transit", ["packed", "shipped"]),
        ("delivered", ["shipped", "delivered"]),
    ] {
        w.news(&second, status, "B1").await;
        assert_eq!(w.status(&id).await, then[0], "{status}");
        w.news(&number, status, "A1").await;
        assert_eq!(w.status(&id).await, then[1], "{status}");
    }
    assert_eq!(w.values("orders", &id).await["trackingNumber"], "A1");
    let proof = json!({ "order": number, "email": "asha@example.com", "phone": "9876543210" });
    let find = format!("/api/public/shop/{ORG}/orders/find");
    let (s, o) = w.h.call(Method::POST, &find, Some(proof), None).await;
    assert_eq!(s, OK, "{o}");
    let all = o["parcels"].as_array().unwrap();
    assert_eq!(all.len(), 2, "{o}");
    assert_eq!(
        (
            &all[1]["trackingNumber"],
            &all[1]["lines"][0]["title"],
            &all[1]["warehouse"]
        ),
        (&json!("B1"), &json!("Lamp"), &Value::Null)
    );

    // Another one waits for its address: the warehouse stays.
    both(&w, true).await;
    let gone = format!("/warehouses/{south}");
    assert_eq!(
        w.call(&w.owner, Method::DELETE, &gone, None).await.0,
        CONFLICT
    );
    w.h.drop().await;
}

#[tokio::test]
async fn all_parcels_come_back_before_the_order_is_cancelled() {
    let (w, id, number, _) = two_places().await;
    let second = format!("{number}-2");
    let many = json!({ "orders": [id] });
    let out = w.done("/shipping/book", many.clone()).await;
    assert_eq!(out["results"].as_array().unwrap().len(), 2, "{out}");
    for (order, awb) in [(&number, "A1"), (&second, "B1")] {
        w.answer_about("rates", order, Ok(prices("INR"))).await;
        w.answer_about("book", order, Ok(at_courier("booked", awb)))
            .await;
    }
    assert_eq!(w.status(&id).await, "packed");
    let labels = w.done("/shipping/labels", many).await;
    assert_eq!(labels["results"][1]["done"]["awb"], "B1", "{labels}");

    let stop = format!("/orders/{id}/cancel");
    let o = w.done(&stop, json!({ "why": "other" })).await;
    assert_eq!(o["otherParcels"][0]["cancelling"], json!(true));
    w.refused(&stop, json!({ "why": "other" }), CONFLICT, "")
        .await;
    w.answer_about("cancel", &number, Ok(at_courier("cancelled", "A1")))
        .await;
    assert_eq!(
        w.status(&id).await,
        "packed",
        "the other one is still there"
    );
    w.answer_about("cancel", &second, Ok(at_courier("cancelled", "B1")))
        .await;
    assert_eq!(w.status(&id).await, "cancelled");
    let products = w.list("products").await;
    assert!(
        products.iter().all(|p| p["stock"] == 10),
        "once: {products:?}"
    );

    // Both answers in the same moment, on two servers: cancelled once, and nobody is told it failed.
    let (id, number) = both(&w, false).await;
    let second = format!("{number}-2");
    w.done("/shipping/book", json!({ "orders": [id] })).await;
    for (order, awb) in [(&number, "A2"), (&second, "B2")] {
        w.answer_about("rates", order, Ok(prices("INR"))).await;
        w.answer_about("book", order, Ok(at_courier("booked", awb)))
            .await;
    }
    w.done(&format!("/orders/{id}/cancel"), json!({ "why": "other" }))
        .await;
    tokio::join!(
        w.answer_about("cancel", &number, Ok(at_courier("cancelled", "A2"))),
        w.answer_about("cancel", &second, Ok(at_courier("cancelled", "B2"))),
    );
    assert_eq!(w.status(&id).await, "cancelled");
    let products = w.list("products").await;
    assert!(
        products.iter().all(|p| p["stock"] == 10),
        "once: {products:?}"
    );
    let o = w.order_now(&id).await;
    let said: Vec<&str> = o["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert!(
        !said.contains(&"The order could not be cancelled"),
        "{said:?}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn one_of_two_parcels_needs_somebody() {
    let (w, id, number, _) = two_places().await;
    let second = format!("{number}-2");
    w.done("/shipping/book", json!({ "orders": [id] })).await;
    w.answer_about("rates", &number, Ok(prices("INR"))).await;
    w.answer_about("book", &number, Ok(at_courier("booked", "A1")))
        .await;
    w.answer_about("rates", &second, Err("Too heavy.")).await;
    let list = w.get("/shipping").await;
    assert_eq!(list["total"], 1, "{list}");
    let one = &list["items"][0];
    assert_eq!(
        (&one["order"], &one["n"], &one["number"]),
        (&json!(id), &json!(2), &json!(second))
    );
    // Again: only the one that did not go.
    let out = w.done("/shipping/book", json!({ "orders": [id] })).await;
    assert_eq!(out["results"].as_array().unwrap().len(), 1, "{out}");
    assert_eq!(out["results"][0]["n"], json!(2));
    w.h.drop().await;
}

#[tokio::test]
async fn tools_run_the_warehouses() {
    let w = sending().await;
    let mut t = Tools(w.h.mcp().await);
    let v = t
        .confirmed(
            "save_warehouse",
            json!({ "warehouse": house("North", "411001") }),
        )
        .await;
    let id = v["items"][0]["id"].clone();
    assert_eq!(t.read("list_warehouses", json!({})).await, v);
    let v = t.confirmed("register_warehouse", json!({ "id": id })).await;
    assert_eq!(v["items"][0]["waiting"], json!(true));
    let v = t.confirmed("delete_warehouse", json!({ "id": id })).await;
    assert_eq!(v["items"], json!([]));
    w.h.drop().await;
}
