//! The shop page: everything people do there without signing in.

use super::*;
use futures::TryStreamExt;
use portal_engine::events::Envelope;
use std::sync::atomic::{AtomicUsize, Ordering};

const KEY: &str = "0123456789abcdef0123456789abcdef";
/// The smallest PNG picture.
const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// Every form comes from another address, so that only the test about limits meets them.
pub(super) fn somebody() -> String {
    static N: AtomicUsize = AtomicUsize::new(1);
    let n = N.fetch_add(1, Ordering::Relaxed);
    format!("10.1.{}.{}", n / 250, n % 250)
}

impl World {
    pub(super) async fn visit(&self, path: &str) -> (StatusCode, Value) {
        let path = format!("/api/public/shop/{ORG}{path}");
        let ip = somebody();
        self.h
            .call_with(Method::GET, &path, None, None, &[("x-real-ip", &ip)])
            .await
    }
    pub(super) async fn seen(&self, path: &str) -> Value {
        let (s, v) = self.visit(path).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }
    pub(super) async fn form(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/public/shop/{ORG}{path}");
        let ip = somebody();
        self.h
            .call_with(Method::POST, &path, Some(body), None, &[("x-real-ip", &ip)])
            .await
    }
    pub(super) async fn sent(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.form(path, body).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }
    /// Asks the first page of a list; the names found, joined.
    async fn found(&self, query: &str) -> String {
        let v = self.seen(&format!("/products?{query}")).await;
        let names = v["items"].as_array().unwrap().iter();
        let names: Vec<&str> = names.map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(v["total"], names.len(), "{query}");
        names.join(",")
    }
}

/// A shop anyone can visit.
pub(super) async fn open_shop() -> World {
    let w = shop().await;
    w.settings(json!({ "pageOn": true })).await;
    w
}

/// What the checkout sends for Asha.
pub(super) fn checkout(key: &str, lines: &[(&str, i64)]) -> Value {
    let lines: Vec<Value> = lines
        .iter()
        .map(|(v, n)| json!({ "variant": v, "quantity": n }))
        .collect();
    json!({
        "key": key, "lines": lines, "name": "Asha Rao", "email": "Asha@Example.com", "phone": "+91 98765 43210",
        "delivery": { "line1": "1 High Street", "city": "Pune", "country": "India", "postalCode": "411001" },
        "pay": "delivery",
    })
}

pub(super) fn key(n: usize) -> String {
    format!("{n:0>40}")
}

#[tokio::test]
async fn the_shop_opens_and_closes() {
    let w = shop().await;
    for path in [
        "",
        "/home",
        "/products",
        "/suggest?q=mug",
        "/logo",
        "/products/mug",
    ] {
        assert_eq!(w.visit(path).await.0, NOT_FOUND, "{path}");
    }
    let order = checkout(KEY, &[("MUG", 1)]);
    for path in ["/orders", "/cart", "/orders/find", "/alerts", "/delivery"] {
        assert_eq!(w.form(path, order.clone()).await.0, NOT_FOUND, "{path}");
    }
    w.settings(json!({
        "pageOn": true, "tagline": "Made by hand", "whatsapp": "+91 98765 43210", "codOn": false, "payLaterOn": true,
        "payNote": "Account 12-34", "socialLinks": ["https://social.example/acme"], "teamEmail": "team@acme.com",
    }))
    .await;
    let men = w
        .made("categories", json!({ "name": "Men", "showInMenu": true }))
        .await;
    w.made("categories", json!({ "name": "Tees", "parent": men }))
        .await;
    w.made("categories", json!({ "name": "Old", "active": false }))
        .await;
    w.made("brands", json!({ "name": "Indigo" })).await;
    w.made(
        "pages",
        json!({ "title": "About us", "content": "Since 1990", "showInFooter": true }),
    )
    .await;
    let soon = json!({ "values": { "name": "Soon", "kind": "rules", "from": "2999-01-01" } });
    w.done("/collections", soon).await;
    let now = json!({ "values": { "name": "Now", "kind": "rules", "until": "2999-01-01" } });
    w.done("/collections", now).await;
    let f = w.seen("").await;
    assert_eq!(
        (&f["name"], &f["tagline"], &f["logo"]),
        (
            &json!("Acme"),
            &json!("Made by hand"),
            &json!("/api/public/shop/acme/logo")
        )
    );
    assert_eq!(f["categories"].as_array().unwrap().len(), 2);
    assert_eq!(f["collections"][0]["name"], "Now");
    assert_eq!(f["collections"].as_array().unwrap().len(), 1);
    assert_eq!(f["brands"][0]["slug"], "indigo");
    assert_eq!(
        f["pages"],
        json!([{ "slug": "about-us", "title": "About us", "footer": true }])
    );
    assert_eq!(
        (&f["codOn"], &f["payNote"]),
        (&json!(false), &json!("Account 12-34"))
    );
    assert!(
        !f.to_string().contains("team@acme.com"),
        "only for the team"
    );
    assert_eq!(w.seen("/pages/about-us").await["content"], "Since 1990");
    assert_eq!(w.visit("/pages/none").await.0, NOT_FOUND);
    assert_eq!(w.visit("/logo").await.0, OK);
    // Not for the others, and not for an organization that was stopped.
    let (s, _) = w.h.get("/api/public/shop/other").await;
    assert_eq!(s, NOT_FOUND);
    let mut stopped = org_event(ORG, 9, "Acme");
    stopped.data["status"] = json!("suspended");
    w.h.send(stopped).await;
    assert_eq!(w.visit("").await.0, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn pictures_are_shown_only_where_they_are_used() {
    let w = open_shop().await;
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
    let path = format!("/api/o/{ORG}/files");
    let (_, f) = w.h.upload(&path, "tee.png", png, Some(&w.owner)).await;
    let file = f["id"]
        .as_str()
        .or(f["file"]["id"].as_str())
        .unwrap()
        .to_owned();
    let image = format!("/images/{file}");
    assert_eq!(w.visit(&image).await.0, NOT_FOUND, "nobody uses it");
    assert_eq!(w.visit("/images/no-id").await.0, NOT_FOUND);
    let p = w
        .done("/products", json!({ "values": { "name": "Tee", "images": [file] }, "variants": [{ "sku": "TEE", "price": 1 }] }))
        .await;
    assert_eq!(w.visit(&image).await.0, NOT_FOUND, "still a draft");
    w.done(
        "/products/status",
        json!({ "ids": [id_of(&p)], "status": "active" }),
    )
    .await;
    let full = format!("/api/public/shop/{ORG}{image}");
    let res =
        w.h.raw(Method::GET, &full, axum::body::Body::empty(), None, None)
            .await;
    assert_eq!(res.status(), OK);
    assert_eq!(res.headers()["content-type"], "image/png");
    assert!(
        res.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    let of_other = format!("/api/public/shop/other{image}");
    w.h.call(
        Method::PUT,
        "/api/o/other/shop/settings",
        Some(json!({ "pageOn": true })),
        Some(&w.other),
    )
    .await;
    assert_eq!(w.h.get("/api/public/shop/other").await.0, OK);
    assert_eq!(w.h.get(&of_other).await.0, NOT_FOUND);
    let v = w.seen("/products/tee").await;
    assert_eq!(v["images"], json!([file]));
    assert_eq!(
        w.seen("/home").await["rows"][0]["products"][0]["image"],
        json!(file)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn lists_search_and_narrow() {
    let w = open_shop().await;
    let men = w.made("categories", json!({ "name": "Men" })).await;
    let tees = w
        .made("categories", json!({ "name": "Tees", "parent": men }))
        .await;
    let indigo = w.made("brands", json!({ "name": "Indigo" })).await;
    let plain = w.made("brands", json!({ "name": "Plain" })).await;
    let cloth = w
        .made(
            "filters",
            json!({ "name": "Cloth", "choices": ["Cotton", "Linen", "Silk"] }),
        )
        .await;
    let add = async |name: &str,
                     values: Value,
                     price: i64,
                     was: Option<i64>,
                     stock: i64,
                     of: Value| {
        let mut all = json!({ "name": name, "status": "active" });
        for (k, v) in values.as_object().unwrap() {
            all[k] = v.clone();
        }
        let body = json!({ "values": all, "variants": [{ "sku": format!("S-{name}"), "price": price, "compareAtPrice": was, "stock": stock }], "facets": of });
        id_of(&w.done("/products", body).await)
    };
    let has = |values: Value| json!([{ "filter": cloth, "values": values }]);
    let a = add(
        "Ant",
        json!({ "category": tees, "brand": indigo, "tags": ["summer"], "productType": "women" }),
        30,
        Some(60),
        5,
        has(json!(["Cotton"])),
    )
    .await;
    let b = add(
        "Bee",
        json!({ "category": men, "brand": plain, "shortDescription": "Summer (light)" }),
        20,
        None,
        0,
        has(json!(["Linen", "Cotton"])),
    )
    .await;
    add(
        "Cat",
        json!({ "featured": true }),
        10,
        Some(11),
        3,
        json!([]),
    )
    .await;
    let hidden = add(
        "Dog",
        json!({ "status": "draft", "category": men }),
        10,
        None,
        3,
        json!([]),
    )
    .await;
    let hand =
        json!({ "values": { "name": "Picks", "showOnHome": true }, "products": [hidden, b, a] });
    w.done("/collections", hand).await;
    for (query, names) in [
        ("", "Cat,Bee,Ant"),
        ("sort=price", "Cat,Bee,Ant"),
        ("sort=price-desc", "Ant,Bee,Cat"),
        ("sort=new", "Cat,Bee,Ant"),
        ("category=men&sort=price", "Bee,Ant"),
        ("category=tees", "Ant"),
        ("collection=picks", "Bee,Ant"),
        ("collection=picks&sort=price-desc", "Ant,Bee"),
        ("brand=indigo,plain&sort=price", "Bee,Ant"),
        ("brand=indigo", "Ant"),
        ("brand=nobody", ""),
        ("type=women", "Ant"),
        ("min=15&max=25", "Bee"),
        ("stock=1&sort=price", "Cat,Ant"),
        ("sale=1&sort=price", "Cat,Ant"),
        ("sale=50", "Ant"),
        ("rating=4", ""),
        ("q=summer&sort=price", "Bee,Ant"),
        ("q=summer%20ant", "Ant"),
        ("q=s-cat", "Cat"),
        ("slugs=ant,cat,dog&sort=price", "Cat,Ant"),
        ("q=(light)", "Bee"),
        ("q=.*", ""),
        ("facets=[[%22cloth%22,%22Linen%22]]", "Bee"),
        (
            "facets=[[%22cloth%22,%22Linen%22],[%22cloth%22,%22Cotton%22]]&sort=price",
            "Bee,Ant",
        ),
        ("facets=nonsense", "Cat,Bee,Ant"),
    ] {
        assert_eq!(w.found(query).await, names, "{query}");
    }
    for query in ["category=none", "collection=none", "collection=dog"] {
        let (s, _) = w.visit(&format!("/products?{query}")).await;
        assert_eq!(s, NOT_FOUND, "{query}");
    }
    // A choice does not count itself away; the others are counted within it.
    let v = w.seen("/products?brand=indigo").await;
    assert_eq!(v["brands"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(
        v["filters"],
        json!([{ "slug": "cloth", "name": "Cloth", "values": [{ "value": "Cotton", "label": "Cotton", "count": 1 }] }])
    );
    assert_eq!(v["price"], json!({ "min": 30.0, "max": 30.0 }));
    assert_eq!(v["types"][0]["value"], "women");
    let v = w.seen("/products?category=men&page=9").await;
    assert_eq!(
        (&v["about"]["name"], &v["pages"], &v["items"]),
        (&json!("Men"), &json!(1), &json!([]))
    );
    assert_eq!(v["categories"][&tees], 1);

    let v = w.seen("/suggest?q=indi").await;
    assert_eq!(
        v["groups"],
        json!([{ "kind": "brand", "slug": "indigo", "name": "Indigo" }])
    );
    assert_eq!(w.seen("/suggest?q=ant").await["products"][0]["slug"], "ant");
    assert_eq!(w.seen("/suggest?q=a").await["products"], json!([]));

    let rows = w.seen("/home").await;
    let titles: Vec<&str> = rows["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Picks", "Featured", "New", "Reduced"]);
    assert_eq!(rows["rows"][0]["products"][0]["name"], "Bee");
    assert_eq!(rows["rows"][0]["products"][0]["soldOut"], json!(true));

    let v = w.seen("/products/ant").await;
    assert_eq!(
        v["path"],
        json!([{ "slug": "men", "name": "Men" }, { "slug": "tees", "name": "Tees" }])
    );
    assert_eq!(
        (&v["brand"]["name"], &v["facts"][0]["value"]),
        (&json!("Indigo"), &json!("Cotton"))
    );
    assert_eq!(
        (&v["variants"][0]["soldOut"], &v["variants"][0]["left"]),
        (&json!(false), &json!(5))
    );
    assert!(v["variants"][0].get("stock").is_none() && !v.to_string().contains("cost"));
    assert_eq!(w.visit("/products/dog").await.0, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_cart_says_what_is_wrong() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 3).await;
    w.product("Cup", "CUP", "10", 0).await;
    let off = w.product("Old", "OLD", "10", 5).await;
    w.done(
        "/products/status",
        json!({ "ids": [off], "status": "archived" }),
    )
    .await;
    let cart = |lines: Value| json!({ "lines": lines });
    let one = |v: &str, n: i64| json!({ "variant": v, "quantity": n });
    let v = w
        .sent(
            "/cart",
            cart(json!([
                one("MUG", 4),
                one("CUP", 1),
                one("OLD", 1),
                one("none", 1),
                one("MUG", 0)
            ])),
        )
        .await;
    let problems: Vec<&str> = v["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["problem"].as_str().unwrap())
        .collect();
    assert_eq!(
        problems,
        [
            "Only 3 can be ordered.",
            "Sold out.",
            "No longer in the shop.",
            "No longer in the shop.",
            "Choose how many."
        ]
    );
    assert_eq!(v["problem"], "Some products cannot be ordered as they are.");
    assert_eq!(v["total"], 0);
    assert_eq!(w.form("/cart", json!({ "lines": "x" })).await.0, BAD);
    let many: Vec<Value> = (0..101).map(|_| one("MUG", 1)).collect();
    assert_eq!(w.form("/cart", cart(json!(many))).await.0, BAD);
    let empty = w.sent("/cart", cart(json!([]))).await;
    assert_eq!(
        (&empty["total"], &empty["problem"]),
        (&json!(0), &Value::Null)
    );

    w.coupon(json!({ "minOrder": 150 })).await;
    w.settings(json!({ "minOrder": 50, "codMin": 150, "codBlocked": ["4110"], "codFee": 5 }))
        .await;
    let v = w.sent("/cart", cart(json!([one("MUG", 1)]))).await;
    assert_eq!((&v["total"], &v["cod"]["ok"]), (&json!(100), &json!(false)));
    assert!(v["cod"]["why"].as_str().unwrap().contains("from"), "{v}");
    let mut with = cart(json!([one("MUG", 1)]));
    with["coupon"] = json!("ten");
    let v = w.sent("/cart", with.clone()).await;
    assert!(v["couponProblem"].is_string() && v["total"] == 100, "{v}");
    with["lines"] = json!([one("MUG", 2)]);
    with["pay"] = json!("delivery");
    let v = w.sent("/cart", with.clone()).await;
    assert_eq!(
        (&v["discount"], &v["fee"], &v["total"]),
        (&json!(20), &json!(5), &json!(185))
    );
    // Rates: the cheapest that fits is chosen, and a place without one is said.
    w.made("shipping-rates", json!({ "name": "Standard", "amount": 40, "countries": ["India"], "active": true, "position": 1 })).await;
    w.made("shipping-rates", json!({ "name": "Express", "amount": 90, "countries": ["India"], "active": true, "position": 2 })).await;
    with["delivery"] = json!({ "country": "India", "postalCode": "41 1001" });
    let v = w.sent("/cart", with.clone()).await;
    assert_eq!(
        (&v["shipping"], &v["shippingName"], &v["delivers"]),
        (&json!(40), &json!("Standard"), &json!(true))
    );
    assert_eq!(v["shippingRates"].as_array().unwrap().len(), 2);
    assert!(v["cod"]["why"].as_str().unwrap().contains("postal code"));
    with["shippingRate"] = v["shippingRates"][1]["id"].clone();
    assert_eq!(w.sent("/cart", with.clone()).await["shipping"], 90);
    with["shippingRate"] = json!("gone");
    assert_eq!(w.sent("/cart", with.clone()).await["shipping"], 40);
    with["delivery"] = json!({ "country": "Japan" });
    let v = w.sent("/cart", with.clone()).await;
    assert_eq!(
        (&v["delivers"], &v["problem"]),
        (
            &json!(false),
            &json!("The shop does not deliver to this address.")
        )
    );

    let place = |country: &str, postal: &str| json!({ "country": country, "postalCode": postal, "variant": "MUG" });
    w.settings(json!({ "codMin": 0 })).await;
    let v = w.sent("/delivery", place("India", "560001")).await;
    assert_eq!((&v["delivers"], &v["cod"]), (&json!(true), &json!(true)));
    assert_eq!(v["rates"][0]["name"], "Standard");
    assert_eq!(
        w.sent("/delivery", place("India", "411001")).await["cod"],
        json!(false)
    );
    assert_eq!(
        w.sent("/delivery", place("Japan", "1")).await["delivers"],
        json!(false)
    );
    assert_eq!(w.form("/delivery", place("India", " ")).await.0, INVALID);

    w.settings(json!({ "minOrder": 500 })).await;
    let v = w.sent("/cart", cart(json!([one("MUG", 1)]))).await;
    assert!(
        v["problem"]
            .as_str()
            .unwrap()
            .starts_with("Orders start at"),
        "{v}"
    );
    w.settings(json!({ "open": false })).await;
    let v = w.sent("/cart", cart(json!([one("MUG", 1)]))).await;
    assert_eq!(v["problem"], "The shop takes no orders at the moment.");
    w.h.drop().await;
}

#[tokio::test]
async fn shoppers_order_once_and_at_the_right_price() {
    let w = open_shop().await;
    w.settings(json!({ "customerEmails": true, "teamEmail": "team@acme.com", "codFee": 5 }))
        .await;
    let mug = w.product("Mug", "MUG", "100", 3).await;
    let good = checkout(KEY, &[("MUG", 1)]);
    let with = |change: Value| {
        let mut b = good.clone();
        for (k, v) in change.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    for (body, status, field) in [
        (with(json!({ "key": "short" })), BAD, ""),
        (with(json!({ "extra": 1 })), BAD, ""),
        (with(json!({ "name": " " })), INVALID, "name"),
        (with(json!({ "email": "asha" })), INVALID, "email"),
        (with(json!({ "phone": "" })), INVALID, "phone"),
        (with(json!({ "delivery": {} })), INVALID, "delivery.city"),
        (with(json!({ "pay": "open" })), INVALID, "pay"),
        (with(json!({ "pay": "later" })), INVALID, "pay"),
        (with(json!({ "coupon": "none" })), INVALID, "coupon"),
        (
            with(json!({ "shippingRate": "gone" })),
            INVALID,
            "shippingRate",
        ),
        (with(json!({ "total": 100 })), CONFLICT, ""),
        (with(json!({ "lines": [] })), CONFLICT, ""),
        (
            with(json!({ "lines": [{ "variant": "MUG", "quantity": 4 }] })),
            CONFLICT,
            "",
        ),
    ] {
        let (s, v) = w.form("/orders", body.clone()).await;
        // An empty cart may be refused by the cart or by the order.
        let empty = body["lines"] == json!([]) && s == INVALID;
        assert!(s == status || empty, "{s} {v} for {body}");
        assert!(
            field.is_empty() || v["fields"][field].is_string(),
            "{field}: {v}"
        );
    }
    let robot = w
        .sent(
            "/orders",
            with(json!({ "website": "https://spam.example" })),
        )
        .await;
    assert_eq!(robot["number"], "");
    assert!(w.list("orders").await.is_empty());
    // Two clicks at once are one order.
    let body = with(json!({ "total": 105, "note": "Ring twice" }));
    let (x, y) = tokio::join!(
        w.sent("/orders", body.clone()),
        w.sent("/orders", body.clone())
    );
    assert_eq!(x["number"], y["number"]);
    assert_eq!(w.sent("/orders", body).await["number"], x["number"]);
    let orders = w.list("orders").await;
    assert_eq!(orders.len(), 1);
    let o = &orders[0];
    assert_eq!(
        (&o["channel"], &o["total"], &o["payOnDelivery"]),
        (&json!("website"), &json!(105.0), &json!(true))
    );
    assert_eq!(o["email"], "asha@example.com");
    assert_eq!(w.stock_of(&mug).await, 2);
    let to: Vec<Value> = w
        .list("notices")
        .await
        .iter()
        .map(|n| n["email"].clone())
        .collect();
    assert_eq!(to.len(), 2, "{to:?}");
    assert!(to.contains(&json!("team@acme.com")) && to.contains(&json!("asha@example.com")));
    // The key is nowhere staff can read it.
    let all = w.h.records.all(ORG, "orders", &Map::new()).await.unwrap();
    let shown = w.get(&format!("/orders/{}", all[0].id)).await;
    assert_eq!(shown["fromShopPage"], json!(true));
    assert!(!shown.to_string().contains(KEY));
    // The last two pieces, three shoppers.
    let tries = futures::future::join_all(
        (1..=3).map(|n| w.form("/orders", checkout(&key(n), &[("MUG", 1)]))),
    )
    .await;
    let fine = tries.iter().filter(|(s, _)| *s == OK).count();
    assert_eq!(fine, 2, "{tries:?}");
    assert_eq!(w.stock_of(&mug).await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn shoppers_look_after_their_order() {
    let w = open_shop().await;
    w.settings(json!({ "teamEmail": "team@acme.com" })).await;
    let mug = w.product("Mug", "MUG", "100", 9).await;
    let number = w.sent("/orders", checkout(KEY, &[("MUG", 2)])).await["number"].clone();
    let proof = |key: &str, email: &str, phone: &str| json!({ "order": number, "key": key, "email": email, "phone": phone });
    for p in [
        proof("", "", ""),
        proof("wrong", "x@example.com", "123"),
        json!({ "order": "ORD-9", "key": KEY }),
    ] {
        assert_eq!(w.form("/orders/find", p).await.0, NOT_FOUND);
    }
    let v = w
        .sent("/orders/find", proof("", "ASHA@example.com", ""))
        .await;
    assert_eq!(
        (&v["full"], &v["email"], &v["canCancel"]),
        (&json!(false), &json!("a***@example.com"), &json!(false))
    );
    assert!(v.get("delivery").is_none() && v.get("name").is_none());
    let v = w
        .sent("/orders/find", proof("", "asha@example.com", "98765 43210"))
        .await;
    assert_eq!(
        (&v["full"], &v["delivery"]["line1"]),
        (&json!(true), &json!("1 High Street"))
    );
    let full = proof(KEY, "", "");
    assert_eq!(
        w.sent("/orders/find", full.clone()).await["canCancel"],
        json!(true)
    );
    // One detail is enough to look and not to change.
    let half = proof("", "asha@example.com", "");
    let (s, _) = w.form("/orders/cancel", json!({ "proof": half })).await;
    assert_eq!(s, FORBIDDEN);
    let half = proof("", "asha@example.com", "");
    let asked = json!({ "proof": half });
    assert_eq!(w.form("/orders/invoice", asked).await.0, FORBIDDEN);
    let paper = w.sent("/orders/invoice", json!({ "proof": full })).await;
    assert_eq!(paper["record"]["values"]["number"], full["order"]);
    assert_eq!(paper["lines"][0]["sku"], "MUG");
    assert!(paper["shop"]["shopName"].is_string() && paper["total"].is_number());
    // Nothing of the desk is in it.
    for hidden in ["events", "actions", "refundable", "payments", "coupon"] {
        assert!(paper.get(hidden).is_none(), "{hidden}");
    }
    let kept = paper["record"]["values"].as_object().unwrap();
    assert!(!kept.contains_key("email") && paper["record"].get("createdBy").is_none());
    let v = w
        .sent(
            "/orders/cancel",
            json!({ "proof": full, "note": "Too late" }),
        )
        .await;
    assert_eq!(
        (&v["status"], &v["canCancel"]),
        (&json!("cancelled"), &json!(false))
    );
    assert_eq!(w.stock_of(&mug).await, 9);
    let told = w.list("notices").await;
    assert!(
        told.last().unwrap()["subject"]
            .as_str()
            .unwrap()
            .contains("cancel"),
        "{told:?}"
    );
    for what in ["cancel", "invoice"] {
        let path = format!("/orders/{what}");
        let (s, _) = w.form(&path, json!({ "proof": full })).await;
        assert_eq!(s, CONFLICT, "{what}");
    }

    let second = key(2);
    let number = w.sent("/orders", checkout(&second, &[("MUG", 2)])).await["number"].clone();
    let proof = json!({ "order": number, "key": second });
    let review = |rating: i64| json!({ "proof": proof, "product": mug, "rating": rating, "comment": "Lovely" });
    let back = |n: i64| json!({ "proof": proof, "lines": [{ "variant": "MUG", "quantity": n }], "comments": "Broken" });
    assert_eq!(
        w.form("/orders/review", review(5)).await.0,
        INVALID,
        "not here yet"
    );
    assert_eq!(w.form("/orders/return", back(1)).await.0, CONFLICT);
    let id = w.h.records.all(ORG, "orders", &Map::new()).await.unwrap();
    let id = id
        .iter()
        .find(|o| o.values["number"] == number)
        .unwrap()
        .id
        .clone();
    w.done(
        &format!("/orders/{id}/notes"),
        json!({ "note": "Bad customer" }),
    )
    .await;
    w.done(
        &format!("/orders/{id}/status"),
        json!({ "status": "delivered" }),
    )
    .await;
    // A photo belongs to its order: no return of another one takes it.
    let photo = |photo: &str| json!({ "proof": proof, "photo": photo });
    let (s, v) = w.form("/orders/photo", photo("bm8gcGljdHVyZQ==")).await;
    assert_eq!((s, v["fields"]["photos"].is_string()), (INVALID, true));
    let stranger = json!({ "proof": { "order": number, "key": key(9) }, "photo": PIXEL });
    assert_eq!(w.form("/orders/photo", stranger).await.0, NOT_FOUND);
    let shown = w.sent("/orders/photo", photo(PIXEL)).await["id"].clone();
    let kept = portal_engine::files::save(
        &w.h.records,
        ORG,
        "olga@acme.com",
        "Other",
        "image/png",
        b"x",
    )
    .await;
    for wrong in [json!([shown, kept.unwrap().id]), json!(["gone"])] {
        let mut wrong_photo = back(1);
        wrong_photo["photos"] = wrong;
        let (s, v) = w.form("/orders/return", wrong_photo).await;
        assert_eq!((s, v["fields"]["photos"].is_string()), (INVALID, true));
    }
    let v = w.sent("/orders/find", proof.clone()).await;
    assert_eq!(
        (&v["lines"][0]["returnable"], &v["lines"][0]["review"]),
        (&json!(2), &json!(true))
    );
    assert!(!v.to_string().contains("Bad customer") && !v.to_string().contains("mina@acme.com"));
    let mut sent = back(1);
    sent["photos"] = json!([shown]);
    let asked = w.sent("/orders/return", sent).await;
    assert_eq!(asked["returns"][0]["status"], "requested");
    let desk = w.list("returns").await;
    assert_eq!(desk[0]["photos"][0]["id"], shown);
    assert_eq!(
        w.sent("/orders/find", proof.clone()).await["lines"][0]["returnable"],
        1
    );
    assert_eq!(w.form("/orders/return", back(2)).await.0, INVALID);
    assert_eq!(w.form("/orders/review", review(9)).await.0, INVALID);
    assert_eq!(
        w.form(
            "/orders/review",
            json!({ "proof": proof, "product": "none", "rating": 5 })
        )
        .await
        .0,
        INVALID
    );
    let mut spam = review(5);
    spam["website"] = json!("x");
    w.sent("/orders/review", spam).await;
    assert_eq!(
        w.sent("/orders/review", review(5)).await["lines"][0]["review"],
        json!(false)
    );
    assert_eq!(
        w.form("/orders/review", review(4)).await.0,
        CONFLICT,
        "once"
    );
    // Shown after the shop allowed it.
    assert_eq!(w.seen("/products/mug/reviews").await["total"], 0);
    let r =
        w.h.records
            .all(ORG, "reviews", &Map::new())
            .await
            .unwrap()
            .remove(0);
    assert_eq!(
        (&r.values["status"], &r.values["verified"]),
        (&json!("pending"), &json!(true))
    );
    w.done(
        &format!("/reviews/{}", r.id),
        json!({ "status": "published", "reply": "Thanks" }),
    )
    .await;
    let v = w.seen("/products/mug/reviews").await;
    assert_eq!((&v["total"], &v["stars"]["5"]), (&json!(1), &json!(1)));
    assert_eq!(
        (&v["items"][0]["name"], &v["items"][0]["reply"]),
        (&json!("Asha R."), &json!("Thanks"))
    );
    w.settings(json!({ "reviewsOn": false, "shoppersCancel": false, "returnsOn": false }))
        .await;
    assert_eq!(w.form("/orders/review", review(4)).await.0, NOT_FOUND);
    assert_eq!(
        w.sent("/orders/find", proof).await["canReturn"],
        json!(false)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn what_is_back_is_told_once() {
    let w = open_shop().await;
    let mug = w.product("Mug", "MUG", "100", 0).await;
    w.product("Cup", "CUP", "100", 1).await;
    let ask = |v: &str, e: &str| json!({ "variant": v, "email": e });
    for (body, status) in [
        (ask("MUG", "asha"), INVALID),
        (ask("none", "a@example.com"), INVALID),
        (ask("CUP", "a@example.com"), CONFLICT),
    ] {
        assert_eq!(w.form("/alerts", body).await.0, status);
    }
    for email in ["a@example.com", "A@example.com ", "b@example.com"] {
        w.sent("/alerts", ask("MUG", email)).await;
    }
    let mut spam = ask("MUG", "c@example.com");
    spam["website"] = json!("x");
    w.sent("/alerts", spam).await;
    assert_eq!(w.list("stock-alerts").await.len(), 2);
    w.h.run_schedules().await;
    assert!(w.list("notices").await.is_empty(), "still gone");
    let came = json!({ "lines": [{ "variant": "MUG", "change": 5 }], "why": "new-delivery" });
    w.done("/stock", came).await;
    assert_eq!(
        w.done("/alerts/send", json!({ "product": "none" })).await["sent"],
        0
    );
    assert_eq!(
        w.done("/alerts/send", json!({ "product": mug })).await["sent"],
        2
    );
    assert_eq!(w.done("/alerts/send", json!({})).await["sent"], 0, "once");
    let n = &w.list("notices").await[0];
    assert_eq!(n["subject"], "Mug is back");
    assert!(n["body"].as_str().unwrap().contains("/p/acme/item/mug"));
    let a = &w.list("stock-alerts").await[0];
    assert_eq!(a["status"], "sent");
    let (s, _) = w
        .call(&w.other, Method::POST, "/alerts/send", Some(json!({})))
        .await;
    assert_ne!(s, OK);
    w.settings(json!({ "stockAlertsOn": false })).await;
    assert_eq!(
        w.form("/alerts", ask("MUG", "a@example.com")).await.0,
        NOT_FOUND
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_question_is_kept_with_its_order() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 5).await;
    let placed = w.sent("/orders", checkout(KEY, &[("MUG", 1)])).await;
    let number = placed["number"].as_str().unwrap();
    let orders = w.list("orders").await;
    let mine = orders[0]["email"].as_str().unwrap();
    let ask = |email: &str, more: Value| {
        let mut body =
            json!({ "name": "Asha", "email": email, "topic": "order", "message": "Where is it?" });
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        body
    };
    for (field, wrong) in [
        ("name", " "),
        ("email", "asha"),
        ("topic", "none"),
        ("message", ""),
    ] {
        let (s, b) = w
            .form("/questions", ask(mine, json!({ field: wrong })))
            .await;
        assert_eq!(s, INVALID, "{field}");
        assert!(b["fields"][field].is_string(), "{b}");
    }
    let of = json!({ "orderNumber": number.to_lowercase(), "phone": "+91 98765 43210" });
    w.sent("/questions", ask(&mine.to_uppercase(), of)).await;
    w.sent(
        "/questions",
        ask("b@example.com", json!({ "orderNumber": number })),
    )
    .await;
    w.sent(
        "/questions",
        ask("b@example.com", json!({ "topic": "other" })),
    )
    .await;
    w.sent("/questions", ask(mine, json!({ "website": "x" })))
        .await;
    let queue = w.h.records.db.collection::<Document>("_outbox");
    let told: Vec<Document> = queue
        .find(doc! { "routingKey": "ecomm.questions.created" })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    let values = |d: &Document| -> Value {
        let body: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
        body["data"]["values"].clone()
    };
    let mut kept: Vec<Value> = told.iter().map(values).collect();
    kept.sort_by_key(|q| q["subject"].as_str().unwrap().len());
    let subjects: Vec<&str> = kept
        .iter()
        .map(|q| q["subject"].as_str().unwrap())
        .collect();
    let about = format!("Where is my order: order {number}");
    let doubt = format!("{about} (not with this email)");
    assert_eq!(subjects, ["Something else", &about, &doubt]);
    assert!(kept[1]["order"].is_string() && kept[2]["order"].is_null());
    let shop = w.visit("").await.1;
    assert_eq!(shop["topics"][0]["value"], "order");
    w.h.drop().await;
}

#[tokio::test]
async fn unpaid_orders_do_not_hold_goods_for_ever() {
    let w = open_shop().await;
    w.settings(json!({ "payLaterOn": true, "payNote": "Account 12", "holdDays": 2 }))
        .await;
    let mug = w.product("Mug", "MUG", "100", 9).await;
    let later = |n: usize| {
        let mut b = checkout(&key(n), &[("MUG", 1)]);
        b["pay"] = json!("later");
        b
    };
    let old = w.sent("/orders", later(1)).await["number"].clone();
    w.sent("/orders", later(2)).await;
    w.sent("/orders", checkout(&key(3), &[("MUG", 1)])).await;
    w.order(&[("MUG", 1)], false).await;
    let now = mongodb::bson::DateTime::now().timestamp_millis();
    let ago = mongodb::bson::DateTime::from_millis(now - 3 * 86_400_000);
    let all = w.h.records.coll("orders");
    all.update_many(
        doc! { "values.number": { "$ne": "ORD-1002" } },
        doc! { "$set": { "createdAt": ago } },
    )
    .await
    .unwrap();
    w.h.run_schedules().await;
    let gone: Vec<Value> = w
        .list("orders")
        .await
        .iter()
        .filter(|o| o["status"] == "cancelled")
        .map(|o| o["number"].clone())
        .collect();
    assert_eq!(
        gone,
        [old],
        "only the unpaid one of the shop page that is old enough"
    );
    assert_eq!(w.stock_of(&mug).await, 6);
    w.h.drop().await;
}

#[tokio::test]
async fn forms_are_limited() {
    let w = open_shop().await;
    let path = format!("/api/public/shop/{ORG}/orders/find");
    let mut last = OK;
    for _ in 0..12 {
        let body = Some(json!({ "order": "ORD-1" }));
        let me = [("x-real-ip", "10.9.9.9")];
        last = w.h.call_with(Method::POST, &path, body, None, &me).await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    w.h.drop().await;
}

#[tokio::test]
async fn a_newsletter_sign_up_is_passed_on() {
    let w = open_shop().await;
    let (s, b) = w.form("/newsletter", json!({ "email": "asha" })).await;
    assert_eq!(s, INVALID);
    assert!(b["fields"]["email"].is_string(), "{b}");
    w.sent("/newsletter", json!({ "email": " Asha@Example.com " }))
        .await;
    w.sent(
        "/newsletter",
        json!({ "email": "r@example.com", "website": "x" }),
    )
    .await;
    let queue = w.h.records.db.collection::<Document>("_outbox");
    let told: Vec<Document> = queue
        .find(doc! { "routingKey": "ecomm.newsletter-signups.created" })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    assert_eq!(told.len(), 1, "a robot is not passed on");
    assert!(
        told[0]
            .get_str("body")
            .unwrap()
            .contains("\"asha@example.com\"")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_page_can_be_read_in_the_languages_of_the_organization() {
    let w = open_shop().await;
    let tell = async |kind: &str, data: Value| {
        let kind = format!("localization.{kind}.snapshot");
        let ev = Envelope::new(&kind, "localization", ORG, "", 0, data);
        w.h.send(ev).await;
    };
    let (_, facts) = w.visit("").await;
    assert_eq!(
        (&facts["languages"], &facts["language"]),
        (&json!([]), &json!("en"))
    );
    assert_eq!(w.visit("/texts/hi").await.0, StatusCode::NOT_FOUND);

    let all = json!([
        { "code": "en", "name": "English", "nativeName": "English" }, { "code": "hi", "name": "Hindi", "nativeName": "हिन्दी" },
    ]);
    tell(
        "languages",
        json!({ "version": 1, "default": "hi", "languages": all }),
    )
    .await;
    let bundle = json!({ "version": 1, "locale": "hi", "texts": { "Add to cart": "कार्ट में डालें" }, "places": { "orders.status": { "New": "नया" } } });
    tell("texts-ecomm", bundle).await;
    let (_, facts) = w.visit("").await;
    assert_eq!(facts["language"], "hi");
    assert_eq!(facts["languages"][1]["nativeName"], "हिन्दी");
    let (status, texts) = w.visit("/texts/hi").await;
    assert_eq!(status, OK);
    assert_eq!(texts, json!({ "texts": { "Add to cart": "कार्ट में डालें" } }));
    assert_eq!(w.visit("/texts/en").await.1, json!({ "texts": {} }));
    assert_eq!(w.visit("/texts/fr").await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}
