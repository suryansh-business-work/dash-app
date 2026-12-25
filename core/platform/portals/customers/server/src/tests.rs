//! The portal as the other portals, its team, its owners, its customers and AI apps use it, against a real MongoDB.

use crate::kit::{Get, now_ms, stamp};
use crate::{Customers, DEFINITION, public};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::customer::HEADER;
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

mod own;

pub(crate) const ORG: &str = "acme";
pub(crate) const BOSS: &str = "owner@acme.test";
pub(crate) const HAND: &str = "desk@acme.test";

pub(crate) type Said = (StatusCode, Value);

pub(crate) fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

pub(crate) fn id(v: &Value) -> String {
    v["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no id in {v}"))
        .to_owned()
}

/// The problem with one field of a 422.
pub(crate) fn field(said: &Said, name: &str) -> String {
    assert_eq!(said.0, 422, "{}", said.1);
    said.1["fields"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no {name} in {}", said.1))
        .to_owned()
}

/// `n` days from today (UTC, the zone of an organization that set none).
pub(crate) fn day(n: i64) -> String {
    add_days(&stamp(now_ms())[..10], n)
}

pub(crate) struct World {
    pub(crate) h: Harness,
}

impl World {
    pub(crate) async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Customers))).await;
        h.send(org_event(ORG, 1, "Acme")).await;
        h.send(org_event("other", 1, "Other")).await;
        h.send(member_event(ORG, BOSS, "owner", &["customers"], 1))
            .await;
        h.send(member_event(ORG, HAND, "member", &["customers"], 1))
            .await;
        Self { h }
    }

    pub(crate) async fn call(&self, who: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call(
                method,
                &format!("/api/o/{ORG}/{path}"),
                body,
                Some(&sso(who, false)),
            )
            .await
    }

    pub(crate) async fn post(&self, who: &str, path: &str, body: Value) -> Said {
        self.call(who, Method::POST, &format!("customers/{path}"), body)
            .await
    }

    pub(crate) async fn get(&self, who: &str, path: &str) -> Said {
        self.call(who, Method::GET, &format!("customers/{path}"), json!({}))
            .await
    }

    pub(crate) async fn save(&self, module: &str, v: Value) -> Said {
        self.call(
            BOSS,
            Method::POST,
            &format!("m/{module}"),
            json!({ "values": v }),
        )
        .await
    }

    pub(crate) async fn rules(&self, more: Value) {
        let mut rules = ok(self.get(BOSS, "settings").await);
        for (k, v) in more.as_object().unwrap() {
            rules[k] = v.clone();
        }
        ok(self
            .call(BOSS, Method::PUT, "customers/settings", rules)
            .await);
    }

    /// Records of a module, the oldest first.
    pub(crate) async fn all(&self, module: &str) -> Vec<RecordView> {
        let mut rows = self
            .h
            .records
            .db
            .collection::<Document>(module)
            .find(doc! { "orgId": ORG, "deletedAt": null })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap();
        let mut out = vec![];
        while rows.advance().await.unwrap() {
            out.push(RecordView::from_doc(&rows.deserialize_current().unwrap()));
        }
        out
    }

    pub(crate) async fn tell(&self, kind: &str, id: &str, v: Value) {
        let data = json!({ "id": id, "title": "x", "values": v, "changed": [], "source": null });
        let from = kind.split('.').next().unwrap();
        self.h
            .send(Envelope::new(kind, from, ORG, "system", 0, data))
            .await;
    }

    pub(crate) async fn sale(&self, id: &str, phone: &str, total: f64, status: &str) {
        let v = json!({ "number": id, "customerName": "Ida Moe", "customerPhone": phone, "total": total, "status": status, "soldAt": stamp(now_ms()) });
        self.tell("pos.sales.updated", id, v).await;
    }

    pub(crate) async fn app(&self, method: Method, path: &str, body: Value, key: &str) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call_with(
                method,
                &format!("/api/public/customers/{ORG}{path}"),
                body,
                None,
                &[(HEADER, key)],
            )
            .await
    }

    /// The newest code that was sent.
    pub(crate) async fn code(&self) -> String {
        let all = self.all("notices").await;
        let last = all.iter().rfind(|n| n.s("kind") == "code").expect("a code");
        last.s("body")[..6].to_owned()
    }

    pub(crate) async fn sign_in(&self, phone: &str, name: &str) -> Value {
        ok(self
            .app(Method::POST, "/code", json!({ "phone": phone }), "")
            .await);
        let code = self.code().await;
        ok(self.app(Method::POST, "/verify", json!({ "phone": phone, "code": code, "name": name, "app": "Acme", "device": "Pixel" }), "").await)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_phone_is_one_customer_with_one_timeline() {
    let w = World::new().await;
    w.tell(
        "salon.clients.created",
        "c1",
        json!({ "name": "Ida Moe", "phone": "+91 98765 43210" }),
    )
    .await;
    w.sale("s1", "098765-43210", 500.0, "completed").await;
    w.sale("s1", "098765-43210", 500.0, "completed").await;
    w.tell("laundry.orders.created", "l1", json!({ "number": "L1", "customerName": "I. Moe", "phone": "9876543210", "email": "Ida@X.test", "total": 300, "status": "received" })).await;
    let all = w.all("customers").await;
    assert_eq!(all.len(), 1, "{all:?}");
    let ida = &all[0];
    assert_eq!((ida.s("name"), ida.s("email")), ("Ida Moe", "ida@x.test"));
    assert_eq!(
        (ida.f("visits"), ida.f("spent")),
        (1.0, 500.0),
        "a laundry order counts when it is delivered"
    );
    assert_eq!(ida.list("portals"), ["laundry", "pos", "salon"]);
    w.tell(
        "laundry.orders.updated",
        "l1",
        json!({ "number": "L1", "phone": "9876543210", "total": 300, "status": "delivered" }),
    )
    .await;
    w.tell("pos.sales.updated", "s1", json!({ "number": "s1", "customerPhone": "9876543210", "total": 500, "refunded": 100, "status": "partly-refunded" })).await;
    let page = ok(w.get(HAND, &format!("people/{}", ida.id)).await);
    assert_eq!(page["activity"].as_array().unwrap().len(), 3);
    assert_eq!(
        (
            page["customer"]["values"]["visits"].as_f64(),
            page["customer"]["values"]["spent"].as_f64()
        ),
        (Some(2.0), Some(700.0))
    );

    // Known only by email, then found again by it; someone with another phone is someone else.
    w.tell("ecomm.orders.created", "o1", json!({ "number": "E1", "customerName": "Ben", "email": "ben@x.test", "total": 90, "status": "paid" })).await;
    w.tell("ecomm.orders.created", "o2", json!({ "number": "E2", "customerName": "Ben Roy", "email": "ben@x.test", "phone": "9000000001", "total": 10, "status": "paid" })).await;
    w.tell("ecomm.orders.created", "o3", json!({ "number": "E3", "customerName": "Bea", "email": "ben@x.test", "phone": "9000000002", "total": 10, "status": "pending" })).await;
    let all = w.all("customers").await;
    assert_eq!(
        all.iter().map(|c| c.s("name")).collect::<Vec<_>>(),
        ["Ida Moe", "Ben", "Bea"]
    );
    assert_eq!(all[1].f("spent"), 100.0);
    // Nobody can be told from these.
    w.tell(
        "ecomm.orders.created",
        "o4",
        json!({ "number": "E4", "total": 10, "status": "paid" }),
    )
    .await;
    w.tell("ecomm.orders.created", "o5", json!({ "number": "E5", "phone": "9000000009", "total": 10, "status": "paid", "test": true })).await;
    assert_eq!(w.all("customers").await.len(), 3);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_team_edits_customers_but_not_what_is_counted() {
    let w = World::new().await;
    let made = ok(w
        .save(
            "customers",
            json!({ "name": "Ida", "phone": "9876543210", "points": 900, "spent": 5 }),
        )
        .await);
    assert_eq!(
        (
            made["values"]["points"].as_f64(),
            made["values"]["spent"].as_f64()
        ),
        (Some(0.0), Some(0.0))
    );
    assert!(
        field(
            &w.save(
                "customers",
                json!({ "name": "Ada", "phone": "+91 98765 43210" })
            )
            .await,
            "phone"
        )
        .contains("belongs to Ida")
    );
    field(
        &w.save("customers", json!({ "name": "Ada" })).await,
        "phone",
    );
    field(
        &w.save("customers", json!({ "name": "Ada", "phone": "+91 123" }))
            .await,
        "phone",
    );
    let one = format!("m/customers/{}", id(&made));
    let edit = json!({ "values": { "name": "Ida Moe", "phone": "9876543210", "tags": ["vip"], "visits": 7 }, "version": 1 });
    let after = ok(w.call(HAND, Method::PUT, &one, edit).await);
    assert_eq!(
        (
            after["values"]["name"].as_str(),
            after["values"]["visits"].as_f64()
        ),
        (Some("Ida Moe"), Some(0.0))
    );
    ok(w.call(BOSS, Method::DELETE, &one, json!({})).await);
    ok(
        w.save("customers", json!({ "name": "Ada", "phone": "9876543210" }))
            .await,
    );
    assert_eq!(
        w.call(BOSS, Method::POST, &format!("{one}/restore"), json!({}))
            .await
            .0,
        409
    );
    field(
        &w.save(
            "rewards",
            json!({ "name": "Cake", "points": 0, "days": 30 }),
        )
        .await,
        "points",
    );
    field(
        &w.save("segments", json!({ "name": "S", "minVisits": -1 }))
            .await,
        "minVisits",
    );

    let ada = w.all("customers").await.remove(0).id;
    ok(w.post(
        HAND,
        &format!("people/{ada}/notes"),
        json!({ "text": "Likes tea" }),
    )
    .await);
    field(
        &w.post(HAND, &format!("people/{ada}/notes"), json!({ "text": " " }))
            .await,
        "text",
    );
    let page = ok(w.get(HAND, &format!("people/{ada}")).await);
    assert_eq!(page["activity"][0]["values"]["kind"], "note");
    assert_eq!(w.get(HAND, "people/nobody").await.0, 404);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sales_earn_points_and_refunds_take_them_back() {
    let w = World::new().await;
    w.sale("s0", "9876543210", 1000.0, "completed").await;
    assert!(w.all("points").await.is_empty(), "loyalty is off at first");
    w.rules(json!({ "loyaltyOn": true, "spendPerPoint": 100, "expireDays": 30 }))
        .await;
    w.sale("s1", "9876543210", 1050.0, "completed").await;
    w.sale("s1", "9876543210", 1050.0, "completed").await;
    let ida = async || w.all("customers").await.remove(0);
    assert_eq!(ida().await.f("points"), 10.0);
    w.tell("pos.sales.updated", "s1", json!({ "number": "s1", "customerPhone": "9876543210", "total": 1050, "refunded": 600, "status": "partly-refunded" })).await;
    assert_eq!(ida().await.f("points"), 4.0);
    // The shop has points of its own.
    w.tell(
        "ecomm.orders.created",
        "o1",
        json!({ "number": "E1", "phone": "9876543210", "total": 5000, "status": "paid" }),
    )
    .await;
    assert_eq!(ida().await.f("points"), 4.0);

    let who = ida().await.id;
    let give = |n: i64, why: &str| json!({ "points": n, "reason": why });
    let path = format!("people/{who}/points");
    assert_eq!(w.post(HAND, &path, give(5, "Sorry")).await.0, 403);
    field(&w.post(BOSS, &path, give(0, "Sorry")).await, "points");
    field(&w.post(BOSS, &path, give(5, "")).await, "reason");
    field(&w.post(BOSS, &path, give(-5, "Oops")).await, "points");
    ok(w.post(BOSS, &path, give(100, "Sorry")).await);
    assert_eq!(
        ok(w.post(BOSS, &path, give(-1, "Oops")).await)["values"]["points"],
        103.0
    );
    assert!(
        w.all("notices").await[0]
            .s("body")
            .contains("100 points: Sorry")
    );

    // Taken from what ends first.
    let reward = id(&ok(w
        .save(
            "rewards",
            json!({ "name": "Free tea", "points": 50, "days": 7 }),
        )
        .await));
    let off = id(&ok(w
        .save(
            "rewards",
            json!({ "name": "Old", "points": 1, "days": 7, "active": false }),
        )
        .await));
    let dear = id(&ok(w
        .save(
            "rewards",
            json!({ "name": "Car", "points": 5000, "days": 7 }),
        )
        .await));
    let take = format!("people/{who}/rewards");
    field(
        &w.post(HAND, &take, json!({ "reward": off })).await,
        "reward",
    );
    assert_eq!(w.post(HAND, &take, json!({ "reward": dear })).await.0, 409);
    let voucher = ok(w.post(HAND, &take, json!({ "reward": reward })).await);
    let code = voucher["values"]["code"].as_str().unwrap().to_owned();
    assert_eq!(ida().await.f("points"), 53.0);
    assert_eq!(
        w.post(
            HAND,
            &format!("vouchers/{code}"),
            json!({ "status": "cancelled" })
        )
        .await
        .0,
        403
    );
    field(
        &w.post(
            HAND,
            &format!("vouchers/{code}"),
            json!({ "status": "eaten" }),
        )
        .await,
        "status",
    );
    field(
        &w.post(HAND, "vouchers/NOPE", json!({ "status": "used" }))
            .await,
        "code",
    );
    ok(w.post(
        HAND,
        &format!("vouchers/{}", code.to_lowercase()),
        json!({ "status": "used" }),
    )
    .await);
    assert_eq!(
        w.post(
            HAND,
            &format!("vouchers/{code}"),
            json!({ "status": "used" })
        )
        .await
        .0,
        409
    );
    let second = ok(w.post(HAND, &take, json!({ "reward": reward })).await);
    let code = second["values"]["code"].as_str().unwrap().to_owned();
    ok(w.post(
        BOSS,
        &format!("vouchers/{code}"),
        json!({ "status": "cancelled" }),
    )
    .await);
    assert_eq!(ida().await.f("points"), 53.0);

    // Everything ends one day.
    let db = &w.h.records.db;
    let past = doc! { "$set": { "values.expiresOn": day(-1) } };
    db.collection::<Document>("points")
        .update_many(doc! { "values.left": { "$gt": 0 } }, past)
        .await
        .unwrap();
    let third = ok(w.post(HAND, &take, json!({ "reward": reward })).await);
    db.collection::<Document>("vouchers")
        .update_one(
            doc! { "_id": id(&third) },
            doc! { "$set": { "values.until": day(-1) } },
        )
        .await
        .unwrap();
    w.h.run_schedules().await;
    assert_eq!(ida().await.f("points"), 0.0);
    let entries = w.all("points").await;
    assert_eq!(entries.last().unwrap().f("balance"), 0.0);
    assert!(entries.iter().all(|e| e.f("left") == 0.0));
    assert_eq!(
        entries.iter().map(|e| e.f("points")).sum::<f64>(),
        0.0,
        "the ledger adds up"
    );
    assert_eq!(w.all("vouchers").await.last().unwrap().s("status"), "ended");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_are_saved_by_owners() {
    let w = World::new().await;
    let rules = ok(w.get(HAND, "settings").await);
    assert_eq!(
        w.call(HAND, Method::PUT, "customers/settings", rules.clone())
            .await
            .0,
        403
    );
    for (key, v) in [
        ("spendPerPoint", json!(0)),
        ("earnIn", json!(["ecomm"])),
        ("expireDays", json!(9999)),
        ("welcomePoints", json!(999_999)),
    ] {
        let mut bad = rules.clone();
        bad[key] = v;
        field(
            &w.call(BOSS, Method::PUT, "customers/settings", bad).await,
            key,
        );
    }
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn customers_sign_in_with_their_phone() {
    let w = World::new().await;
    w.rules(json!({ "loyaltyOn": true, "welcomePoints": 20 }))
        .await;
    let reward = id(&ok(w
        .save("rewards", json!({ "name": "Tea", "points": 15, "days": 7 }))
        .await));
    assert_eq!(
        ok(w.app(Method::GET, "", json!({}), "").await)["rewards"][0]["name"],
        "Tea"
    );
    field(
        &w.app(Method::POST, "/code", json!({ "phone": "ida@x.test" }), "")
            .await,
        "phone",
    );
    let phone = "+91 98765 43210";
    ok(w.app(Method::POST, "/code", json!({ "phone": phone }), "")
        .await);
    let code = w.code().await;
    let verify = |code: &str, name: &str| json!({ "phone": phone, "code": code, "name": name });
    let wrong = if code == "000000" { "111111" } else { "000000" };
    field(
        &w.app(Method::POST, "/verify", verify(wrong, "Ida"), "")
            .await,
        "code",
    );
    field(
        &w.app(Method::POST, "/verify", verify(&code, ""), "").await,
        "name",
    );
    let said = ok(w
        .app(Method::POST, "/verify", verify(&code, "Ida Moe"), "")
        .await);
    field(
        &w.app(Method::POST, "/verify", verify(&code, "Ida Moe"), "")
            .await,
        "code",
    );
    let key = said["session"].as_str().unwrap().to_owned();
    assert_eq!(said["customer"]["points"], 20.0);

    let ida = w.all("customers").await.remove(0).id;
    ok(w.post(
        HAND,
        &format!("people/{ida}/notes"),
        json!({ "text": "Complains a lot" }),
    )
    .await);
    let me = ok(w.app(Method::GET, "/me", json!({}), &key).await);
    assert_eq!(
        me["activity"].as_array().unwrap().len(),
        1,
        "the team's notes stay with the team"
    );
    assert_eq!(me["rewards"][0]["enough"], true);
    assert_eq!(
        ok(w.app(
            Method::PUT,
            "/me",
            json!({ "birthday": "1990-05-01", "marketing": false }),
            &key
        )
        .await)["marketing"],
        false
    );
    field(
        &w.app(Method::PUT, "/me", json!({ "points": 900 }), &key)
            .await,
        "points",
    );
    let got = ok(w
        .app(
            Method::POST,
            &format!("/me/rewards/{reward}"),
            json!({}),
            &key,
        )
        .await);
    assert_eq!(got["code"].as_str().unwrap().len(), 8);
    ok(w.app(
        Method::POST,
        "/me/feedback",
        json!({ "rating": 4, "comment": "Nice", "portal": "salon" }),
        &key,
    )
    .await);
    field(
        &w.app(Method::POST, "/me/feedback", json!({ "rating": 6 }), &key)
            .await,
        "rating",
    );

    let all = json!({ "name": "Ida Moe", "email": "", "birthday": "1990-05-01", "address": "", "city": "" });
    ok(w.app(Method::PUT, "/me", all, &key).await);

    // The same as the "Profile" tab of every customer app.
    for (route, words) in [
        (
            "profile",
            &["Ida Moe", "Your points", "You need 10 more"][..],
        ),
        ("profile/edit", &["1990-05-01", "What we may send you"][..]),
        ("profile/feedback", &["4 of 5", "Nice"][..]),
        ("profile/history", &["Joined in the app", "+20", "-15"][..]),
    ] {
        let shown = ok(w
            .app(
                Method::GET,
                &format!("/me/screens/{route}"),
                json!({}),
                &key,
            )
            .await)
        .to_string();
        for word in words {
            assert!(shown.contains(word), "no {word} in {route}: {shown}");
        }
        assert!(!shown.contains("Complains"), "the team's notes stay here");
    }
    for (path, key, status) in [("profile/x", key.as_str(), 404), ("profile", "", 401)] {
        let path = format!("/me/screens/{path}");
        assert_eq!(w.app(Method::GET, &path, json!({}), key).await.0, status);
    }

    // Another organization does not know this key, and a key that was made up opens nothing.
    let other =
        w.h.call_with(
            Method::GET,
            "/api/public/customers/other/me",
            None,
            None,
            &[(HEADER, key.as_str())],
        )
        .await;
    assert_eq!(other.0, 401);
    assert_eq!(w.app(Method::GET, "/me", json!({}), "").await.0, 401);
    assert_eq!(
        w.h.call(Method::GET, "/api/public/customers/nobody", None, None)
            .await
            .0,
        404
    );

    // Signing out on one phone leaves the other signed in; the team can end that one.
    let second = w.sign_in("9876543210", "").await["session"]
        .as_str()
        .unwrap()
        .to_owned();
    ok(w.app(Method::POST, "/me/logout", json!({}), &key).await);
    assert_eq!(w.app(Method::GET, "/me", json!({}), &key).await.0, 401);
    ok(w.app(Method::GET, "/me", json!({}), &second).await);
    let open = w
        .all("sign-ins")
        .await
        .into_iter()
        .find(|s| s.s("status") == "active")
        .unwrap();
    ok(
        w.post(HAND, &format!("sign-ins/{}/end", open.id), json!({}))
            .await,
    );
    assert_eq!(w.app(Method::GET, "/me", json!({}), &second).await.0, 401);

    // Five wrong tries end a code, and five codes an hour are enough.
    ok(
        w.app(Method::POST, "/code", json!({ "phone": "9000000001" }), "")
            .await,
    );
    let code = w.code().await;
    let body = |code: &str| json!({ "phone": "9000000001", "code": code, "name": "Ben" });
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..5 {
        field(
            &w.app(Method::POST, "/verify", body(wrong), "").await,
            "code",
        );
    }
    field(
        &w.app(Method::POST, "/verify", body(&code), "").await,
        "code",
    );
    let codes = w.h.records.db.collection::<Document>(public::CODES);
    let old = doc! { "orgId": ORG, "contact": "9000000002", "at": now_ms() };
    codes.insert_many(vec![old; 5]).await.unwrap();
    assert_eq!(
        w.app(Method::POST, "/code", json!({ "phone": "9000000002" }), "")
            .await
            .0,
        429
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_proven_phone_opens_the_next_business() {
    let w = World::new().await;
    let first = w.sign_in("+91 98765 43210", "Ida Moe").await;
    let key = first["session"].as_str().unwrap();
    let ask = async |org: &str, path: &str, method: Method, body: Option<Value>, key: &str| {
        let path = format!("/api/public/customers/{org}{path}");
        let phone = [(HEADER, key), ("x-real-ip", "203.0.113.7")];
        w.h.call_with(method, &path, body, None, &phone).await
    };
    let hop = async |org: &str, from: &str, key: &str| {
        let body = json!({ "from": from, "app": "food-market", "device": "Pixel" });
        ask(org, "/hop", Method::POST, Some(body), key).await
    };
    let there = ok(hop("other", ORG, key).await);
    let new = there["session"].as_str().unwrap();
    assert_eq!(
        (
            there["customer"]["name"].as_str(),
            there["customer"]["phone"].as_str()
        ),
        (Some("Ida Moe"), Some("+919876543210"))
    );
    assert_ne!(there["customer"]["id"], first["customer"]["id"]);
    // Both go on, each only in its own business.
    assert_eq!(ask("other", "/me", Method::GET, None, new).await.0, 200);
    assert_eq!(ask(ORG, "/me", Method::GET, None, key).await.0, 200);
    assert_eq!(ask(ORG, "/me", Method::GET, None, new).await.0, 401);
    // What a business has of a customer is not opened on another's word.
    assert_eq!(
        field(&hop(ORG, "other", new).await, "code"),
        "You are a customer here already. Enter the code we send you."
    );
    assert_eq!(w.all("customers").await.len(), 1);
    // Whoever has a code of that business is the customer: the session without one ends.
    let phone = json!({ "phone": "9876543210" });
    ok(ask("other", "/code", Method::POST, Some(phone), "").await);
    let any = serde_json::Map::new();
    let sent = w.h.records.all("other", "notices", &any);
    let sent = sent.await.unwrap();
    let code = &sent
        .iter()
        .find(|n| n.s("kind") == "code")
        .unwrap()
        .s("body")[..6];
    let proof = json!({ "phone": "9876543210", "code": code });
    let proven = ok(ask("other", "/verify", Method::POST, Some(proof), "").await);
    assert_eq!(proven["customer"]["id"], there["customer"]["id"]);
    assert_eq!(ask("other", "/me", Method::GET, None, new).await.0, 401);
    let new = proven["session"].as_str().unwrap();
    // A key of another business, none, or one that ended opens nothing.
    assert_eq!(hop("other", "other", key).await.0, 401);
    assert_eq!(hop("other", ORG, "").await.0, 401);
    assert_eq!(hop("nowhere", ORG, key).await.0, 404);
    ok(w.app(Method::POST, "/me/logout", json!({}), key).await);
    assert_eq!(hop("other", ORG, key).await.0, 401);
    for _ in 0..10 {
        hop("other", "other", new).await;
    }
    assert_eq!(hop("other", "other", new).await.0, 429);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_find_people_and_message_them() {
    let w = World::new().await;
    w.sale("s1", "9000000001", 900.0, "completed").await;
    w.sale("s2", "9000000001", 200.0, "completed").await;
    w.sale("s3", "9000000002", 100.0, "completed").await;
    ok(w.save("customers", json!({ "name": "Cleo", "phone": "9000000003", "city": " Pune ", "tags": ["vip"], "birthday": format!("1990{}", &day(2)[4..]), "marketing": false })).await);
    let long_ago = json!({ "number": "s4", "customerPhone": "9000000004", "customerName": "Dev", "total": 10, "status": "completed", "soldAt": "2020-01-01T10:00:00Z" });
    w.tell("pos.sales.created", "s4", long_ago).await;
    let mut n = 0;
    let mut total = async |mut rule: Value| {
        n += 1;
        rule["name"] = json!(format!("S{n}"));
        let s = id(&ok(w.save("segments", rule).await));
        let page = ok(w.get(HAND, &format!("segments/{s}")).await);
        assert_eq!(page["segment"]["values"]["people"], page["total"]);
        page["total"].as_u64().unwrap()
    };
    assert_eq!(total(json!({})).await, 4);
    assert_eq!(total(json!({ "minVisits": 2, "minSpent": 1000 })).await, 1);
    assert_eq!(total(json!({ "seenWithin": 30 })).await, 2);
    assert_eq!(total(json!({ "notSeenFor": 30 })).await, 1);
    assert_eq!(total(json!({ "usedIn": ["pos", "salon"] })).await, 3);
    assert_eq!(total(json!({ "tag": "vip", "city": "pune" })).await, 1);
    assert_eq!(total(json!({ "birthdayWithin": 2 })).await, 0);
    assert_eq!(total(json!({ "birthdayWithin": 3 })).await, 1);
    assert_eq!(total(json!({ "minPoints": 1 })).await, 0);

    let all = w.all("segments").await.remove(0).id;
    let path = format!("segments/{all}/message");
    let offer = json!({ "subject": "Diwali", "text": "20 % off this week" });
    assert_eq!(w.post(HAND, &path, offer.clone()).await.0, 403);
    field(
        &w.post(BOSS, &path, json!({ "subject": "", "text": "x" }))
            .await,
        "subject",
    );
    field(
        &w.post(BOSS, &path, json!({ "subject": "x", "text": "" }))
            .await,
        "text",
    );
    assert_eq!(
        ok(w.post(BOSS, &path, offer.clone()).await),
        json!({ "sent": 3, "skipped": 1 })
    );
    w.rules(json!({ "notifyCustomers": false })).await;
    assert_eq!(ok(w.post(BOSS, &path, offer).await)["sent"], 0);
    ok(
        w.save("customers", json!({ "name": "Eve", "phone": "9000000005" }))
            .await,
    );
    w.h.run_schedules().await;
    assert_eq!(w.all("segments").await[0].f("people"), 5.0);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn feedback_comes_from_everywhere_and_is_answered() {
    let w = World::new().await;
    w.tell("support.tickets.updated", "t1", json!({ "subject": "Broken", "customer": "Ida", "phone": "9876543210", "status": "closed", "rating": 2, "feedback": "Slow" })).await;
    w.tell("support.tickets.updated", "t1", json!({ "subject": "Broken", "customer": "Ida", "phone": "9876543210", "status": "closed", "rating": 4, "feedback": "Better" })).await;
    w.tell(
        "ecomm.reviews.created",
        "r1",
        json!({ "reviewer": "Zed", "rating": "5", "comment": "Good" }),
    )
    .await;
    w.tell(
        "pos.orders.updated",
        "p1",
        json!({ "number": "P1", "guestName": "Ida", "guestPhone": "9876543210" }),
    )
    .await;
    let all = w.all("feedback").await;
    assert_eq!(
        all.iter()
            .map(|f| (f.s("name"), f.f("rating")))
            .collect::<Vec<_>>(),
        [("Ida", 4.0), ("Zed", 5.0)]
    );
    let ida = w.all("customers").await.remove(0);
    assert_eq!(ida.f("rating"), 4.0);
    ok(w.post(
        HAND,
        &format!("people/{}/feedback", ida.id),
        json!({ "rating": 1, "comment": "Cold tea" }),
    )
    .await);
    field(
        &w.post(
            HAND,
            &format!("people/{}/feedback", ida.id),
            json!({ "rating": 1, "about": "x".repeat(201) }),
        )
        .await,
        "about",
    );
    assert_eq!(w.all("customers").await[0].f("rating"), 2.5);
    let answer = |f: &RecordView| format!("feedback/{}/answer", f.id);
    let said = ok(w
        .post(
            HAND,
            &answer(&all[0]),
            json!({ "reply": "Sorry about that." }),
        )
        .await);
    assert_eq!(said["values"]["status"], "answered");
    assert!(
        w.all("notices").await[0]
            .s("body")
            .ends_with("Sorry about that.")
    );
    assert_eq!(
        ok(w.post(HAND, &answer(&all[1]), json!({})).await)["values"]["status"],
        "closed"
    );
    field(
        &w.post(HAND, &answer(&all[1]), json!({ "reply": "x".repeat(1001) }))
            .await,
        "reply",
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_records_of_one_person_are_joined() {
    let w = World::new().await;
    w.rules(json!({ "loyaltyOn": true })).await;
    w.sale("s1", "9000000001", 1000.0, "completed").await;
    let key = w.sign_in("9000000002", "Ida M").await["session"]
        .as_str()
        .unwrap()
        .to_owned();
    w.sale("s2", "9000000002", 500.0, "completed").await;
    let ids: Vec<String> = w
        .all("customers")
        .await
        .iter()
        .map(|c| c.id.clone())
        .collect();
    let path = format!("people/{}/merge", ids[0]);
    assert_eq!(w.post(HAND, &path, json!({ "from": ids[1] })).await.0, 403);
    assert_eq!(w.post(BOSS, &path, json!({ "from": ids[0] })).await.0, 409);
    let one = ok(w.post(BOSS, &path, json!({ "from": ids[1] })).await);
    let v = &one["values"];
    assert_eq!(
        (
            v["spent"].as_f64(),
            v["visits"].as_f64(),
            v["points"].as_f64()
        ),
        (Some(1500.0), Some(2.0), Some(15.0))
    );
    assert_eq!(w.all("customers").await.len(), 1);
    assert_eq!(
        ok(w.app(Method::GET, "/me", json!({}), &key).await)["customer"]["id"],
        json!(ids[0]),
        "the app stays signed in, as the one who is left"
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn birthdays_bring_points_once() {
    let w = World::new().await;
    ok(w.save("customers", json!({ "name": "Ida", "phone": "9876543210", "birthday": format!("1990{}", &day(0)[4..]) })).await);
    w.h.run_schedules().await;
    assert!(w.all("points").await.is_empty());
    w.rules(json!({ "birthdayPoints": 50 })).await;
    let who = portal_engine::records::Actor::person("x@y");
    for _ in 0..2 {
        crate::hear::birthdays(&w.h.records, ORG, &who)
            .await
            .unwrap();
    }
    assert_eq!(w.all("points").await.len(), 1);
    assert_eq!(w.all("notices").await[0].s("kind"), "birthday");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_apps_do_the_same_work() {
    let w = World::new().await;
    let mut mcp = w.h.mcp().await;
    let with = |mut v: Value| {
        v["org"] = json!(ORG);
        v["reason"] = json!("a test");
        v
    };
    let ask = |mut v: Value| {
        v["org"] = json!(ORG);
        v
    };
    let made = mcp
        .call(
            "customers_add",
            with(json!({ "name": "Ida", "phone": "9876543210" })),
        )
        .await
        .unwrap();
    let ida = made["customer"]["id"].clone();
    mcp.call(
        "customers_note",
        with(json!({ "id": ida, "text": "Hello" })),
    )
    .await
    .unwrap();
    mcp.call(
        "customers_points",
        with(json!({ "id": ida, "with": { "points": 60, "reason": "Hi" } })),
    )
    .await
    .unwrap();
    let reward = id(&ok(w
        .save("rewards", json!({ "name": "Tea", "points": 50, "days": 7 }))
        .await));
    let voucher = mcp
        .call(
            "customers_redeem",
            with(json!({ "id": ida, "reward": reward })),
        )
        .await
        .unwrap();
    mcp.call(
        "customers_use_voucher",
        with(json!({ "code": voucher["values"]["code"] })),
    )
    .await
    .unwrap();
    let said = mcp
        .call(
            "customers_take_feedback",
            with(json!({ "id": ida, "with": { "rating": 5 } })),
        )
        .await
        .unwrap();
    mcp.call(
        "customers_answer_feedback",
        with(json!({ "id": said["id"], "with": { "reply": "Thanks" } })),
    )
    .await
    .unwrap();
    let found = mcp
        .call("customers_find", ask(json!({ "phone": "+91 98765 43210" })))
        .await
        .unwrap();
    assert_eq!(found["customer"]["values"]["points"], 10.0);
    assert_eq!(found["vouchers"][0]["values"]["status"], "used");
    assert_eq!(
        mcp.call("customers_find", ask(json!({ "phone": "1" })))
            .await
            .unwrap()["customer"],
        Value::Null
    );
    mcp.call("customers_page", ask(json!({ "id": ida })))
        .await
        .unwrap();
    let segment = id(&ok(w.save("segments", json!({ "name": "All" })).await));
    assert_eq!(
        mcp.call("customers_segment", ask(json!({ "id": segment })))
            .await
            .unwrap()["total"],
        1
    );
    w.h.drop().await;
}
