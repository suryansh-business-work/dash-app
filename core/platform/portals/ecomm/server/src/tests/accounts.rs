//! Shoppers who sign in, their account, and paying with store credit.

use super::store::{checkout, key, open_shop, somebody};
use super::*;
use axum::body::Body;
use mongodb::bson::DateTime;

impl World {
    /// The newest email of a kind to an address as Communications gets it: its body.
    pub(super) async fn letter(&self, kind: &str, to: &str) -> String {
        let all = self.letters(kind, to).await;
        all.last()
            .cloned()
            .unwrap_or_else(|| panic!("no {kind} email to {to}"))
    }

    pub(super) async fn letters(&self, kind: &str, to: &str) -> Vec<String> {
        use futures::TryStreamExt;
        let coll = self.h.records.db.collection::<Document>("_outbox");
        let found: Vec<Document> = coll
            .find(doc! { "routingKey": "ecomm.notices.created" })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        found
            .iter()
            .filter_map(|d| {
                let e: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
                let v = &e["data"]["values"];
                (v["kind"] == kind && v["email"] == to)
                    .then(|| v["body"].as_str().unwrap().to_owned())
            })
            .collect()
    }

    /// Asks for a code; the ticket and the code of the email.
    async fn code(&self, email: &str) -> (String, String) {
        let v = self.sent("/account/code", json!({ "email": email })).await;
        let body = self.letter("code", &email.to_lowercase()).await;
        let at = body.find("Your code is ").unwrap() + 13;
        (
            v["ticket"].as_str().unwrap().to_owned(),
            body[at..at + 6].to_owned(),
        )
    }

    /// Signs somebody in with what is sent with the code; the cookie and the account.
    pub(super) async fn signed(&self, email: &str, more: Value) -> (String, Value) {
        let (ticket, code) = self.code(email).await;
        let mut body = json!({ "ticket": ticket, "code": code });
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        let path = format!("/api/public/shop/{ORG}/account/verify");
        let body = Body::from(body.to_string());
        let kind = Some("application/json");
        let res = self.h.raw(Method::POST, &path, body, kind, None).await;
        assert_eq!(res.status(), OK);
        let line = res.headers()["set-cookie"].to_str().unwrap().to_owned();
        for part in [
            "HttpOnly",
            "Secure",
            "SameSite=Strict",
            "Path=/api/public/shop/acme;",
        ] {
            assert!(line.contains(part), "{line}");
        }
        let bytes = axum::body::to_bytes(res.into_body(), 100_000)
            .await
            .unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        let cookie = line.split(';').next().unwrap().to_owned();
        (cookie, v["account"].clone())
    }

    pub(super) async fn as_shopper(
        &self,
        cookie: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/public/shop/{ORG}{path}");
        let ip = somebody();
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let headers = [("x-real-ip", ip.as_str()), ("cookie", cookie)];
        self.h.call_with(method, &path, body, None, &headers).await
    }

    pub(super) async fn shopper(&self, cookie: &str, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.as_shopper(cookie, path, body).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    pub(super) async fn customer(&self, email: &str) -> String {
        let mut by = Map::new();
        by.insert("email".into(), json!(email));
        let all = self.h.records.all(ORG, "customers", &by).await.unwrap();
        all[0].id.clone()
    }

    /// Gives store credit as the owner.
    pub(super) async fn credit(&self, customer: &str, amount: &str) {
        let body = json!({ "customer": customer, "amount": amount, "note": "A gift" });
        self.managed("/credit", body).await;
    }
}

/// A shop with accounts and a mug for 100.
pub(super) async fn shop_with_accounts() -> World {
    let w = open_shop().await;
    w.settings(json!({ "accountsOn": true, "payLaterOn": true, "payNote": "Account 12-34" }))
        .await;
    w.product("Mug", "MUG", "100", 50).await;
    w
}

#[tokio::test]
async fn a_code_opens_one_session() {
    let w = open_shop().await;
    let (s, _) = w
        .form("/account/code", json!({ "email": "a@example.com" }))
        .await;
    assert_eq!(s, NOT_FOUND, "the shop has no accounts");
    assert_eq!(w.seen("/account").await["account"], Value::Null);
    w.settings(json!({ "accountsOn": true })).await;
    assert_eq!(
        w.form("/account/code", json!({ "email": "asha" })).await.0,
        INVALID
    );
    let robot = json!({ "email": "r@example.com", "website": "x" });
    assert_eq!(w.sent("/account/code", robot).await["ticket"], "");

    let (ticket, code) = w.code("Asha@Example.com").await;
    let notices = w.list("notices").await;
    let kept = notices.last().unwrap();
    assert_eq!(kept["kind"], "code");
    assert!(
        !kept["body"].as_str().unwrap().contains(&code),
        "no code is kept"
    );
    let codes = w.h.records.db.collection::<Document>("_shop_codes");
    let stored = format!("{:?}", codes.find_one(doc! {}).await.unwrap().unwrap());
    assert!(
        !stored.contains(&code) && !stored.contains(&ticket),
        "only hashes"
    );

    // A wrong code, a wrong ticket, then the right one: once.
    let verify = |t: &str, c: &str| json!({ "ticket": t, "code": c });
    let wrong = if code == "111111" { "222222" } else { "111111" };
    let (s, v) = w.form("/account/verify", verify(&ticket, wrong)).await;
    assert_eq!((s, v["fields"]["code"].is_string()), (INVALID, true));
    assert_eq!(
        w.form("/account/verify", verify("other", &code)).await.0,
        INVALID
    );
    let both = futures::future::join_all(
        (0..2).map(|_| w.form("/account/verify", verify(&ticket, &code))),
    )
    .await;
    assert_eq!(both.iter().filter(|(s, _)| *s == OK).count(), 1, "{both:?}");
    assert_eq!(
        w.form("/account/verify", verify(&ticket, &code)).await.0,
        INVALID
    );

    // Five tries and the code is gone, also for who knows it.
    let (ticket, code) = w.code("asha@example.com").await;
    let wrong = if code == "111111" { "222222" } else { "111111" };
    for _ in 0..5 {
        assert_eq!(
            w.form("/account/verify", verify(&ticket, wrong)).await.0,
            INVALID
        );
    }
    assert_eq!(
        w.form("/account/verify", verify(&ticket, &code)).await.0,
        INVALID
    );

    // Ten minutes, and five codes an hour for one address.
    let (ticket, code) = w.code("asha@example.com").await;
    let past = DateTime::from_millis(DateTime::now().timestamp_millis() - 1);
    codes
        .update_many(doc! {}, doc! { "$set": { "expiresAt": past } })
        .await
        .unwrap();
    assert_eq!(
        w.form("/account/verify", verify(&ticket, &code)).await.0,
        INVALID
    );
    for _ in 0..2 {
        w.code("asha@example.com").await;
    }
    let (s, _) = w
        .form("/account/code", json!({ "email": "asha@example.com" }))
        .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    w.h.drop().await;
}

#[tokio::test]
async fn a_password_is_set_with_a_code_and_ends_other_sessions() {
    let w = shop_with_accounts().await;
    let form = |email: &str, password: &str| json!({ "email": email, "password": password });
    let (asha, me) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    assert_eq!(me["password"], json!(false));

    // Without a password, and for somebody the shop does not know: the same answer.
    let (s, no_password) = w
        .form(
            "/account/password",
            form("asha@example.com", "blue horse table"),
        )
        .await;
    assert_eq!(s, INVALID);
    let (s, unknown) = w
        .form(
            "/account/password",
            form("nobody@example.com", "blue horse table"),
        )
        .await;
    assert_eq!((s, &unknown), (INVALID, &no_password));
    assert_eq!(
        w.form("/account/password", form("asha", "x")).await.0,
        INVALID
    );

    // One that is easy to guess is refused, and the code still counts.
    let (ticket, code) = w.code("asha@example.com").await;
    let mut set = json!({ "ticket": ticket, "code": code, "password": "short" });
    let (s, v) = w.form("/account/verify", set.clone()).await;
    assert_eq!((s, v["fields"]["password"].is_string()), (INVALID, true));
    set["password"] = json!("blue horse table");
    let v = w.sent("/account/verify", set).await;
    assert_eq!(v["account"]["password"], json!(true));
    assert_eq!(
        w.shopper(&asha, "/account", None).await["account"],
        Value::Null,
        "the session from before is over"
    );
    let news = w.letter("code", "asha@example.com").await;
    assert!(
        news.contains("new password") && !news.contains("blue horse"),
        "{news}"
    );
    let rows = w.h.records.db.collection::<Document>("_shop_passwords");
    let row = format!("{:?}", rows.find_one(doc! {}).await.unwrap().unwrap());
    assert!(!row.contains("blue horse"), "only a hash: {row}");

    // It opens a session of this shop only, and only as it was typed.
    let (s, v) = w
        .form(
            "/account/password",
            form("asha@example.com", "blue horse tablet"),
        )
        .await;
    assert_eq!((s, &v), (INVALID, &no_password));
    let path = format!("/api/public/shop/{ORG}/account/password");
    let body = Body::from(form(" Asha@Example.com", "blue horse table").to_string());
    let kind = Some("application/json");
    let res = w.h.raw(Method::POST, &path, body, kind, None).await;
    assert_eq!(res.status(), OK);
    let line = res.headers()["set-cookie"].to_str().unwrap().to_owned();
    assert!(line.contains("HttpOnly") && line.contains("Path=/api/public/shop/acme;"));
    let cookie = line.split(';').next().unwrap();
    let me = w.shopper(cookie, "/account", None).await;
    assert_eq!(me["account"]["name"], "Asha");

    // Ten tries an hour for an address, whether the shop knows it or not; the right one does not count after that either.
    for email in ["asha@example.com", "nobody@example.com"] {
        for _ in 0..10 {
            w.form("/account/password", form(email, "not this one"))
                .await;
        }
        let (s, _) = w
            .form("/account/password", form(email, "blue horse table"))
            .await;
        assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{email}");
    }
    let tries =
        w.h.records
            .db
            .collection::<Document>("_shop_password_tries");
    let past = DateTime::from_millis(DateTime::now().timestamp_millis() - 1);
    tries
        .update_many(doc! {}, doc! { "$set": { "until": past } })
        .await
        .unwrap();
    w.sent(
        "/account/password",
        form("asha@example.com", "blue horse table"),
    )
    .await;

    // It belongs to the address it was set for, and goes with the customer.
    let id = w.customer("asha@example.com").await;
    let path = format!("/customers/{id}");
    let other = json!({ "values": { "email": "new@example.com" } });
    let (s, _) = w.call(&w.member, Method::PUT, &path, Some(other)).await;
    assert_eq!(s, OK);
    let (s, _) = w
        .form(
            "/account/password",
            form("new@example.com", "blue horse table"),
        )
        .await;
    assert_eq!(s, INVALID);
    let (s, v) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert!(s.is_success(), "{v}");
    assert_eq!(rows.count_documents(doc! {}).await.unwrap(), 0);

    w.settings(json!({ "accountsOn": false })).await;
    let (s, _) = w
        .form(
            "/account/password",
            form("new@example.com", "blue horse table"),
        )
        .await;
    assert_eq!(s, NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn shoppers_look_after_their_account() {
    let w = shop_with_accounts().await;
    // Asha ordered as a guest before she signed in; Bela is somebody else.
    let first = w.sent("/orders", checkout(&key(1), &[("MUG", 1)])).await["number"].clone();
    let (asha, me) = w
        .signed("asha@example.com", json!({ "name": "Nobody" }))
        .await;
    assert_eq!(
        (&me["name"], &me["credit"]),
        (&json!("Asha Rao"), &json!(0)),
        "the same customer"
    );
    let (bela, me) = w.signed("bela@example.com", json!({})).await;
    assert_eq!(me["name"], "bela");
    let mine = w.shopper(&asha, "/account/orders", None).await;
    assert_eq!(
        (&mine["total"], &mine["items"][0]["number"]),
        (&json!(1), &first)
    );
    assert_eq!(w.shopper(&bela, "/account/orders", None).await["total"], 0);
    let proof = json!({ "order": first });
    let v = w.shopper(&asha, "/orders/find", Some(proof.clone())).await;
    assert_eq!(
        (&v["full"], &v["delivery"]["city"]),
        (&json!(true), &json!("Pune"))
    );
    let (s, _) = w
        .as_shopper(&bela, "/orders/find", Some(proof.clone()))
        .await;
    assert_eq!(s, NOT_FOUND);
    let cancel = json!({ "proof": proof });
    assert_eq!(
        w.as_shopper(&bela, "/orders/cancel", Some(cancel.clone()))
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(
        w.shopper(&asha, "/orders/cancel", Some(cancel)).await["status"],
        "cancelled"
    );

    // The profile and the address book.
    let who = json!({ "name": "Asha R", "phone": "+91 90000 00000", "marketing": true });
    let v = w.shopper(&asha, "/account/profile", Some(who)).await;
    assert_eq!(
        (&v["account"]["name"], &v["account"]["marketing"]),
        (&json!("Asha R"), &json!(true))
    );
    let (s, v) = w
        .as_shopper(&asha, "/account/profile", Some(json!({ "name": " " })))
        .await;
    assert_eq!((s, v["fields"]["name"].is_string()), (INVALID, true));
    let home = |line: &str, main: bool| json!({ "label": "Home", "main": main, "address": { "line1": line, "city": "Pune", "country": "India" } });
    w.shopper(&asha, "/account/addresses", Some(home("1 A", false)))
        .await;
    let v = w
        .shopper(&asha, "/account/addresses", Some(home("2 B", true)))
        .await;
    let book = v["account"]["addresses"].as_array().unwrap().clone();
    assert_eq!((book.len(), &book[1]["main"]), (2, &json!(true)));
    let id = w.customer("asha@example.com").await;
    assert_eq!(w.values("customers", &id).await["line1"], "2 B");
    assert_eq!(
        w.get(&format!("/customers/{id}")).await["addresses"][0]["label"],
        "Home"
    );
    let (s, _) = w
        .as_shopper(
            &asha,
            "/account/addresses",
            Some(json!({ "address": { "line1": "x" } })),
        )
        .await;
    assert_eq!(s, INVALID);
    let gone = json!({ "id": book[1]["id"] });
    let v = w
        .shopper(&asha, "/account/addresses/delete", Some(gone))
        .await;
    assert_eq!(v["account"]["addresses"][0]["main"], json!(true));

    // Without a session, with another shop's, after the shop changed the email, and signed out: nothing.
    for path in ["/account/orders", "/account/returns", "/account/credit"] {
        assert_eq!(w.visit(path).await.0, StatusCode::UNAUTHORIZED, "{path}");
    }
    let staff = format!("dashapp_sso={}", w.owner);
    assert_eq!(
        w.as_shopper(&staff, "/account/orders", None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let path = format!("/api/o/{ORG}/shop/customers");
    let headers = [("cookie", asha.as_str())];
    let (s, _) =
        w.h.call_with(Method::GET, &path, None, None, &headers)
            .await;
    assert!(!s.is_success(), "no shopper is staff");
    let path = format!("/customers/{id}");
    let other = json!({ "values": { "email": "new@example.com" } });
    let (s, _) = w.call(&w.member, Method::PUT, &path, Some(other)).await;
    assert_eq!(s, OK);
    assert_eq!(
        w.shopper(&asha, "/account", None).await["account"],
        Value::Null
    );
    let (second, _) = w.signed("bela@example.com", json!({})).await;
    w.shopper(&second, "/account/sign-out", Some(json!({})))
        .await;
    assert_eq!(
        w.shopper(&second, "/account", None).await["account"],
        Value::Null
    );
    assert_eq!(
        w.shopper(&bela, "/account", None).await["account"]["name"],
        "bela"
    );
    w.shopper(
        &bela,
        "/account/sign-out",
        Some(json!({ "everywhere": true })),
    )
    .await;
    assert_eq!(
        w.shopper(&bela, "/account", None).await["account"],
        Value::Null
    );
    w.h.drop().await;
}

#[tokio::test]
async fn guests_can_be_asked_to_sign_in() {
    let w = shop_with_accounts().await;
    w.settings(json!({ "guestCheckout": false })).await;
    let (s, _) = w.form("/orders", checkout(&key(1), &[("MUG", 1)])).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (asha, _) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    let mut order = checkout(&key(1), &[("MUG", 1)]);
    order["email"] = json!("somebody@example.com");
    order["saveAddress"] = json!(true);
    w.shopper(&asha, "/orders", Some(order)).await;
    let o = &w.list("orders").await[0];
    assert_eq!(
        o["email"], "asha@example.com",
        "the address that was proved"
    );
    let v = w.shopper(&asha, "/account", None).await;
    assert_eq!(
        v["account"]["addresses"][0]["address"]["line1"],
        "1 High Street"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn store_credit_is_given_spent_and_given_back() {
    let w = shop_with_accounts().await;
    let (asha, _) = w
        .signed("asha@example.com", json!({ "name": "Asha" }))
        .await;
    let id = w.customer("asha@example.com").await;
    let give =
        |amount: Value, note: &str| json!({ "customer": id, "amount": amount, "note": note });
    assert_eq!(w.post("/credit", give(json!(5), "x")).await.0, FORBIDDEN);
    for (body, field) in [
        (give(json!(0), "x"), "amount"),
        (give(json!(5), " "), "note"),
        (
            json!({ "customer": id, "amount": 5, "note": "x", "until": "2020-01-01" }),
            "until",
        ),
        (
            json!({ "customer": id, "amount": 5, "note": "x", "take": true }),
            "credit",
        ),
    ] {
        let (s, v) = w.call(&w.owner, Method::POST, "/credit", Some(body)).await;
        assert!(
            s == INVALID && v["fields"][field].is_string(),
            "{field}: {v}"
        );
    }
    let v = w.managed("/credit", give(json!(80.5), "Sorry")).await;
    assert_eq!(v["credit"], 80.5);
    let take = json!({ "customer": id, "amount": 0.5, "note": "Typo", "take": true });
    assert_eq!(w.managed("/credit", take).await["credit"], 80);
    let refusal = w
        .call(&w.owner, Method::DELETE, &format!("/customers/{id}"), None)
        .await;
    assert_eq!(refusal.0, CONFLICT);

    // The cart: 80 of 100 by credit, the rest at the door.
    let cart = |credit: bool, n: i64| json!({ "lines": [{ "variant": "MUG", "quantity": n }], "credit": credit, "pay": "delivery" });
    let v = w.shopper(&asha, "/cart", Some(cart(true, 1))).await;
    assert_eq!(
        (&v["credit"], &v["creditUsed"], &v["due"]),
        (&json!(80), &json!(80), &json!(20))
    );
    let v = w.shopper(&asha, "/cart", Some(cart(false, 1))).await;
    assert_eq!((&v["creditUsed"], &v["due"]), (&json!(0), &json!(100)));
    assert_eq!(
        w.sent("/cart", cart(true, 1)).await["credit"],
        0,
        "nobody's credit"
    );
    let order = |n: usize| {
        let mut b = checkout(&key(n), &[("MUG", 1)]);
        b["credit"] = json!(true);
        b
    };
    let mut stale = order(1);
    stale["due"] = json!(10);
    assert_eq!(
        w.as_shopper(&asha, "/orders", Some(stale)).await.0,
        CONFLICT
    );
    // Two checkouts at once: the credit is spent once.
    let both =
        futures::future::join_all((1..=2).map(|n| w.as_shopper(&asha, "/orders", Some(order(n)))))
            .await;
    let dues: Vec<&Value> = both
        .iter()
        .filter(|(s, _)| *s == OK)
        .map(|(_, v)| &v["due"])
        .collect();
    assert_eq!(
        dues.iter().filter(|d| ***d == json!(20)).count(),
        1,
        "{both:?}"
    );
    assert!(
        dues.iter().all(|d| **d == json!(20) || **d == json!(100)),
        "{both:?}"
    );
    let v = w.shopper(&asha, "/account/credit", None).await;
    assert_eq!(
        (&v["credit"], &v["items"][0]["amount"]),
        (&json!(0), &json!(-80))
    );
    assert!(!v.to_string().contains("olga"), "no names of staff");

    // Money can come back, credit comes back as credit.
    let all = w.h.records.all(ORG, "orders", &Map::new()).await.unwrap();
    let paid = all
        .iter()
        .find(|o| o.values["paid"] == json!(80.0))
        .unwrap();
    let o = w.get(&format!("/orders/{}", paid.id)).await;
    assert_eq!(
        (&o["creditUsed"], &o["refundableMoney"], &o["refundable"]),
        (&json!(80), &json!(0), &json!(80))
    );
    let refunds = format!("/orders/{}/refunds", paid.id);
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            &refunds,
            Some(json!({ "method": "cash" })),
        )
        .await;
    assert!(s == INVALID && v["fields"]["method"].is_string(), "{v}");
    let back = json!({ "method": "store-credit", "amount": 30 });
    w.managed(&refunds, back).await;
    w.done(&format!("/orders/{}/cancel", paid.id), json!({}))
        .await;
    let shown = w.get(&format!("/customers/{id}")).await;
    assert_eq!(shown["credit"], 80, "{}", shown["creditLog"]);
    let log = w.get(&format!("/credit?customer={id}")).await;
    let kinds: Vec<&str> = log["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["given-back", "refund", "used", "taken", "given"]);
    assert_eq!(
        (&log["outstanding"], &log["holders"]),
        (&json!(80), &json!(1))
    );
    assert_eq!(w.get("/credit?status=used").await["total"], 1);
    let money: i64 = w
        .list("payments")
        .await
        .iter()
        .filter(|p| p["method"] == "store-credit")
        .count()
        .try_into()
        .unwrap();
    assert_eq!(money, 3);

    // An order that is all credit needs no other way to pay.
    w.credit(&id, "40").await;
    let mut free = order(3);
    free["pay"] = json!("open");
    let v = w.shopper(&asha, "/orders", Some(free)).await;
    assert_eq!(v["due"], 0);
    let last = w
        .list("orders")
        .await
        .into_iter()
        .find(|o| o["number"] == v["number"])
        .unwrap();
    assert_eq!(
        (&last["status"], &last["payOnDelivery"]),
        (&json!("paid"), &json!(false))
    );
    assert_eq!(w.get(&format!("/customers/{id}")).await["credit"], 20);
    // Staff use it too, at most what there is.
    let desk = |credit: i64| json!({ "customer": id, "lines": [{ "variant": "MUG", "quantity": 1 }], "credit": credit, "payment": { "method": "cash" } });
    w.refused("/orders", desk(30), INVALID, "credit").await;
    let o = w.done("/orders", desk(20)).await;
    assert_eq!(
        (&o["record"]["values"]["status"], &o["creditUsed"]),
        (&json!("paid"), &json!(20))
    );
    let wrong = json!({ "name": "X", "lines": [{ "variant": "MUG", "quantity": 1 }], "payment": { "method": "store-credit" } });
    w.refused("/orders", wrong, INVALID, "method").await;
    let nobody =
        json!({ "name": "X", "lines": [{ "variant": "MUG", "quantity": 1 }], "credit": 5 });
    w.refused("/orders", nobody, INVALID, "credit").await;
    w.h.drop().await;
}

#[tokio::test]
async fn credit_pays_open_orders_and_runs_out() {
    let w = shop_with_accounts().await;
    let o = w.order(&[("MUG", 1)], false).await;
    let id = w.customer("asha@example.com").await;
    let until = crate::util::day_in(5);
    let some = json!({ "customer": id, "amount": 30, "note": "x", "until": until });
    w.managed("/credit", some).await;
    w.credit(&id, "25").await;
    let path = format!("/orders/{}/payments", id_of(&o));
    let pay = |amount: i64| json!({ "method": "store-credit", "amount": amount });
    w.refused(&path, pay(60), INVALID, "credit").await;
    // The credit that ends first goes first.
    let v = w.done(&path, pay(40)).await;
    assert_eq!(
        (&v["creditUsed"], &v["record"]["values"]["due"]),
        (&json!(40), &json!(60.0))
    );
    assert_eq!(w.values("customers", &id).await["credit"], 15.0);
    let some = json!({ "customer": id, "amount": 10, "note": "x", "until": until });
    w.managed("/credit", some).await;
    let yesterday = crate::util::day_in(-1);
    let coll = w.h.records.coll("customers");
    let change = doc! { "$set": { "detail.lots.$[l].until": &yesterday } };
    coll.update_many(doc! {}, change)
        .array_filters([doc! { "l.until": { "$type": "string" } }])
        .await
        .unwrap();
    assert_eq!(
        w.get(&format!("/customers/{id}")).await["credit"],
        15,
        "not usable any more"
    );
    crate::credit::sweep(w.h.records.clone()).await.unwrap();
    crate::credit::sweep(w.h.records.clone()).await.unwrap();
    let log = w.get("/credit?status=expired").await;
    assert_eq!(
        (&log["total"], &log["items"][0]["amount"]),
        (&json!(1), &json!(-10))
    );
    assert_eq!(log["outstanding"], 15);
    // A return asked for as store credit, and one order without a customer.
    let o = w.delivered(&[("MUG", 1)]).await;
    let back = json!({ "order": id_of(&o), "lines": [{ "variant": "MUG", "quantity": 1 }], "toCredit": true });
    let r = w.done("/returns", back).await;
    assert_eq!(r["toCredit"], json!(true));
    for status in ["approved", "received"] {
        w.done(
            &format!("/returns/{}/status", id_of(&r)),
            json!({ "status": status }),
        )
        .await;
    }
    w.managed(
        &format!("/returns/{}/refund", id_of(&r)),
        json!({ "method": "store-credit" }),
    )
    .await;
    assert_eq!(w.values("customers", &id).await["credit"], 115.0);
    let walk =
        json!({ "lines": [{ "variant": "MUG", "quantity": 1 }], "payment": { "method": "cash" } });
    let o = w.done("/orders", walk).await;
    let path = format!("/orders/{}/refunds", id_of(&o));
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            &path,
            Some(json!({ "method": "store-credit" })),
        )
        .await;
    assert!(s == INVALID && v["fields"]["method"].is_string(), "{v}");
    let (s, _) = w.call(&w.other, Method::GET, "/credit", None).await;
    assert_ne!(s, OK);
    w.h.drop().await;
}

/// A shopper sees the returns of their own orders, and nobody else's.
#[tokio::test]
async fn shoppers_see_the_returns_of_their_own_orders() {
    let w = shop_with_accounts().await;
    let (asha, _) = w.signed("asha@example.com", json!({})).await;
    let (bela, _) = w.signed("bela@example.com", json!({})).await;
    let order = w.delivered(&[("MUG", 2)]).await;
    let ask = json!({ "order": id_of(&order), "why": "damaged", "lines": [{ "variant": "MUG", "quantity": 1 }] });
    w.done("/returns", ask).await;
    let mine = w.shopper(&asha, "/account/returns", None).await;
    let one = &mine["items"][0];
    assert_eq!(
        (&mine["total"], &one["orderNumber"], &one["status"]),
        (
            &json!(1),
            &order["record"]["values"]["number"],
            &json!("requested")
        ),
        "{mine}"
    );
    assert!(one["openedAt"].is_string(), "{one}");
    assert_eq!(w.shopper(&bela, "/account/returns", None).await["total"], 0);
    w.h.drop().await;
}
