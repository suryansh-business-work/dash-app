//! Filters, collections, coupons from Marketing, changing many products at once, back-in-stock requests and emails.

use super::store::{checkout, key, open_shop};
use super::*;
use portal_engine::events::Envelope;

fn coupon_event(action: &str, values: Value) -> Envelope {
    Envelope::new(
        &format!("marketing.coupons.{action}"),
        "marketing",
        ORG,
        "olga@acme.com",
        0,
        json!({ "id": "c1", "title": "TEN", "values": values, "changed": [], "source": null }),
    )
}

impl World {
    /// A coupon as Marketing tells about it.
    pub(super) async fn coupon(&self, change: Value) {
        let mut v = json!({ "code": "TEN", "discountPct": 10, "active": true });
        for (k, x) in change.as_object().unwrap() {
            v[k] = x.clone();
        }
        self.h.send(coupon_event("created", v)).await;
    }
}

#[tokio::test]
async fn filters_and_pages_have_rules() {
    let w = shop().await;
    let material = json!({ "name": "Material", "choices": ["Cotton", "Linen"] });
    let id = w.made("filters", material).await;
    assert_eq!(w.values("filters", &id).await["slug"], "material");
    let (s, v) = w
        .record(
            &w.member,
            "filters",
            json!({ "name": "Fit", "choices": [] }),
        )
        .await;
    assert_eq!(s, INVALID, "{v}");
    let tee = |facets: Value| json!({ "values": { "name": "Tee", "status": "active" }, "variants": [{ "sku": "TEE", "price": 10 }], "facets": facets });
    for bad in [
        json!([{ "filter": id, "values": ["Silk"] }]),
        json!([{ "filter": "none", "values": ["Cotton"] }]),
        json!([{ "filter": id, "values": ["Cotton"] }, { "filter": id, "values": ["Linen"] }]),
    ] {
        w.refused("/products", tee(bad), INVALID, "facets").await;
    }
    let p = w
        .done(
            "/products",
            tee(
                json!([{ "filter": id, "values": ["Cotton"] }, { "filter": "none", "values": [] }]),
            ),
        )
        .await;
    assert_eq!(p["facets"], json!([{ "filter": id, "values": ["Cotton"] }]));
    // Saving without them keeps them, and a used filter stays.
    let path = format!("/products/{}", id_of(&p));
    let body = json!({ "values": { "badge": "New" } });
    let (s, p) = w.call(&w.member, Method::PUT, &path, Some(body)).await;
    assert_eq!(
        (s, p["facets"][0]["values"][0].as_str()),
        (OK, Some("Cotton"))
    );
    let path = format!("/api/o/{ORG}/m/filters/{id}");
    let (s, v) = w.h.call(Method::DELETE, &path, None, Some(&w.owner)).await;
    assert_eq!(s, CONFLICT, "{v}");
    let page = w
        .made("pages", json!({ "title": "About us", "content": "Hi" }))
        .await;
    let again = w.made("pages", json!({ "title": "About us" })).await;
    assert_eq!(w.values("pages", &page).await["slug"], "about-us");
    assert_eq!(w.values("pages", &again).await["slug"], "about-us-2");
    let signs = w.made("pages", json!({ "title": "!!!" })).await;
    assert_eq!(w.values("pages", &signs).await["slug"], "page");
    w.h.drop().await;
}

#[tokio::test]
async fn collections_find_their_products() {
    let w = shop().await;
    let men = w.made("categories", json!({ "name": "Men" })).await;
    let tees = w
        .made("categories", json!({ "name": "Tees", "parent": men }))
        .await;
    let brand = w.made("brands", json!({ "name": "Indigo" })).await;
    let add = async |sku: &str, values: Value, price: i64, was: Option<i64>, stock: i64| {
        let mut all = json!({ "name": sku, "status": "active" });
        for (k, v) in values.as_object().unwrap() {
            all[k] = v.clone();
        }
        let body = json!({ "values": all, "variants": [{ "sku": sku, "price": price, "compareAtPrice": was, "stock": stock }] });
        id_of(&w.done("/products", body).await)
    };
    let a = add(
        "A",
        json!({ "category": tees, "brand": brand, "tags": ["soft"] }),
        80,
        Some(100),
        5,
    )
    .await;
    let b = add(
        "B",
        json!({ "category": men, "featured": true }),
        50,
        Some(100),
        0,
    )
    .await;
    let c = add(
        "C",
        json!({ "status": "draft", "category": tees }),
        10,
        None,
        5,
    )
    .await;
    let found = async |rules: Value| {
        let mut values = json!({ "kind": "rules" });
        for (k, v) in rules.as_object().unwrap() {
            values[k] = v.clone();
        }
        let p = w
            .done("/collections/preview", json!({ "values": values }))
            .await;
        let mut names: Vec<String> = p["products"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        assert_eq!(p["total"], names.len());
        names.join("")
    };
    for (rules, names) in [
        (json!({}), "AB"),
        (json!({ "category": men }), "AB"),
        (json!({ "category": tees }), "A"),
        (json!({ "brand": brand }), "A"),
        (json!({ "tags": ["soft", "x"] }), "A"),
        (json!({ "priceFrom": 60 }), "A"),
        (json!({ "priceTo": 60 }), "B"),
        (json!({ "minOff": 20 }), "AB"),
        (json!({ "minOff": 21 }), "B"),
        (json!({ "onlyFeatured": true }), "B"),
        (json!({ "onlyInStock": true }), "A"),
        (json!({ "onlyInStock": true, "onlyFeatured": true }), ""),
    ] {
        assert_eq!(found(rules.clone()).await, names, "{rules}");
    }
    let body = json!({ "values": { "name": "Our picks" }, "products": [c, b, a, b] });
    let made = w.done("/collections", body).await;
    assert_eq!(made["record"]["values"]["slug"], "our-picks");
    let order: Vec<&str> = made["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["C", "B", "A"]);
    let path = format!("/collections/{}", id_of(&made));
    for (body, field) in [
        (json!({ "products": ["none"] }), "products"),
        (
            json!({ "products": (0..201).map(|n| n.to_string()).collect::<Vec<_>>() }),
            "products",
        ),
        (
            json!({ "values": { "priceFrom": 2, "priceTo": 1 } }),
            "priceTo",
        ),
        (json!({ "values": { "minOff": 101 } }), "minOff"),
        (
            json!({ "values": { "from": "2026-02-02", "until": "2026-02-01" } }),
            "until",
        ),
        (json!({ "values": { "name": "" } }), "name"),
        (json!({ "values": { "brand": "none" } }), "brand"),
    ] {
        let (s, v) = w.call(&w.member, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, INVALID, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let body = json!({ "version": 1, "values": { "kind": "rules", "category": tees } });
    let (s, v) = w
        .call(&w.member, Method::PUT, &path, Some(body.clone()))
        .await;
    assert_eq!((s, v["total"].as_i64()), (OK, Some(1)), "{v}");
    let (s, _) = w.call(&w.member, Method::PUT, &path, Some(body)).await;
    assert_eq!(s, CONFLICT, "an old version");
    // A category that is a rule cannot go, and others see nothing of it.
    let c = format!("/products/{c}");
    w.call(&w.owner, Method::DELETE, &c, None).await;
    let a = format!("/products/{a}");
    w.call(&w.owner, Method::DELETE, &a, None).await;
    let category = format!("/api/o/{ORG}/m/categories/{tees}");
    let (s, v) =
        w.h.call(Method::DELETE, &category, None, Some(&w.owner))
            .await;
    assert_eq!(s, CONFLICT);
    assert!(v["error"].as_str().unwrap().contains("collection"), "{v}");
    let (s, _) = w.call(&w.other, Method::GET, &path, None).await;
    assert_ne!(s, OK);
    assert_eq!(w.get(&path).await["total"], 0);
    let (s, _) = w.call(&w.member, Method::DELETE, &path, None).await;
    assert_eq!(s, OK);
    let (s, _) = w.call(&w.member, Method::GET, &path, None).await;
    assert_eq!(s, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn coupons_count_their_uses() {
    let w = shop().await;
    w.product("Mug", "MUG", "100", 20).await;
    w.coupon(json!({ "maxUses": 2, "perUserLimit": 1, "minOrder": 100 }))
        .await;
    let body = |email: &str, n: i64| json!({ "name": "Asha", "email": email, "coupon": "ten", "lines": [{ "variant": "MUG", "quantity": n }] });
    let o = w.done("/orders", body("a@example.com", 2)).await;
    assert_eq!((&o["discount"], &o["total"]), (&json!(20), &json!(180)));
    assert_eq!(o["coupon"], "TEN");
    assert_eq!(o["record"]["values"]["discountCode"], "TEN");
    let why = w
        .refused("/orders", body("A@example.com", 1), INVALID, "coupon")
        .await;
    assert!(why.contains("already used"), "{why}");
    let path = format!("/orders/{}", id_of(&o));
    // Used once; the order keeps its coupon when it is changed, and gives it back when it loses it.
    let used = async || w.list("coupons").await[0]["used"].as_i64().unwrap();
    assert_eq!(used().await, 1);
    let (s, o) = w
        .call(
            &w.member,
            Method::PUT,
            &path,
            Some(body("a@example.com", 1)),
        )
        .await;
    assert_eq!((s, &o["total"]), (OK, &json!(90)), "{o}");
    assert_eq!(used().await, 1);
    let mut without = body("a@example.com", 1);
    without["coupon"] = json!("");
    let (s, o) = w.call(&w.member, Method::PUT, &path, Some(without)).await;
    assert_eq!((s, &o["total"]), (OK, &json!(100)));
    assert_eq!(used().await, 0);
    let first = w.done("/orders", body("b@example.com", 1)).await;
    // Two at the same moment for the last use: one gets it.
    let (x, y) = tokio::join!(
        w.post("/orders", body("c@example.com", 1)),
        w.post("/orders", body("d@example.com", 1))
    );
    let fine = [x.0, y.0].iter().filter(|s| **s == OK).count();
    assert_eq!(fine, 1, "{x:?} {y:?}");
    assert_eq!(used().await, 2);
    let path = format!("/orders/{}/cancel", id_of(&first));
    w.done(&path, json!({})).await;
    assert_eq!(used().await, 1);
    // Marketing changes or deletes it: the count stays, the code goes.
    let v = json!({ "code": "TEN", "discountPct": 50, "maxUses": 9, "active": true });
    w.h.send(coupon_event("updated", v)).await;
    assert_eq!(w.list("coupons").await.len(), 1);
    let q = w.done("/orders/quote", body("e@example.com", 1)).await;
    assert_eq!(q["total"], 50);
    w.h.send(coupon_event("deleted", json!({ "code": "TEN" })))
        .await;
    w.refused("/orders/quote", body("e@example.com", 1), INVALID, "coupon")
        .await;
    let mut none = body("e@example.com", 1);
    none["coupon"] = json!("nope");
    let why = w.refused("/orders/quote", none, INVALID, "coupon").await;
    assert!(why.contains("no code NOPE"), "{why}");
    w.h.drop().await;
}

#[tokio::test]
async fn paying_on_delivery_can_cost_something() {
    let w = shop().await;
    w.product("Mug", "MUG", "100", 20).await;
    w.settings(json!({ "codFee": 20, "shippingTax": 25 })).await;
    let body = json!({ "lines": [{ "variant": "MUG", "quantity": 1 }], "payOnDelivery": true });
    let o = w.done("/orders", body.clone()).await;
    let v = &o["record"]["values"];
    assert_eq!(
        (&o["fee"], &o["total"], &o["tax"]),
        (&json!(20), &json!(120), &json!(4))
    );
    assert_eq!((&v["fee"], &v["shipping"]), (&json!(20.0), &json!(0.0)));
    assert_eq!(o["taxes"][0]["name"], "Shipping and fee");
    // The order keeps the fee it was placed with.
    w.settings(json!({ "codFee": 50 })).await;
    let path = format!("/orders/{}", id_of(&o));
    let (_, o) = w
        .call(&w.member, Method::PUT, &path, Some(body.clone()))
        .await;
    assert_eq!(o["total"], 120, "{o}");
    let mut own = body.clone();
    own["fee"] = json!(5);
    assert_eq!(w.done("/orders/quote", own).await["total"], 105);
    let mut paid = body;
    paid["payOnDelivery"] = json!(false);
    let (_, o) = w.call(&w.member, Method::PUT, &path, Some(paid)).await;
    assert_eq!((&o["fee"], &o["total"]), (&json!(0), &json!(100)));
    w.h.drop().await;
}

#[tokio::test]
async fn a_product_can_refuse_the_door_and_show_a_video() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 20).await;
    let vase = w.product("Vase", "VASE", "100", 20).await;
    let path = format!("/products/{vase}");
    let change = json!({ "values": { "noCod": true, "video": "https://youtu.be/dQw4w9WgXcQ" } });
    let (s, v) = w.call(&w.member, Method::PUT, &path, Some(change)).await;
    assert_eq!(s, OK, "{v}");
    let cart = |sku: &str| json!({ "lines": [{ "variant": "MUG", "quantity": 1 }, { "variant": sku, "quantity": 1 }] });
    let q = w.sent("/cart", cart("VASE")).await;
    assert_eq!(q["cod"]["why"], "Vase cannot be paid on delivery.", "{q}");
    let mut order = checkout(&key(1), &[("VASE", 1)]);
    order["pay"] = json!("delivery");
    assert_eq!(w.form("/orders", order).await.0, INVALID);
    let place = |sku: &str| json!({ "country": "India", "postalCode": "411001", "variant": sku });
    assert_eq!(w.sent("/delivery", place("VASE")).await["cod"], false);
    assert_eq!(w.sent("/delivery", place("MUG")).await["cod"], true);
    let seen = w.seen("/products/vase").await;
    assert_eq!(seen["video"]["kind"], "frame", "{seen}");
    assert!(w.seen("/products/mug").await["video"].is_null());

    // An uploaded one is shown instead, in the parts a player asks for.
    let film: Vec<u8> = b"\0\0\0\x18ftypisom\0\0"
        .iter()
        .copied()
        .chain((0..600_000_u32).map(|n| (n % 251) as u8))
        .collect();
    let to = format!("/api/o/{ORG}/files?module=products&field=videoFile");
    let (s, f) = w.h.upload(&to, "vase.mp4", &film, Some(&w.member)).await;
    assert!(s.is_success(), "{f}");
    let change = json!({ "values": { "videoFile": f } });
    let (s, v) = w.call(&w.member, Method::PUT, &path, Some(change)).await;
    assert_eq!(s, OK, "{v}");
    let seen = w.seen("/products/vase").await;
    let src = seen["video"]["src"].as_str().unwrap();
    assert!(
        seen["video"]["kind"] == "file" && src.ends_with(".mp4"),
        "{seen}"
    );
    let part = src[src.find("/api/public").unwrap()..].to_owned();
    let play = async |range: Option<&str>| {
        let asks: Vec<_> = range.map(|r| ("range", r)).into_iter().collect();
        let nothing = axum::body::Body::empty();
        w.h.with_headers(Method::GET, &part, nothing, &asks).await
    };
    let (s, all) = play(None).await;
    assert_eq!((s, all == film), (OK, true));
    // Over the border of two stored pieces.
    let (s, some) = play(Some("bytes=261000-522300")).await;
    assert_eq!(s, StatusCode::PARTIAL_CONTENT);
    assert!(some[..] == film[261_000..=522_300]);
    let (s, _) = play(Some("bytes=9000000-")).await;
    assert_eq!(s, StatusCode::RANGE_NOT_SATISFIABLE);
    let hide = json!({ "values": { "status": "draft" } });
    w.call(&w.member, Method::PUT, &path, Some(hide)).await;
    assert_eq!(play(None).await.0, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn many_products_change_at_once() {
    let w = shop().await;
    let mug = w.product("Mug", "MUG", "100", 20).await;
    let tee = w.product("Tee", "TEE", "100", 20).await;
    let home = w.made("categories", json!({ "name": "Home" })).await;
    let brand = w.made("brands", json!({ "name": "Indigo" })).await;
    let body = json!({ "ids": [mug, "none"], "category": home, "brand": brand, "parcel": { "weight": 300, "length": 12 } });
    let r = w.done("/products/bulk", body.clone()).await;
    assert_eq!(r["results"][0]["ok"], json!(true));
    assert_eq!(r["results"][1]["error"], "No such product.");
    let v = w.values("products", &mug).await;
    assert_eq!((&v["category"], &v["weight"]), (&json!(home), &json!(300)));
    let version = w.get(&format!("/products/{mug}")).await["record"]["version"].clone();
    w.done("/products/bulk", body).await;
    let same = w.get(&format!("/products/{mug}")).await;
    assert_eq!(same["record"]["version"], version, "nothing to change");
    assert_eq!(same["variants"][0]["length"], 12);
    for (body, status, field) in [
        (json!({ "ids": [] }), BAD, ""),
        (json!({ "ids": [mug], "parcel": {} }), BAD, ""),
        (
            json!({ "ids": [mug], "category": "none" }),
            INVALID,
            "category",
        ),
        (json!({ "ids": [mug], "brand": "none" }), INVALID, "brand"),
        (
            json!({ "ids": [mug], "parcel": { "width": 0 } }),
            INVALID,
            "width",
        ),
    ] {
        w.refused("/products/bulk", body, status, field).await;
    }
    let path = format!("/api/o/{ORG}/shop/parcels");
    let res =
        w.h.raw(
            Method::GET,
            &path,
            axum::body::Body::empty(),
            None,
            Some(&w.member),
        )
        .await;
    assert_eq!(res.status(), OK);
    assert_eq!(res.headers()["content-type"], "text/csv; charset=utf-8");
    let csv = "SKU,Weight (g),Height (cm)\nmug,300,\nTEE,150,3\nTEE,1,1\nNONE,5,\n,5,\nMUG2,x,\n";
    let r = w.done("/parcels", json!({ "csv": csv })).await;
    assert_eq!((&r["changed"], &r["same"]), (&json!(1), &json!(1)), "{r}");
    let rows: Vec<i64> = r["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["row"].as_i64().unwrap())
        .collect();
    assert_eq!(rows, [4, 5, 6, 7]);
    let t = w.get(&format!("/products/{tee}")).await;
    assert_eq!(
        (&t["variants"][0]["weight"], &t["variants"][0]["height"]),
        (&json!(150), &json!(3))
    );
    for csv in ["", "Name\nx\n", "SKU,Name\nx,y\n"] {
        w.refused("/parcels", json!({ "csv": csv }), INVALID, "csv")
            .await;
    }
    w.h.drop().await;
}

#[tokio::test]
async fn emails_tell_what_happened() {
    let w = shop().await;
    w.product("Mug", "MUG", "100", 20).await;
    w.order(&[("MUG", 1)], true).await;
    assert!(
        w.list("notices").await.is_empty(),
        "off until the shop wants them"
    );
    w.settings(json!({ "customerEmails": true, "pageOn": true, "payLaterOn": true, "payNote": "Account 12-34." }))
        .await;
    let subjects = async || -> Vec<String> {
        let all = w.list("notices").await;
        all.iter()
            .map(|n| n["subject"].as_str().unwrap().to_owned())
            .collect()
    };
    let o = w.order(&[("MUG", 2)], false).await;
    let first = w.list("notices").await[0].clone();
    let body = first["body"].as_str().unwrap();
    assert!(
        body.contains("Account 12-34.") && body.contains("2 x Mug"),
        "{body}"
    );
    assert!(body.contains("/p/acme/track?order=ORD-1002"), "{body}");
    assert_eq!(
        (&first["email"], &first["kind"]),
        (&json!("asha@example.com"), &json!("placed"))
    );
    let path = format!("/orders/{}", id_of(&o));
    let at = |p: &str| format!("{path}/{p}");
    w.done(&at("payments"), json!({ "method": "card" })).await;
    w.done(&at("notes"), json!({ "note": "Secret" })).await;
    w.done(&at("status"), json!({ "status": "packed" })).await;
    let send = json!({ "status": "shipped", "courier": "own-delivery", "trackingNumber": "T1", "trackingUrl": "https://x.example/T1" });
    w.done(&at("status"), send).await;
    w.done(
        &at("status"),
        json!({ "status": "shipped", "trackingNumber": "T2" }),
    )
    .await;
    w.done(&at("status"), json!({ "status": "delivered" }))
        .await;
    let back = json!({ "order": "ORD-1002", "lines": [{ "variant": "MUG", "quantity": 1 }] });
    let r = w.done("/returns", back).await;
    let path = format!("/returns/{}", id_of(&r));
    for status in ["approved", "received"] {
        w.done(&format!("{path}/status"), json!({ "status": status }))
            .await;
    }
    w.managed(&format!("{path}/refund"), json!({ "method": "card" }))
        .await;
    assert_eq!(
        subjects().await,
        [
            "We have your order ORD-1002",
            "We received your payment for order ORD-1002",
            "Your order ORD-1002 is on its way",
            "New tracking details for your order ORD-1002",
            "Your order ORD-1002 was delivered",
            "Your return RET-1001 was asked for",
            "Your return RET-1001 was approved",
            "Your return RET-1001 has arrived",
            "Money back for your order ORD-1002",
        ]
    );
    let all = w.list("notices").await;
    let sent = all[2]["body"].as_str().unwrap();
    assert!(
        sent.contains("Own delivery, tracking number T1. Follow it at https://x.example/T1"),
        "{sent}"
    );
    assert!(
        all.iter()
            .all(|n| !n["body"].as_str().unwrap().contains("Secret"))
    );
    assert_eq!(w.events("ecomm.notices.created").await, 9);
    // Another order, refused and cancelled.
    let r = w
        .done(
            "/returns",
            json!({ "order": "ORD-1002", "lines": [{ "variant": "MUG", "quantity": 1 }] }),
        )
        .await;
    let path = format!("/returns/{}/status", id_of(&r));
    w.done(&path, json!({ "status": "rejected" })).await;
    let o = w.order(&[("MUG", 1)], true).await;
    let path = format!("/orders/{}/cancel", id_of(&o));
    w.managed(&path, json!({ "refund": { "method": "card" } }))
        .await;
    let last = subjects().await.split_off(10);
    assert_eq!(
        last,
        [
            "Your return RET-1002 was not approved",
            "We have your order ORD-1003",
            "Your order ORD-1003 was cancelled",
        ]
    );
    let gone = w.list("notices").await[12]["body"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(gone.contains("Gave back"), "{gone}");
    // Communications says it went out: the text is not kept.
    let all = w.h.records.all(ORG, "notices", &Map::new()).await.unwrap();
    let told = |status: &str, id: &str| {
        let values =
            json!({ "status": status, "sentAt": "2026-01-01T00:00:00Z", "error": "No mailbox" });
        let data = json!({ "id": "m1", "title": "", "values": values, "changed": ["status"], "source": format!("ecomm.notices:{id}") });
        Envelope::new(
            "communications.messages.updated",
            "communications",
            ORG,
            "system",
            0,
            data,
        )
    };
    w.h.send(told("sent", &all[0].id)).await;
    w.h.send(told("failed", &all[1].id)).await;
    let sent = w.values("notices", &all[0].id).await;
    assert_eq!(sent["status"], "sent");
    assert!(!sent["body"].as_str().unwrap().contains("Mug"));
    let failed = w.values("notices", &all[1].id).await;
    assert_eq!(
        (&failed["status"], &failed["error"]),
        (&json!("failed"), &json!("No mailbox"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn tools_run_the_shelves() {
    let w = shop().await;
    let id = w.product("Mug", "MUG", "100", 20).await;
    let mut mcp = w.h.mcp().await;
    let mut call = async |name: &str, mut args: Value| {
        args["org"] = json!(ORG);
        args["reason"] = json!("A test");
        args["confirm"] = json!(true);
        if name.starts_with("get_") || name.starts_with("preview_") {
            args.as_object_mut().unwrap().remove("reason");
            args.as_object_mut().unwrap().remove("confirm");
        } else if !name.starts_with("delete_") && !name.starts_with("send_") {
            args.as_object_mut().unwrap().remove("confirm");
        }
        let a = mcp.call(name, args).await;
        a.unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    let r = call(
        "change_products",
        json!({ "ids": [id], "parcel": { "weight": 9 } }),
    )
    .await;
    assert_eq!(r[0]["ok"], json!(true));
    let r = call("import_parcels", json!({ "csv": "SKU,Weight\nMUG,10\n" })).await;
    assert_eq!(r["changed"], 1);
    let rules = json!({ "values": { "name": "All", "kind": "rules" } });
    assert_eq!(call("preview_collection", rules.clone()).await["total"], 1);
    let c = call("save_collection", json!({ "collection": rules })).await;
    let id = id_of(&c);
    assert_eq!(
        call("get_collection", json!({ "id": id })).await["total"],
        1
    );
    call("delete_collection", json!({ "id": id })).await;
    assert_eq!(call("send_stock_alerts", json!({})).await["sent"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn coupons_count_only_for_what_is_chosen() {
    let w = shop().await;
    let mug = w.product("Mug", "MUG", "100", 50).await;
    w.product("Cup", "CUP", "40", 50).await;
    w.coupon(json!({ "minOrder": 100 })).await;
    let all = w.h.records.all(ORG, "coupons", &Map::new()).await.unwrap();
    let path = format!("/coupons/{}", all[0].id);
    let rules = async |who: &str, body: Value| w.call(who, Method::PUT, &path, Some(body)).await;
    let (s, _) = rules(&w.member, json!({})).await;
    assert_eq!(s, FORBIDDEN);
    let (s, _) = w.call(&w.other, Method::GET, &path, None).await;
    assert_ne!(s, OK);
    for bad in [
        json!({ "products": ["none"] }),
        json!({ "brands": ["none"] }),
    ] {
        assert_eq!(rules(&w.owner, bad).await.0, INVALID);
    }
    let many: Vec<String> = (0..201).map(|n| n.to_string()).collect();
    assert_eq!(
        rules(&w.owner, json!({ "products": many })).await.0,
        INVALID
    );
    let (s, v) = rules(&w.owner, json!({ "products": [mug], "mostOff": "15" })).await;
    assert_eq!(
        (s, &v["forAll"], &v["mostOff"]),
        (OK, &json!(false), &json!(15)),
        "{v}"
    );
    assert_eq!(v["rules"]["products"][0]["name"], "Mug");

    let body = |email: &str, mugs: i64, cups: i64| {
        let mut lines = vec![];
        for (sku, n) in [("MUG", mugs), ("CUP", cups)] {
            if n > 0 {
                lines.push(json!({ "variant": sku, "quantity": n }));
            }
        }
        json!({ "name": "Asha", "email": email, "coupon": "ten", "lines": lines })
    };
    // Ten percent of the mug only; the cup costs what it costs.
    let q = w.done("/orders/quote", body("a@example.com", 1, 5)).await;
    assert_eq!((&q["discount"], &q["total"]), (&json!(10), &json!(290)));
    assert_eq!(q["lines"][1]["off"], 0, "{q}");
    let q = w.done("/orders/quote", body("a@example.com", 2, 1)).await;
    assert_eq!(q["discount"], 15, "at most 15");
    let why = w
        .refused(
            "/orders/quote",
            body("a@example.com", 0, 9),
            INVALID,
            "coupon",
        )
        .await;
    assert!(why.contains("not for these products"), "{why}");
    w.done("/orders", body("a@example.com", 1, 1)).await;
    let v = w.get(&path).await;
    assert_eq!(
        (&v["orders"], &v["sales"], &v["given"]),
        (&json!(1), &json!(130), &json!(10))
    );

    // By category with everything inside it, by collection, and only for a first order.
    let kitchen = w.made("categories", json!({ "name": "Kitchen" })).await;
    let inner = json!({ "name": "Drinking", "parent": kitchen });
    let inner = w.made("categories", inner).await;
    let set = json!({ "values": { "category": inner } });
    let (s, v) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/products/{mug}"),
            Some(set),
        )
        .await;
    assert_eq!(s, OK, "{v}");
    let (s, _) = rules(
        &w.owner,
        json!({ "categories": [kitchen], "firstOrder": true }),
    )
    .await;
    assert_eq!(s, OK);
    let q = w.done("/orders/quote", body("new@example.com", 2, 1)).await;
    assert_eq!(q["discount"], 20);
    let why = w
        .refused(
            "/orders/quote",
            body("a@example.com", 2, 1),
            INVALID,
            "coupon",
        )
        .await;
    assert!(why.contains("first order"), "{why}");
    let collection = json!({ "values": { "name": "Gifts", "active": true }, "products": [mug] });
    let (s, c) = w.post("/collections", collection).await;
    assert_eq!(s, OK, "{c}");
    let (s, _) = rules(&w.owner, json!({ "collections": [id_of(&c)] })).await;
    assert_eq!(s, OK);
    let q = w.done("/orders/quote", body("a@example.com", 2, 1)).await;
    assert_eq!(q["discount"], 20);

    let mut t = super::tools::Tools(w.h.mcp().await);
    let id = json!({ "id": all[0].id });
    assert_eq!(t.read("get_coupon", id).await["forAll"], json!(false));
    let free = json!({ "id": all[0].id, "rules": {} });
    assert_eq!(
        t.confirmed("set_coupon_rules", free).await["forAll"],
        json!(true)
    );
    w.h.drop().await;
}
