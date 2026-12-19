//! Friends, carts left behind, the test mode, postal codes, occasions, and the tools for all of them.

use super::accounts::shop_with_accounts;
use super::store::{checkout, key, open_shop};
use super::tools::Tools;
use super::*;
use crate::util::day_in;
use mongodb::bson::DateTime;
use portal_engine::events::Envelope;

impl World {
    pub(super) async fn owned(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.owner, Method::POST, path, Some(body)).await
    }

    /// Moves a time of every document of a collection into the past.
    pub(super) async fn older(&self, coll: &str, field: &str, hours: i64) {
        let at = DateTime::from_millis(DateTime::now().timestamp_millis() - hours * 3_600_000);
        let coll = self.h.records.db.collection::<Document>(coll);
        coll.update_many(doc! {}, doc! { "$set": { field: at } })
            .await
            .unwrap();
    }

    async fn me(&self, cookie: &str) -> Value {
        self.shopper(cookie, "/account", None).await["account"].clone()
    }

    /// A shopper orders mugs and gets them; the order's record id.
    async fn got(&self, n: usize, who: &str, pieces: i64) -> String {
        let mut b = checkout(&key(n), &[("MUG", pieces)]);
        b["phone"] = json!("+91 90000 00001");
        let number = self.shopper(who, "/orders", Some(b)).await["number"].clone();
        let id = self.order_id(&number).await;
        let path = format!("/orders/{id}/status");
        self.done(&path, json!({ "status": "delivered" })).await;
        id
    }

    pub(super) async fn order_id(&self, number: &Value) -> String {
        let all = self
            .h
            .records
            .all(ORG, "orders", &Map::new())
            .await
            .unwrap();
        let found = all.iter().find(|o| o.values["number"] == *number);
        found.unwrap().id.clone()
    }

    async fn paid(&self, order: &str) {
        let path = format!("/orders/{order}/payments");
        self.done(&path, json!({ "method": "cash" })).await;
    }
}

#[tokio::test]
async fn friends_bring_store_credit_once() {
    let w = shop_with_accounts().await;
    let (asha, me) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    assert!(me["referral"].is_null());
    w.settings(json!({
        "referralsOn": true, "referralAmount": 50, "referralMinOrder": 150, "referralFriendCoupon": "welcome",
        "customerEmails": true, "referralMessage": "{code} at {shop}: {link}",
    }))
    .await;
    let mine = w.me(&asha).await["referral"].clone();
    let code = mine["code"].as_str().unwrap().to_owned();
    assert_eq!(mine, w.me(&asha).await["referral"], "one code");
    let said = mine["message"].as_str().unwrap();
    assert!(said.starts_with(&format!("{code} at Acme: ")), "{said}");
    let came = json!({ "name": "Bela", "referral": code.to_lowercase() });
    let (bela, friend) = w.signed("bela@example.com", came).await;
    assert_eq!(friend["referral"]["welcome"], "WELCOME");
    // A code nobody has, one's own, and a customer who already bought change nothing.
    let with = |code: &str| json!({ "referral": code });
    w.signed("cara@example.com", with("NOBODY22")).await;
    w.signed("asha@example.com", with(&code)).await;
    let old = json!({ "name": "Dev", "email": "dev@example.com", "lines": [{ "variant": "MUG", "quantity": 1 }] });
    w.done("/orders", old).await;
    w.signed("dev@example.com", with(&code)).await;
    let r = w.get("/referrals").await;
    assert_eq!((&r["friends"], &r["bought"]), (&json!(1), &json!(0)));
    // Everybody who signed in has a code; only one of them brought a friend.
    assert_eq!((&r["codes"], &r["idle"]), (&json!(4), &json!(3)));
    assert_eq!(r["months"][11]["joined"], 1);

    let small = w.got(1, &bela, 1).await;
    w.paid(&small).await;
    assert_eq!(w.me(&asha).await["credit"], 0, "too small");
    let large = w.got(2, &bela, 2).await;
    assert_eq!(w.me(&asha).await["credit"], 0, "not paid");
    w.paid(&large).await;
    let third = w.got(3, &bela, 2).await;
    w.paid(&third).await;
    let me = w.me(&asha).await;
    assert_eq!(me["credit"], 50, "once");
    let mine = &me["referral"];
    assert_eq!((&mine["bought"], &mine["earned"]), (&json!(1), &json!(50)));
    assert!(!mine.to_string().contains("Bela"));
    let told = w.letter("referral", "asha@example.com").await;
    assert!(told.contains("store credit"));
    let r = w.get("/referrals?status=rewarded&q=bel").await;
    let one = &r["items"][0];
    assert_eq!(
        (&one["referrerName"], &one["value"]),
        (&json!("Asha"), &json!(200))
    );
    assert_eq!((&r["given"], &r["conversion"]), (&json!(50), &json!(100)));
    assert_eq!(
        (&r["top"][0]["name"], &r["top"][0]["friends"]),
        (&json!("Asha"), &json!(1))
    );
    let month = &r["months"][11];
    assert_eq!((&month["bought"], &month["given"]), (&json!(1), &json!(50)));
    let (s, _) = w
        .call(&w.member, Method::GET, "/referrals?status=x", None)
        .await;
    assert_eq!(s, INVALID);

    // By coupon, and nothing for the same phone number.
    w.settings(
        json!({ "referralReward": "coupon", "referralCoupon": "thanks", "referralMinOrder": 0 }),
    )
    .await;
    let (evi, _) = w.signed("evi@example.com", with(&code)).await;
    let o = w.got(4, &evi, 1).await;
    w.paid(&o).await;
    let told = w.letter("referral", "asha@example.com").await;
    assert!(told.contains("THANKS"));
    let (fay, _) = w.signed("fay@example.com", with(&code)).await;
    for who in [&asha, &fay] {
        let same = json!({ "name": "Same", "phone": "+91 95555 55555" });
        w.shopper(who, "/account/profile", Some(same)).await;
    }
    let o = w.got(5, &fay, 1).await;
    w.paid(&o).await;
    let r = w.get("/referrals?status=refused").await;
    assert_eq!(r["refused"], 1);
    assert_eq!(r["items"][0]["why"], "Both have the same phone number");
    assert_eq!(w.me(&asha).await["credit"], 50);
    w.h.drop().await;
}

#[tokio::test]
async fn carts_left_behind_are_reminded_of_once() {
    let w = shop_with_accounts().await;
    let cart = |email: &str, n: i64| json!({ "email": email, "lines": [{ "variant": "MUG", "quantity": n }, { "variant": "none", "quantity": 1 }] });
    let keep = "/cart/keep";
    w.sent(keep, cart("guest@example.com", 1)).await;
    assert_eq!(w.get("/carts").await["total"], 0, "the shop keeps none");
    w.settings(json!({ "cartsOn": true, "cartHours": 2, "cartCoupon": "back5" }))
        .await;
    w.sent(keep, cart("gue", 1)).await;
    w.sent(keep, cart("Guest@example.com", 1)).await;
    w.sent(keep, cart("guest@example.com", 2)).await;
    let empty = json!({ "email": "guest@example.com", "lines": [] });
    w.sent(keep, empty).await;
    let (asha, _) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    w.shopper(&asha, keep, Some(cart("", 3))).await;
    w.sent(keep, cart("asha@example.com", 1)).await;
    let all = w.get("/carts").await;
    assert_eq!((&all["total"], &all["open"]), (&json!(2), &json!(2)));
    assert_eq!(all["openValue"], 500, "a guest changes no shopper's cart");
    let mine = w.get("/carts?q=asha").await["items"][0].clone();
    assert_eq!(
        (&mine["name"], &mine["lines"][0]["title"], &mine["value"]),
        (&json!("Asha"), &json!("Mug"), &json!(300))
    );

    let sweep = async || crate::carts::sweep(w.h.records.clone()).await.unwrap();
    sweep().await;
    let guest = "guest@example.com";
    assert!(w.letters("cart", guest).await.is_empty(), "too early");
    w.older("_shop_carts", "touchedAt", 3).await;
    sweep().await;
    sweep().await;
    let letters = w.letters("cart", guest).await;
    assert_eq!(letters.len(), 1);
    for part in ["BACK5", "2 x Mug", "Hello<"] {
        assert!(letters[0].contains(part), "{part}: {}", letters[0]);
    }
    let token = |what: &str| {
        let at = letters[0].find(&format!("{what}=")).unwrap() + what.len() + 1;
        json!({ "token": letters[0][at..at + 64] })
    };
    let restore = token("restore");
    let kept = json!(w.list("notices").await).to_string();
    assert!(!kept.contains(restore["token"].as_str().unwrap()));
    let v = w.sent("/cart/restore", restore).await;
    assert_eq!(
        (&v["lines"][0]["quantity"], &v["coupon"]),
        (&json!(2), &json!("BACK5"))
    );
    for (token, status) in [("x".repeat(64), NOT_FOUND), ("x".into(), INVALID)] {
        for path in ["/cart/restore", "/cart/stop"] {
            let (s, _) = w.form(path, json!({ "token": token })).await;
            assert_eq!(s, status, "{path}");
        }
    }
    let path = format!("/carts/{}/remind", mine["id"].as_str().unwrap());
    w.refused(&path, json!({}), CONFLICT, "").await;
    w.older("_shop_carts", "remindedAt", 25).await;
    assert_eq!(w.done(&path, json!({})).await["reminders"], 2);
    w.refused("/carts/none/remind", json!({}), NOT_FOUND, "")
        .await;

    // She orders: the cart came back. The guest says stop, for good.
    let order = checkout(&key(1), &[("MUG", 1)]);
    w.shopper(&asha, "/orders", Some(order)).await;
    let all = w.get("/carts?status=ordered").await;
    assert_eq!(
        (&all["total"], &all["recovered"], &all["recoveredValue"]),
        (&json!(1), &json!(1), &json!(300))
    );
    w.refused(&path, json!({}), CONFLICT, "").await;
    w.sent("/cart/stop", token("stop")).await;
    w.sent(keep, cart(guest, 5)).await;
    let all = w.get("/carts?status=stopped").await;
    assert_eq!(
        (&all["total"], &all["items"][0]["value"], &all["open"]),
        (&json!(1), &json!(0), &json!(0))
    );
    let path = format!("/carts/{}/remind", all["items"][0]["id"].as_str().unwrap());
    w.refused(&path, json!({}), CONFLICT, "").await;
    // A new cart after an order starts again.
    w.shopper(&asha, keep, Some(cart("", 1))).await;
    assert_eq!(w.get("/carts?status=open").await["total"], 1);
    w.shopper(&asha, keep, Some(json!({ "lines": [] }))).await;
    assert_eq!(w.get("/carts").await["open"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_shop_can_be_tried_out() {
    let w = open_shop().await;
    let mug = w.product("Mug", "MUG", "100", 5).await;
    let mut order = checkout(&key(1), &[("MUG", 2)]);
    order["pay"] = json!("test");
    let (s, v) = w.form("/orders", order.clone()).await;
    assert!(
        s == INVALID && v["fields"]["pay"].is_string(),
        "only in test mode"
    );
    w.settings(json!({ "testOn": true, "customerEmails": true }))
        .await;
    assert_eq!(w.seen("").await["testOn"], json!(true));
    let v = w.sent("/orders", order).await;
    assert_eq!(
        (&v["number"], &v["test"], &v["due"]),
        (&json!("TEST-1001"), &json!(true), &json!(0))
    );
    w.sent("/orders", checkout(&key(2), &[("MUG", 1)])).await;
    let o = w.h.records.all(ORG, "orders", &Map::new()).await.unwrap();
    assert!(
        o.iter()
            .all(|o| o.values["test"] == json!(true) && o.values["customer"].is_null())
    );
    assert_eq!(w.stock_of(&mug).await, 5);
    let door = w.order_id(&json!("TEST-1002")).await;
    let on = json!({ "status": "delivered" });
    w.done(&format!("/orders/{door}/status"), on).await;
    w.paid(&door).await;
    let back = json!({ "order": door, "lines": [{ "variant": "MUG", "quantity": 1 }] });
    let r = id_of(&w.done("/returns", back).await);
    for status in ["approved", "received"] {
        let path = format!("/returns/{r}/status");
        w.done(&path, json!({ "status": status })).await;
    }
    let paid = w.order_id(&json!("TEST-1001")).await;
    w.done(&format!("/orders/{paid}/cancel"), json!({})).await;
    assert_eq!(w.stock_of(&mug).await, 5, "nothing moved");
    assert!(w.list("payments").await.is_empty());
    assert!(w.list("customers").await.is_empty());
    let d = w.get("/dashboard").await.to_string();
    assert!(!d.contains("TEST-"), "{d}");
    let real = w.order(&[("MUG", 1)], true).await;
    assert_eq!(real["record"]["values"]["number"], "ORD-1001");
    let path = "/test-orders/delete";
    w.refused(path, json!({}), FORBIDDEN, "").await;
    assert_eq!(w.managed(path, json!({})).await["deleted"], 2);
    let left = (w.list("orders").await.len(), w.list("returns").await.len());
    assert_eq!(left, (1, 0));
    w.h.drop().await;
}

#[tokio::test]
async fn the_shop_delivers_where_it_says() {
    let w = open_shop().await;
    w.product("Mug", "MUG", "100", 5).await;
    let list = |v: Value| json!({ "list": v });
    let one = list(json!([{ "code": "411001" }]));
    w.refused("/postcodes", one, FORBIDDEN, "").await;
    for (body, field) in [
        (json!([{ "code": "1" }]), "code"),
        (json!([{ "code": "411001", "days": 400 }]), "days"),
        (
            json!([{ "code": "411001" }, { "code": "!" }]),
            "list.1.code",
        ),
    ] {
        let (s, v) = w.owned("/postcodes", list(body)).await;
        assert!(
            s == INVALID && v["fields"][field].is_string(),
            "{field}: {v}"
        );
    }
    assert_eq!(w.owned("/postcodes", list(json!([]))).await.0, BAD);
    let two = json!([
        { "code": "411 001", "area": "Camp", "city": "Pune", "days": 2 },
        { "code": "411002", "city": "Pune", "cod": false },
    ]);
    let v = w.managed("/postcodes", list(two)).await;
    assert_eq!((&v["added"], &v["changed"]), (&json!(2), &json!(0)));
    let to = |code: &str| json!({ "country": "India", "postalCode": code, "variant": "MUG" });
    let v = w.sent("/delivery", to("411001")).await;
    assert_eq!(
        (&v["delivers"], &v["place"], &v["days"], &v["cod"]),
        (&json!(true), &json!("Camp, Pune"), &json!(2), &json!(true))
    );
    let v = w.sent("/delivery", to("411002")).await;
    assert_eq!(v["cod"], json!(false));
    let v = w.sent("/delivery", to("999999")).await;
    assert_eq!(v["delivers"], json!(true), "the list is not in force");
    w.settings(json!({ "postcodesOnly": true })).await;
    let v = w.sent("/delivery", to("999999")).await;
    assert_eq!(v["delivers"], json!(false));
    let mut order = checkout(&key(1), &[("MUG", 1)]);
    order["delivery"]["postalCode"] = json!("999999");
    assert_eq!(w.form("/orders", order.clone()).await.0, CONFLICT);
    order["delivery"]["postalCode"] = json!("411002");
    let (s, v) = w.form("/orders", order.clone()).await;
    assert!(s == INVALID && v["fields"]["pay"].is_string(), "{v}");
    order["delivery"]["postalCode"] = json!("411-001");
    let cart = json!({ "lines": order["lines"], "delivery": order["delivery"] });
    assert_eq!(w.sent("/cart", cart).await["deliveryDays"], 2);
    w.sent("/orders", order).await;

    let csv = "PIN code,City,Days,COD,Active\n411001,Pune,3,yes,no\n411003,Pune,x,,\n411004,Pune,1,maybe,\n411005,Pune,,no,\n?,Pune,,,\n";
    let path = "/postcodes/import";
    let file = json!({ "csv": csv });
    w.refused(path, file.clone(), FORBIDDEN, "").await;
    let v = w.managed(path, file).await;
    assert_eq!((&v["added"], &v["changed"]), (&json!(1), &json!(1)));
    let problems = v["problems"].as_array().unwrap();
    assert_eq!((problems.len(), &problems[0]["row"]), (3, &json!(3)));
    let (s, _) = w.owned(path, json!({ "csv": "City\nPune\n" })).await;
    assert_eq!(s, INVALID);
    let v = w.get("/postcodes?status=no-cod&q=pune").await;
    assert_eq!(
        (&v["total"], &v["cities"][0]["count"], &v["only"]),
        (&json!(2), &json!(3), &json!(true))
    );
    let v = w.get("/postcodes?status=off").await;
    assert_eq!(v["items"][0]["code"], "411001");
    assert_eq!(w.get("/postcodes?status=active").await["total"], 2);
    let path = "/postcodes/delete";
    let v = w.managed(path, json!({ "codes": ["411 001", "x"] })).await;
    assert_eq!(v["deleted"], 1);
    assert_eq!(w.owned(path, json!({ "codes": [] })).await.0, BAD);

    let path = "/postcodes/suggest";
    let pune = json!({ "place": "Pune, India" });
    w.refused(path, pune.clone(), FORBIDDEN, "").await;
    assert_eq!(w.owned(path, json!({})).await.0, INVALID);
    let answer =
        r#"{"places":[{"code":"411002"},{"code":"411006","area":"Yerawada"},{"code":"?"}]}"#;
    let ((s, v), _) = tokio::join!(w.owned(path, pune), w.h.ai_reply(ORG, Ok(answer), 5));
    assert_eq!(s, OK, "{v}");
    let items = v["items"].as_array().unwrap();
    assert_eq!(
        (items.len(), &items[0]["known"], &items[1]["known"]),
        (2, &json!(true), &json!(false))
    );
    let saved = w.get("/postcodes").await["total"].clone();
    assert_eq!(saved, 2, "nothing is saved");
    let nowhere = w.owned(path, json!({ "place": "Nowhere" }));
    let none = w.h.ai_reply(ORG, Ok(r#"{"places":[]}"#), 5);
    let ((s, _), _) = tokio::join!(nowhere, none);
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    let (s, _) = w.call(&w.other, Method::GET, "/postcodes", None).await;
    assert_ne!(s, OK);
    w.h.drop().await;
}

#[tokio::test]
async fn the_shop_dresses_up_on_its_days() {
    let w = open_shop().await;
    assert!(w.seen("").await["occasion"].is_null());
    let of = |name: &str, from: i64, until: i64, position: i64| {
        json!({
            "name": name, "from": day_in(from), "until": day_in(until), "position": position, "effect": "lights",
            "greeting": "Hello", "colour": "#0F766E",
        })
    };
    w.made("occasions", of("Over", -9, -1, 0)).await;
    w.made("occasions", of("Soon", 1, 9, 0)).await;
    let (s, v) = w.record(&w.owner, "occasions", of("Wrong", 2, 1, 0)).await;
    assert!(s == INVALID && v["fields"]["until"].is_string(), "{v}");
    assert!(w.seen("").await["occasion"].is_null());
    w.made("occasions", of("Second", 0, 0, 2)).await;
    w.made("occasions", of("Today", -1, 1, 1)).await;
    let o = w.seen("").await["occasion"].clone();
    assert_eq!(
        (&o["name"], &o["effect"], &o["colour"]),
        (&json!("Today"), &json!("lights"), &json!("#0F766E"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn tools_run_the_programs() {
    let w = shop_with_accounts().await;
    w.settings(json!({ "cartsOn": true, "referralsOn": true }))
        .await;
    let (asha, _) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    let id = w.customer("asha@example.com").await;
    let mut t = Tools(w.h.mcp().await);
    let some = json!({ "customer": id, "amount": 30, "note": "x" });
    let reason = json!({ "reason": "A test" });
    let e = t.tried("adjust_store_credit", some.clone(), reason).await;
    assert!(e.unwrap_err().contains("confirm"));
    let v = t.confirmed("adjust_store_credit", some).await;
    assert_eq!(v["credit"], 30);
    let log = t.read("list_store_credit", json!({ "customer": id })).await;
    assert_eq!(log["total"], 1);
    let card = json!({ "card": { "amount": 25, "toEmail": "bela@example.com" } });
    let made = t.confirmed("issue_gift_cards", card).await;
    let c = made[0]["id"].clone();
    t.confirmed("resend_gift_card", json!({ "id": c })).await;
    let stop = json!({ "id": c, "cancel": { "note": "x" } });
    t.confirmed("cancel_gift_card", stop).await;
    let v = t.read("get_gift_card", json!({ "id": c })).await;
    assert_eq!(v["status"], "cancelled");
    let pay = json!({ "id": c, "payment": { "method": "cash" } });
    let sure = json!({ "reason": "A test", "confirm": true });
    assert!(
        t.tried("record_gift_card_payment", pay, sure)
            .await
            .is_err()
    );
    let v = t.read("list_gift_cards", json!({})).await;
    assert_eq!(v["total"], 1);
    let v = t.read("get_referral_report", json!({})).await;
    assert_eq!(v["on"], json!(true));
    let cart = json!({ "lines": [{ "variant": "MUG", "quantity": 1 }] });
    w.shopper(&asha, "/cart/keep", Some(cart)).await;
    let carts = t.read("list_carts", json!({})).await;
    let one = json!({ "id": carts["items"][0]["id"] });
    let sent = t.confirmed("send_cart_reminder", one).await;
    assert_eq!(sent["status"], "reminded");
    let v = t.confirmed("delete_test_orders", json!({})).await;
    assert_eq!(v["deleted"], 0);
    let list = json!({ "list": [{ "code": "411001" }] });
    t.write("save_delivery_postcodes", list).await;
    let file = json!({ "csv": "Postal code\n411002\n" });
    t.write("import_delivery_postcodes", file).await;
    let v = t.read("list_delivery_postcodes", json!({})).await;
    assert_eq!(v["total"], 2);
    let gone = json!({ "codes": ["411002"] });
    t.confirmed("delete_delivery_postcodes", gone).await;
    let ask = t.read("suggest_postcodes", json!({ "place": "Pune" }));
    let answer =
        w.h.ai_reply(ORG, Ok(r#"{"places":[{"code":"411009"}]}"#), 5);
    let (found, _) = tokio::join!(ask, answer);
    assert_eq!(found["items"][0]["code"], "411009");

    // A member reads and records; what gives money away is for managers.
    let everyone = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    let name = "mcp.access.snapshot";
    let access = Envelope::new(name, "mcp", "platform", "system", 0, everyone);
    w.h.send(access).await;
    let mut t = Tools(w.h.mcp_as(ORG, "mina@acme.com", true).await);
    let names = t.0.tools().await;
    let has = |n: &str| names.iter().any(|t| t["name"] == n);
    for n in [
        "list_store_credit",
        "send_cart_reminder",
        "record_gift_card_payment",
    ] {
        assert!(has(n), "{n}");
    }
    for n in [
        "adjust_store_credit",
        "issue_gift_cards",
        "resend_gift_card",
        "cancel_gift_card",
        "save_delivery_postcodes",
        "delete_test_orders",
        "suggest_postcodes",
    ] {
        let args = json!({ "customer": id, "id": c });
        let sure = json!({ "reason": "A test", "confirm": true });
        assert!(!has(n) || t.tried(n, args, sure).await.is_err(), "{n}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_cart_is_reminded_of_again_until_it_changes() {
    let w = shop_with_accounts().await;
    w.settings(
        json!({ "cartsOn": true, "cartHours": 2, "cartAgainHours": 5, "cartMost": 2, "cartCoupon": "" }),
    )
    .await;
    let who = "guest@example.com";
    let keep = async |n: i64| {
        let body = json!({ "email": who, "lines": [{ "variant": "MUG", "quantity": n }] });
        w.sent("/cart/keep", body).await;
    };
    let after = async |hours: i64| {
        w.older("_shop_carts", "touchedAt", hours).await;
        crate::carts::sweep(w.h.records.clone()).await.unwrap();
        w.letters("cart", who).await.len()
    };
    keep(1).await;
    assert_eq!(after(3).await, 1);
    assert_eq!(after(3).await, 1, "too early for another");
    for _ in 0..2 {
        w.older("_shop_carts", "remindedAt", 6).await;
        assert_eq!(after(9).await, 2, "two at the most");
    }
    // The link of the first email still works, and something else in the cart starts again.
    let first = w.letters("cart", who).await[0].clone();
    let at = first.find("restore=").unwrap() + 8;
    let token = json!({ "token": first[at..at + 64] });
    assert_eq!(
        w.sent("/cart/restore", token).await["lines"][0]["quantity"],
        1
    );
    keep(1).await;
    assert_eq!(after(9).await, 2, "nothing new in it");
    keep(2).await;
    assert_eq!(after(9).await, 3);
    // The note on the page is only there when the shop wants it.
    assert!(w.seen("").await["nudge"].is_null());
    w.settings(json!({ "cartNudgeOn": true, "cartNudgeMinutes": 5 }))
        .await;
    assert_eq!(
        w.seen("").await["nudge"],
        json!({ "minutes": 5, "seconds": 8 })
    );
    w.h.drop().await;
}

#[tokio::test]
async fn what_is_owed_to_customers_is_shown() {
    let w = shop_with_accounts().await;
    let empty = w.get("/loyalty").await["programs"].clone();
    assert_eq!(empty["owed"], 0);
    assert_eq!(empty["months"].as_array().unwrap().len(), 12);
    let said = |v: &Value| v["insights"].to_string();
    assert!(said(&empty).contains("turned off"), "{empty}");
    w.settings(json!({ "loyaltyOn": true, "spendPerPoint": 1, "pointValue": 1, "referralsOn": true, "referralAmount": 50 }))
        .await;
    let none = w.get("/loyalty").await["programs"].clone();
    assert!(said(&none).contains("Nobody earned"), "{none}");
    w.delivered(&[("MUG", 2)]).await;
    let asha = w.customer("asha@example.com").await;
    w.credit(&asha, "500").await;
    let v = w.get("/loyalty").await;
    let p = &v["programs"];
    let points = v["outstanding"].as_i64().unwrap();
    assert!(points > 0);
    assert_eq!(p["months"][11]["earned"], points);
    assert_eq!(
        (&p["credit"], &p["creditHolders"], &p["giftCards"]),
        (&json!(500), &json!(1), &json!(0))
    );
    assert_eq!(p["owed"], 500 + v["worth"].as_i64().unwrap());
    let said = said(p);
    assert!(said.contains("more than the last 30 days") && said.contains("one point in ten"));
    let r = w.get("/referrals").await;
    assert_eq!(r["months"].as_array().unwrap().len(), 12);
    assert_eq!(
        (&r["codes"], &r["idle"], &r["waiting"]),
        (&json!(0), &json!(0), &json!(0))
    );
    w.h.drop().await;
}
