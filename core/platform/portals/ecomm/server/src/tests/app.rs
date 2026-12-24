//! The shop's phone app: who signed in at the Customers portal, the screens they get and the buttons on them.

use super::accounts::shop_with_accounts;
use super::store::{checkout, key, open_shop, somebody};
use super::*;
use crate::util::day_in;
use portal_engine::customer;
use portal_engine::events::Envelope;

pub(super) const PHONE: &str = "+919800000702";

impl World {
    /// The key of somebody who signed in to the app, as the Customers portal tells it.
    pub(super) async fn in_app(&self, id: &str, name: &str, phone: &str) -> String {
        let key = customer::new_key();
        let v = json!({ "customer": id, "name": name, "phone": phone, "app": "shop", "status": "active",
            "until": format!("{}T00:00:00Z", day_in(30)), "keyHash": customer::fingerprint(&key) });
        let data = json!({ "id": key[..8], "title": "", "values": v, "changed": [] });
        let kind = "customers.sign-ins.created";
        self.h
            .send(Envelope::new(kind, "customers", ORG, "system", 1, data))
            .await;
        key
    }

    pub(super) async fn app(
        &self,
        key: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/public/shop/{ORG}/{path}");
        let ip = somebody();
        let headers = [("x-real-ip", ip.as_str()), (customer::HEADER, key)];
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        self.h.call_with(method, &path, body, None, &headers).await
    }

    pub(super) async fn screen(&self, key: &str, route: &str) -> Value {
        let (s, v) = self.app(key, &format!("me/screens/{route}"), None).await;
        assert_eq!(s, OK, "{route}: {v}");
        v
    }

    /// Presses the button whose label starts with `label`, as the app does: the signals of the form are filled in from
    /// the screen's state and `typed`. The answer.
    pub(super) async fn press(
        &self,
        key: &str,
        screen: &Value,
        label: &str,
        typed: Value,
    ) -> Value {
        let (s, v) = self.tried(key, screen, label, typed).await;
        assert_eq!(s, OK, "{label}: {v}");
        v
    }

    pub(super) async fn tried(
        &self,
        key: &str,
        screen: &Value,
        label: &str,
        typed: Value,
    ) -> (StatusCode, Value) {
        let button =
            button(&screen["root"], label).unwrap_or_else(|| panic!("no {label}: {screen}"));
        let mut action = &button["onClick"][0];
        if action["type"] == "confirm" {
            action = &action["then"][0];
        }
        assert_eq!(action["type"], "request", "{action}");
        let mut state = screen["state"].clone();
        for (k, v) in typed.as_object().unwrap() {
            assert!(!state[k].is_null(), "no field {k}");
            state[k] = v.clone();
        }
        let url = action["url"].as_str().unwrap();
        let path = url.strip_prefix("/api/public/shop/acme/").unwrap();
        self.app(key, path, Some(filled(&action["body"], &state)))
            .await
    }
}

/// A body with the signals it names.
fn filled(body: &Value, state: &Value) -> Value {
    match body {
        Value::String(t) => match t.strip_prefix("$signal:") {
            Some(name) => state[name].clone(),
            None => body.clone(),
        },
        Value::Array(a) => a.iter().map(|x| filled(x, state)).collect(),
        Value::Object(o) => {
            let o = o.iter().map(|(k, v)| (k.clone(), filled(v, state)));
            Value::Object(o.collect())
        }
        _ => body.clone(),
    }
}

pub(super) fn button<'a>(node: &'a Value, label: &str) -> Option<&'a Value> {
    if node["label"].as_str().is_some_and(|l| l.starts_with(label)) && node["onClick"].is_array() {
        return Some(node);
    }
    let children = node["children"].as_array()?;
    children.iter().find_map(|c| button(c, label))
}

/// The address form as it is typed in.
pub(super) fn home_address() -> Value {
    json!({ "address.line1": "1 High Street", "address.city": "Pune", "address.country": "India", "address.postalCode": "411001" })
}

#[tokio::test]
async fn the_app_shows_the_shop_and_takes_an_order() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 5).await;
    w.made(
        "categories",
        json!({ "name": "Kitchen", "slug": "kitchen" }),
    )
    .await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let home = w.screen(&rhea, "home").await;
    for said in ["Hello Rhea", "Mug", "Kitchen"] {
        assert!(home.to_string().contains(said), "{said}: {home}");
    }
    w.press(&rhea, &home, "Add", json!({})).await;
    // The list, its search and its category.
    let list = w.screen(&rhea, "products/kitchen").await;
    assert_eq!(list["title"], "Kitchen");
    let found = w.app(&rhea, "me/products?q=mu&page=1&pageSize=25", None);
    let (_, found) = found.await;
    assert_eq!(
        (&found["total"], &found["items"][0]["title"]),
        (&json!(1), &json!("Mug"))
    );
    let (_, none) = w
        .app(&rhea, "me/products?category=kitchen&pageSize=25", None)
        .await;
    assert_eq!(none["total"], 0);
    let open = found["items"][0]["onClick"][0]["route"].as_str().unwrap();
    let with = doc! { "$set": { "values.images": [{ "id": "p1" }, { "id": "p2" }] } };
    let mugs = w.h.records.coll("products");
    mugs.update_one(doc! { "values.name": "Mug" }, with)
        .await
        .unwrap();
    let product = w.screen(&rhea, open).await;
    let photo = |n: usize| format!("/api/public/shop/{ORG}/images/p{n}");
    let (_, found) = w.app(&rhea, "me/products?q=mug&pageSize=25", None).await;
    assert_eq!(found["items"][0]["image"], json!(photo(1)));
    let (home, shown) = (
        w.screen(&rhea, "home").await.to_string(),
        product.to_string(),
    );
    assert!(
        home.contains(&photo(1)) && !home.contains(&photo(2)),
        "{home}"
    );
    assert!(shown.contains(&photo(1)) && shown.contains(&photo(2)));
    w.press(&rhea, &product, "Add to cart", json!({})).await;
    let cart = w.screen(&rhea, "cart").await;
    assert!(cart.to_string().contains("2 × "), "{cart}");
    w.press(&rhea, &cart, "One more", json!({})).await;
    let cart = w.screen(&rhea, "cart").await;
    w.press(&rhea, &cart, "One less", json!({})).await;
    // The first checkout asks for the address.
    let ask = w.screen(&rhea, "checkout").await;
    assert_eq!(ask["state"]["address.name"], "Rhea");
    let (s, v) = w.tried(&rhea, &ask, "Keep the address", json!({})).await;
    assert_eq!(s, INVALID);
    assert!(v["fields"]["address.line1"].is_string(), "{v}");
    w.press(&rhea, &ask, "Keep the address", home_address())
        .await;
    let pay = w.screen(&rhea, "checkout").await;
    let typed = json!({ "order.email": "rhea@example.com", "order.note": "Ring twice" });
    let placed = w.press(&rhea, &pay, "Pay on delivery", typed.clone()).await;
    assert_eq!(placed["total"], 200);
    // Pressed twice it is the same order.
    let again = w.press(&rhea, &pay, "Pay on delivery", typed).await;
    assert_eq!(again["number"], placed["number"]);
    let kept = &w.list("orders").await[0];
    assert_eq!(
        (&kept["phone"], &kept["email"]),
        (&json!(PHONE), &json!("rhea@example.com"))
    );
    assert_eq!(kept["customerName"], "Rhea");
    let cart = w.screen(&rhea, "cart").await;
    assert!(cart.to_string().contains("Your cart is empty"), "{cart}");
    let route = placed["route"].as_str().unwrap();
    let orders = w.screen(&rhea, "orders").await;
    assert!(orders.to_string().contains(route), "{orders}");
    assert!(w.screen(&rhea, "home").await.to_string().contains(route));
    let order = w.screen(&rhea, route).await;
    assert!(order.to_string().contains("1 High Street"), "{order}");
    w.press(&rhea, &order, "Cancel the order", json!({})).await;
    assert_eq!(w.list("orders").await[0]["status"], "cancelled");
    w.screen(&rhea, route).await;
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_sees_what_is_not_theirs() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 5).await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let (s, o) = w
        .app(&rhea, "orders", Some(checkout(&key(1), &[("MUG", 1)])))
        .await;
    assert_eq!(s, OK, "{o}");
    let route = o["route"].as_str().unwrap();
    let arjun = w.in_app("c-2", "Arjun", "+919800000799").await;
    let number = o["number"].as_str().unwrap();
    for path in [
        format!("me/screens/{route}"),
        format!("me/screens/return/{number}"),
        "me/screens/profile".to_owned(),
        "me/screens/nothing".to_owned(),
        "me/screens/home/more".to_owned(),
        "me/screens/orders/0".to_owned(),
        "me/screens/product/none".to_owned(),
        "me/screens/products/none".to_owned(),
    ] {
        assert_eq!(w.app(&arjun, &path, None).await.0, NOT_FOUND, "{path}");
    }
    let empty = w.screen(&arjun, "orders").await;
    assert!(empty.to_string().contains("No orders here"), "{empty}");
    let proof = json!({ "proof": { "order": number } });
    let (s, _) = w.app(&arjun, "orders/cancel", Some(proof)).await;
    assert_eq!(s, NOT_FOUND);
    // Without a sign-in, with a wrong key, in a closed shop.
    let stranger = StatusCode::UNAUTHORIZED;
    assert_eq!(w.visit("/me/screens/home").await.0, stranger);
    let wrong = customer::new_key();
    assert_eq!(w.app(&wrong, "me/screens/home", None).await.0, stranger);
    let (s, _) = w.app(&wrong, "me/cart", Some(json!({ "empty": {} }))).await;
    assert_eq!(s, stranger);
    let (s, _) = w.app(&rhea, "me/cart", Some(json!({ "all": {} }))).await;
    assert_eq!(s, BAD);
    w.settings(json!({ "pageOn": false })).await;
    let (s, _) = w.app(&rhea, "me/screens/home", None).await;
    assert_eq!(s, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_app_opens_the_customer_the_shop_knows() {
    let w = shop_with_accounts().await;
    let team = json!({ "name": "Rhea S", "phone": PHONE, "email": "rhea@example.com" });
    w.done("/customers", json!({ "values": team })).await;
    // A shopper who typed in a number that is not theirs keeps their account to themselves.
    let (cookie, _) = w.signed("mallory@example.com", json!({})).await;
    let profile = json!({ "name": "Mallory", "phone": "+919800000799" });
    w.shopper(&cookie, "/account/profile", Some(profile)).await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let (_, me) = w.app(&rhea, "account", None).await;
    assert_eq!(me["account"]["name"], "Rhea S");
    let arjun = w.in_app("c-2", "Arjun", "+919800000799").await;
    let (_, me) = w.app(&arjun, "account", None).await;
    assert_eq!(me["account"]["name"], "Arjun");
    assert_eq!(w.list("customers").await.len(), 3);
    // Signed in on another phone it is the same customer.
    let tablet = w.in_app("c-1", "Rhea", PHONE).await;
    let step = json!({ "add": { "variant": "MUG" } });
    let (s, _) = w.app(&tablet, "me/cart", Some(step)).await;
    assert_eq!(s, OK);
    assert_eq!(w.list("customers").await.len(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn codes_credit_and_the_door() {
    let w = shop_with_accounts().await;
    w.settings(json!({ "creditOn": true, "codCode": "whatsapp", "phoneCountry": "+91" }))
        .await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let home = w.screen(&rhea, "home").await;
    w.press(&rhea, &home, "Add", json!({})).await;
    let cart = w.screen(&rhea, "cart").await;
    w.press(&rhea, &cart, "Use the code", json!({ "cart.code": "NOPE" }))
        .await;
    let cart = w.screen(&rhea, "cart").await;
    let field = cart.to_string().contains("Discount code");
    assert!(field, "a code that does not count is not used: {cart}");
    let ask = w.screen(&rhea, "addresses").await;
    w.press(&rhea, &ask, "Keep the address", home_address())
        .await;
    let mut other = home_address();
    other["address.line1"] = json!("2 Low Street");
    let ask = w.screen(&rhea, "addresses").await;
    w.press(&rhea, &ask, "Keep the address", other).await;
    let book = w.screen(&rhea, "addresses").await;
    w.press(&rhea, &book, "Use this one", json!({})).await;
    let all = w.h.records.all(ORG, "customers", &Map::new()).await;
    let id = all.unwrap()[0].id.clone();
    w.credit(&id, "30").await;
    let pay = w.screen(&rhea, "checkout").await;
    assert!(pay.to_string().contains("1 High Street"), "{pay}");
    for label in [
        "Pay on delivery, after",
        "Pay afterwards",
        "Pay on delivery ·",
    ] {
        assert!(button(&pay["root"], label).is_some(), "{label}: {pay}");
    }
    // The number was proven at the sign-in: no code at the door.
    let o = w
        .press(&rhea, &pay, "Pay on delivery, after", json!({}))
        .await;
    assert_eq!((&o["total"], &o["due"]), (&json!(100), &json!(70)));
    let all = w.h.records.all(ORG, "orders", &Map::new()).await.unwrap();
    let path = format!("/orders/{}/status", all[0].id);
    w.done(&path, json!({ "status": "delivered" })).await;
    let order = w.screen(&rhea, o["route"].as_str().unwrap()).await;
    let back = button(&order["root"], "Send something back").unwrap();
    let route = back["onClick"][0]["route"].as_str().unwrap();
    let back = w.screen(&rhea, route).await;
    w.press(&rhea, &back, "Send back 1: Store credit", json!({}))
        .await;
    assert_eq!(w.list("returns").await.len(), 1);
    let again = w.screen(&rhea, route).await;
    assert!(again.to_string().contains("Nothing to send back"));
    w.h.drop().await;
}

#[tokio::test]
async fn an_order_is_paid_online_in_the_app() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 5).await;
    w.settings(json!({ "onlineOn": true, "codOn": false }))
        .await;
    let rhea = w.in_app("c-1", "Rhea", PHONE).await;
    let home = w.screen(&rhea, "home").await;
    w.press(&rhea, &home, "Add", json!({})).await;
    let ask = w.screen(&rhea, "checkout").await;
    w.press(&rhea, &ask, "Keep the address", home_address())
        .await;
    let pay = w.screen(&rhea, "checkout").await;
    let o = w.press(&rhea, &pay, "Pay online", json!({})).await;
    assert_eq!(o["pay"], true);
    let route = o["route"].as_str().unwrap();
    let waits = w.screen(&rhea, route).await;
    assert!(button(&waits["root"], "Look again").is_some(), "{waits}");
    let asked = w.h.told("ecomm.payment-requests.created").await;
    let request = asked[0]["requestId"].as_str().unwrap().to_owned();
    let hears = async |kind: &str, values: Value| {
        let source = format!("ecomm.payment-requests:{request}");
        let data =
            json!({ "id": "n1", "title": "", "values": values, "changed": [], "source": source });
        let kind = format!("integrations.{kind}.updated");
        w.h.send(Envelope::new(&kind, "integrations", ORG, "system", 1, data))
            .await;
    };
    let page = json!({ "status": "open", "url": "https://pay.example/p1", "provider": "razorpay" });
    hears("checkouts", page).await;
    let open = w.screen(&rhea, route).await;
    let go = button(&open["root"], "Pay ").unwrap();
    assert_eq!(go["onClick"][0]["url"], "https://pay.example/p1");
    w.press(&rhea, &open, "I have paid", json!({})).await;
    let captured = json!({ "status": "captured", "providerPaymentId": "p1", "amount": 10_000, "currency": "inr", "method": "upi", "provider": "razorpay" });
    hears("payments", captured).await;
    let paid = w.screen(&rhea, route).await;
    assert!(button(&paid["root"], "Pay ").is_none(), "{paid}");
    assert_eq!(w.list("orders").await[0]["status"], "paid");
    w.h.drop().await;
}
