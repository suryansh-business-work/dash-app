//! More of the shop's phone app: points at the checkout, an order once more, what is sent back, the invoice as a file,
//! saved products and the email when something is back.

use super::app::{PHONE, button, home_address};
use super::parcels;
use super::store::{checkout, key, open_shop, somebody};
use super::*;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::map_request;
use portal_engine::customer;

const PIXEL: &[u8] = include_bytes!("pixel.png");
const OTHER: &str = "+919800000799";

impl World {
    /// The API as the app of whoever has this key calls it.
    fn phone(&self, key: &str) -> Harness {
        let mine = HeaderValue::from_str(key).unwrap();
        let add = map_request(move |mut req: Request<Body>| {
            req.headers_mut().insert(customer::HEADER, mine.clone());
            std::future::ready(req)
        });
        Harness {
            app: self.h.app.clone().layer(add),
            records: self.h.records.clone(),
            state: self.h.state.clone(),
        }
    }

    /// Sends a picture as the camera of the app does.
    async fn picture(&self, key: &str, url: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let phone = self.phone(key);
        phone.upload(url, "photo.jpg", bytes, None).await
    }

    /// A file the app opens: its status and what is in it.
    async fn file(&self, key: &str, url: &str) -> (StatusCode, String) {
        let phone = self.phone(key);
        let res = phone.raw(Method::GET, url, Body::empty(), None, None).await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1_000_000).await;
        (
            status,
            String::from_utf8_lossy(&bytes.unwrap()).into_owned(),
        )
    }

    /// An order of the app's customer that is delivered: its number and route.
    async fn got_theirs(&self, who: &str, n: usize, lines: &[(&str, i64)]) -> (String, String) {
        let (s, o) = self
            .app(who, "orders", Some(checkout(&key(n), lines)))
            .await;
        assert_eq!(s, OK, "{o}");
        let number = o["number"].as_str().unwrap().to_owned();
        let all = self.h.records.all(ORG, "orders", &Map::new()).await;
        let all = all.unwrap();
        let id = &all
            .iter()
            .find(|r| r.values["number"] == o["number"])
            .unwrap()
            .id;
        let path = format!("/orders/{id}/status");
        self.done(&path, json!({ "status": "delivered" })).await;
        (number, o["route"].as_str().unwrap().to_owned())
    }

    /// The balance of the only customer.
    async fn points(&self) -> i64 {
        self.list("customers").await[0]["points"]
            .as_f64()
            .unwrap_or(0.0) as i64
    }
}

fn says(screen: &Value, text: &str) {
    assert!(screen.to_string().contains(text), "no {text}: {screen}");
}

#[tokio::test]
async fn points_pay_a_part_at_the_checkout() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 9).await;
    w.settings(
        json!({ "loyaltyOn": true, "pointValue": 1, "minPoints": 20, "maxPointsPercent": 50 }),
    )
    .await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let home = w.screen(&rhea, "home").await;
    w.press(&rhea, &home, "Add", json!({})).await;
    let ask = w.screen(&rhea, "checkout").await;
    w.press(&rhea, &ask, "Keep the address", home_address())
        .await;
    let none = w.screen(&rhea, "checkout").await;
    assert!(!none.to_string().contains("You have"), "{none}");
    let id = w.h.records.all(ORG, "customers", &Map::new()).await;
    let id = id.unwrap()[0].id.clone();
    let give = |n: i64| json!({ "customer": id, "points": n, "note": "A gift" });
    w.managed("/loyalty", give(10)).await;
    let few = w.screen(&rhea, "checkout").await;
    says(&few, "They can be used from 20 points on.");
    w.managed("/loyalty", give(110)).await;
    let home = w.screen(&rhea, "home").await;
    says(&home, "Worth ");
    // Half of the order at most, as the shop wants it.
    let pay = w.screen(&rhea, "checkout").await;
    says(&pay, "You have 120 points");
    w.press(&rhea, &pay, "Use 50 points", json!({})).await;
    let pay = w.screen(&rhea, "checkout").await;
    says(&pay, "50 points used");
    w.press(&rhea, &pay, "Keep my points", json!({})).await;
    let pay = w.screen(&rhea, "checkout").await;
    w.press(&rhea, &pay, "Use 50 points", json!({})).await;
    says(&w.screen(&rhea, "cart").await, "\"label\":\"Points\"");
    let pay = w.screen(&rhea, "checkout").await;
    // The points were spent elsewhere meanwhile: the price is another one and nothing is ordered.
    w.managed("/loyalty", give(-90)).await;
    let (s, v) = w.tried(&rhea, &pay, "Pay on delivery", json!({})).await;
    assert_eq!(s, CONFLICT, "{v}");
    let pay = w.screen(&rhea, "checkout").await;
    let o = w.press(&rhea, &pay, "Pay on delivery", json!({})).await;
    assert_eq!((&o["total"], &o["due"]), (&json!(70), &json!(70)));
    assert_eq!(w.points().await, 0);
    // Cancelled they come back, and the next cart starts without them.
    let order = w.screen(&rhea, o["route"].as_str().unwrap()).await;
    w.press(&rhea, &order, "Cancel the order", json!({})).await;
    assert_eq!(w.points().await, 30);
    let home = w.screen(&rhea, "home").await;
    w.press(&rhea, &home, "Add", json!({})).await;
    let pay = w.screen(&rhea, "checkout").await;
    assert!(button(&pay["root"], "Use 30 points").is_some(), "{pay}");
    w.settings(json!({ "maxPointsPercent": 10 })).await;
    says(&w.screen(&rhea, "checkout").await, "too small for points");
    // Somebody else has their own points: none. Nobody signed in has any.
    let arjun = w.in_app("c-2", "Arjun", OTHER).await;
    let cart = json!({ "lines": [{ "variant": "MUG", "quantity": 1 }], "points": true });
    let (_, q) = w.app(&arjun, "cart", Some(cart.clone())).await;
    assert_eq!((&q["pointsUsed"], &q["total"]), (&json!(0), &json!(100)));
    assert_eq!(w.sent("/cart", cart).await["pointsMost"]["points"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn an_order_once_more() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 9).await;
    let cup = w.product("Cup", "CUP", "50", 5).await;
    w.product("Pot", "POT", "20", 3).await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let lines = [("MUG", 2), ("CUP", 1), ("POT", 2)];
    let (number, route) = w.got_theirs(&rhea, 1, &lines).await;
    let order = w.screen(&rhea, &route).await;
    let gone = doc! { "$set": { "values.status": "archived" } };
    let products = w.h.records.coll("products");
    products
        .update_one(doc! { "_id": &cup }, gone)
        .await
        .unwrap();
    let v = w.press(&rhea, &order, "Order again", json!({})).await;
    assert_eq!(v["route"], format!("again/{number}"));
    let said = w.screen(&rhea, v["route"].as_str().unwrap()).await;
    says(&said, "Cup: no longer in the shop.");
    says(&said, "Pot: only 1 of 2 can be ordered.");
    says(&said, "is in your cart");
    let cart = w.screen(&rhea, "cart").await;
    says(&cart, "2 × ");
    says(&cart, "1 × ");
    assert!(!cart.to_string().contains("No longer"), "{cart}");
    // Pressed twice nothing is there twice.
    w.press(&rhea, &order, "Order again", json!({})).await;
    assert_eq!(w.screen(&rhea, "cart").await["root"], cart["root"]);
    // All of it is there: straight to the cart. None of it: the app says so.
    let (_, route) = w.got_theirs(&rhea, 2, &[("MUG", 1)]).await;
    let order = w.screen(&rhea, &route).await;
    let v = w.press(&rhea, &order, "Order again", json!({})).await;
    assert_eq!(v["route"], "cart");
    products
        .update_many(doc! {}, doc! { "$set": { "values.status": "archived" } })
        .await
        .unwrap();
    let v = w.press(&rhea, &order, "Order again", json!({})).await;
    let said = w.screen(&rhea, v["route"].as_str().unwrap()).await;
    says(&said, "Nothing of this order can be bought now.");
    // Not with an order of somebody else.
    let arjun = w.in_app("c-2", "Arjun", OTHER).await;
    let body = json!({ "order": number });
    let (s, _) = w.app(&arjun, "me/again", Some(body)).await;
    assert_eq!(s, NOT_FOUND);
    let path = format!("me/screens/again/{number}");
    assert_eq!(w.app(&arjun, &path, None).await.0, NOT_FOUND);
    says(&w.screen(&arjun, "cart").await, "Your cart is empty");
    w.h.drop().await;
}

#[tokio::test]
async fn something_goes_back_with_a_photo_and_a_courier() {
    let w = parcels::sending().await;
    w.settings(json!({ "pageOn": true })).await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    says(&w.screen(&rhea, "returns").await, "Nothing sent back");
    let (number, route) = w.got_theirs(&rhea, 1, &[("MUG", 2)]).await;
    let orders = w.screen(&rhea, "orders").await;
    assert!(button(&orders["root"], "What I sent back").is_some());
    let back = w.screen(&rhea, &format!("return/{number}")).await;
    let camera = &back["root"]["children"][2];
    assert_eq!(
        (&camera["type"], &camera["bind"]),
        (&json!("capture"), &json!("back.photo"))
    );
    let url = camera["url"].as_str().unwrap();
    let (s, v) = w.picture(&rhea, url, b"no picture").await;
    assert_eq!((s, v["fields"]["photos"].is_string()), (INVALID, true));
    let arjun = w.in_app("c-2", "Arjun", OTHER).await;
    assert_eq!(w.picture(&arjun, url, PIXEL).await.0, NOT_FOUND);
    let empty = w.h.upload(url, "a.png", PIXEL, None).await.0;
    assert_eq!(empty, StatusCode::UNAUTHORIZED);
    let (s, shot) = w.picture(&rhea, url, PIXEL).await;
    assert_eq!(s, OK, "{shot}");
    // One without a photo, one with it.
    w.press(&rhea, &back, "Send back 1: My money", json!({}))
        .await;
    let again = w.screen(&rhea, &format!("return/{number}")).await;
    let mut with = again.clone();
    with["state"]["back.photo"] = shot.clone();
    w.press(&rhea, &with, "Send back 1: My money", json!({}))
        .await;
    let all = w.h.records.all(ORG, "returns", &Map::new()).await.unwrap();
    assert_eq!(all.len(), 2);
    let kept = all
        .iter()
        .find(|r| r.values["photos"][0]["id"] == shot["id"]);
    let id = &kept.expect("the photo").id;
    let list = w.screen(&rhea, "returns").await;
    says(&list, &route);
    assert_eq!(
        w.app(&rhea, "me/screens/returns/0", None).await.0,
        NOT_FOUND
    );
    let theirs = w.screen(&arjun, "returns").await;
    says(&theirs, "Nothing sent back");
    // The shop says yes and a courier fetches it.
    let step = format!("/returns/{id}/status");
    w.done(&step, json!({ "status": "approved" })).await;
    let at = |what: &str| format!("/returns/{id}/parcel/{what}");
    let office = json!({ "name": "Rhea", "phone": PHONE, "line1": "1 High Street", "city": "Pune", "region": "MH", "postalCode": "411001", "country": "India" });
    let size = json!({ "parcel": { "weight": 500 }, "address": office });
    w.done(&at("rates"), size).await;
    w.answer(Ok(parcels::prices("INR"))).await;
    w.done(&at("book"), json!({})).await;
    w.answer(Ok(parcels::at_courier("booked", "BACK1"))).await;
    let order = w.screen(&rhea, &route).await;
    says(&order, "A courier fetches it");
    says(&order, "BACK1");
    let label = button(&order["root"], "Open the label").unwrap();
    assert_eq!(label["onClick"][0]["url"], "https://label.example/1.pdf");
    let number = kept.unwrap().values["number"].as_str().unwrap();
    w.news(number, "delivered", "BACK1").await;
    says(&w.screen(&rhea, &route).await, "Back at the shop\"");
    w.done(&step, json!({ "status": "received" })).await;
    let order = kept.unwrap().values["order"].as_str().unwrap();
    let paid = json!({ "method": "cash", "amount": 200 });
    w.done(&format!("/orders/{order}/payments"), paid).await;
    let body = json!({ "method": "cash" });
    w.managed(&format!("/returns/{id}/refund"), body).await;
    says(&w.screen(&rhea, &route).await, "Money back");
    w.h.drop().await;
}

#[tokio::test]
async fn the_invoice_is_a_file() {
    let w = open_shop().await;
    let mug = w.product("Mug (blue)", "MUG", "100", 9).await;
    let gst = json!({ "name": "GST", "rate": 5 });
    let gst = w.made("tax-rates", gst).await;
    let taxed = doc! { "$set": { "values.taxRate": gst, "values.taxCode": "HSN-6912" } };
    let products = w.h.records.coll("products");
    products
        .update_one(doc! { "_id": mug }, taxed)
        .await
        .unwrap();
    w.settings(json!({
        "legalName": "Acme Ltd", "address": "5 Main Road\nPune", "taxNumber": "T-1", "invoiceNote": "Thank you", "codFee": 5,
    }))
    .await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let mut body = checkout(&key(1), &[("MUG", 1)]);
    body["note"] = json!("Ring twice");
    body["billing"] =
        json!({ "name": "Rhea Ltd", "line1": "9 Side Street", "city": "Pune", "country": "India" });
    let (s, o) = w.app(&rhea, "orders", Some(body)).await;
    assert_eq!(s, OK, "{o}");
    let route = o["route"].as_str().unwrap();
    let order = w.screen(&rhea, route).await;
    let open = button(&order["root"], "Invoice").unwrap();
    let path = open["onClick"][0]["url"].as_str().unwrap();
    let ip = somebody();

    let (s, text) = w.file(&rhea, path).await;
    assert!(s == OK && text.starts_with("%PDF"), "{s}");
    // The PDF places every word by itself.
    for said in [
        "Acme", "GST", "Pune", "T-1", "Invoice", "Rhea", "Ring", "Paying", "Thank", "Side",
        "Deliver",
    ] {
        assert!(text.contains(&format!("({said}")), "no {said}: {text}");
    }
    let arjun = w.in_app("c-2", "Arjun", OTHER).await;
    assert_eq!(w.file(&arjun, path).await.0, NOT_FOUND);
    let from = [("x-real-ip", ip.as_str())];
    let nobody = w.h.call_with(Method::GET, path, None, None, &from).await;
    assert_eq!(nobody.0, StatusCode::UNAUTHORIZED);
    w.press(&rhea, &order, "Cancel the order", json!({})).await;
    assert_eq!(w.file(&rhea, path).await.0, CONFLICT);
    let gone = w.screen(&rhea, route).await;
    assert!(button(&gone["root"], "Invoice").is_none(), "{gone}");
    w.h.drop().await;
}

#[tokio::test]
async fn products_are_kept_for_later_and_come_back() {
    let w = open_shop().await;
    let mug = w.product("Mug", "MUG", "100", 0).await;
    w.product("Cup", "CUP", "50", 5).await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    says(&w.screen(&rhea, "saved").await, "Nothing saved");
    let home = w.screen(&rhea, "home").await;
    assert!(button(&home["root"], "Saved products").is_none());
    for slug in ["mug", "cup"] {
        let shown = w.screen(&rhea, &format!("product/{slug}")).await;
        w.press(&rhea, &shown, "Save for later", json!({})).await;
    }
    let home = w.screen(&rhea, "home").await;
    assert!(button(&home["root"], "Saved products").is_some());
    let saved = w.screen(&rhea, "saved").await.to_string();
    let at = |t: &str| saved.find(t).unwrap_or_else(|| panic!("no {t}: {saved}"));
    assert!(at("product/cup") < at("product/mug"), "the latest first");
    // The email when it is back.
    let shown = w.screen(&rhea, "product/mug").await;
    let label = "Tell me when it is back";
    let (s, v) = w.tried(&rhea, &shown, label, json!({})).await;
    assert_eq!((s, v["fields"]["email"].is_string()), (INVALID, true));
    let email = json!({ "alert.email": "rhea@example.com" });
    w.press(&rhea, &shown, label, email).await;
    let asked = &w.list("stock-alerts").await[0];
    assert_eq!(
        (&asked["email"], &asked["product"]),
        (&json!("rhea@example.com"), &json!(mug))
    );
    let cup = w.screen(&rhea, "product/cup").await;
    assert!(button(&cup["root"], label).is_none(), "{cup}");
    w.press(&rhea, &cup, "Saved. Remove it", json!({})).await;
    let saved = w.screen(&rhea, "saved").await.to_string();
    assert!(!saved.contains("product/cup"), "{saved}");
    w.settings(json!({ "stockAlertsOn": false })).await;
    let shown = w.screen(&rhea, "product/mug").await;
    assert!(button(&shown["root"], label).is_none(), "{shown}");
    let none = json!({ "save": { "product": "none" } });
    assert_eq!(w.app(&rhea, "me/cart", Some(none)).await.0, NOT_FOUND);
    let arjun = w.in_app("c-2", "Arjun", OTHER).await;
    says(&w.screen(&arjun, "saved").await, "Nothing saved");
    w.h.drop().await;
}

#[tokio::test]
async fn a_product_in_two_sizes_tells_what_there_is_to_know() {
    let w = open_shop().await;
    w.settings(json!({ "announcement": "New tees are in", "returnDays": 7 }))
        .await;
    let tee = json!({
        "values": { "name": "Tee", "status": "active", "shortDescription": "Soft cotton", "description": "Wash it cold.",
            "returnable": true, "video": "https://youtu.be/dQw4w9WgXcQ" },
        "options": [{ "name": "Size", "values": ["S", "M"] }],
        "variants": [{ "options": ["S"], "price": 499.5, "stock": 0 }, { "options": ["M"], "price": 550, "stock": 2 }],
    });
    let id = w.done("/products", tee).await["record"]["id"].clone();
    let liked = doc! { "$set": { "values.reviewCount": 3, "values.rating": 4.5 } };
    let all = w.h.records.coll("products");
    all.update_one(doc! { "_id": id.as_str().unwrap() }, liked)
        .await
        .unwrap();
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    says(&w.screen(&rhea, "home").await, "New tees are in");
    let shown = w.screen(&rhea, "product/tee").await;
    for said in [
        "Soft cotton",
        "Wash it cold.",
        "4.5 of 5 stars · 3 reviews",
        " · sold out",
        " · 2 left",
        "Watch the video",
        "https://youtu.be/dQw4w9WgXcQ",
        "Can be sent back within 7 days.",
        "Tell me when it is back",
    ] {
        says(&shown, said);
    }
    // The size that is there is chosen already.
    w.press(&rhea, &shown, "Add to cart", json!({})).await;
    says(&w.screen(&rhea, "cart").await, "1 × ");
    for (sort, first) in [("price", "Cup"), ("price-desc", "Tee")] {
        if sort == "price" {
            w.product("Cup", "CUP", "50", 5).await;
        }
        let url = format!("me/products?sort={sort}&pageSize=25");
        let (_, found) = w.app(&rhea, &url, None).await;
        assert_eq!(found["items"][0]["title"], first, "{sort}");
    }
    w.h.drop().await;
}
