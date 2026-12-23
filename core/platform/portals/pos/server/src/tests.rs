//! The portal as the people at the counter use it, against a real MongoDB.

use crate::{DEFINITION, Pos};
use axum::http::{Method, StatusCode};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const ORG: &str = "cafe";
const BOSS: &str = "owner@cafe.test";
const HAND: &str = "till@cafe.test";

pub(crate) type Said = (StatusCode, Value);

pub(crate) struct World {
    pub h: Harness,
    boss: String,
    hand: String,
}

/// Ids of a ready counter: a register, a manager and a cashier with PINs, two items and a tax.
pub(crate) struct Till {
    pub register: String,
    pub manager: String,
    pub cashier: String,
    pub tea: String,
    pub cake: String,
}

pub(crate) fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

impl World {
    pub(crate) async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Pos))).await;
        h.send(org_event(ORG, 1, "Corner Cafe")).await;
        h.send(member_event(ORG, BOSS, "owner", &["pos"], 1)).await;
        h.send(member_event(ORG, HAND, "member", &["pos"], 1)).await;
        Self {
            h,
            boss: sso(BOSS, false),
            hand: sso(HAND, false),
        }
    }

    pub(crate) async fn call(&self, cookie: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call(method, &format!("/api/o/{ORG}/{path}"), body, Some(cookie))
            .await
    }

    pub(crate) async fn boss(&self, method: Method, path: &str, body: Value) -> Said {
        self.call(&self.boss, method, path, body).await
    }

    pub(crate) async fn hand(&self, method: Method, path: &str, body: Value) -> Said {
        self.call(&self.hand, method, path, body).await
    }

    pub(crate) async fn post(&self, path: &str, body: Value) -> Value {
        ok(self.boss(Method::POST, path, body).await)
    }

    pub(crate) async fn get(&self, path: &str) -> Value {
        ok(self.boss(Method::GET, path, Value::Null).await)
    }

    pub(crate) async fn add(&self, module: &str, v: Value) -> String {
        let made = self
            .post(&format!("m/{module}"), json!({ "values": v }))
            .await;
        made["id"].as_str().unwrap().to_owned()
    }

    pub(crate) async fn device(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call_with(
                method,
                &format!("/api/public/pos/{ORG}/{path}"),
                body,
                None,
                &[("x-pos-device", token)],
            )
            .await
    }

    pub(crate) async fn pair(&self, code: &str) -> Said {
        self.h
            .call(
                Method::POST,
                &format!("/api/public/pos/{ORG}/pair"),
                Some(json!({ "code": code })),
                None,
            )
            .await
    }

    pub(crate) async fn till(&self) -> Till {
        let outlet = self.add("outlets", json!({ "name": "Main street" })).await;
        let register = self
            .add("registers", json!({ "name": "Till 1", "outlet": outlet }))
            .await;
        self.add(
            "taxes",
            json!({ "title": "Five percent", "name": "gst-5", "rate": 5, "inclusive": false }),
        )
        .await;
        let tea = self
            .add(
                "items",
                json!({ "name": "Tea", "sku": "T1", "price": 100, "tax": "gst-5" }),
            )
            .await;
        let cake = self
            .add(
                "items",
                json!({ "name": "Cake", "sku": "C1", "price": 250, "tax": "gst-5" }),
            )
            .await;
        let manager = self.add("staff", json!({ "name": "Mina", "role": "manager", "active": true, "email": "mina@cafe.test" })).await;
        let cashier = self
            .add(
                "staff",
                json!({ "name": "Carl", "role": "cashier", "active": true, "email": HAND }),
            )
            .await;
        self.post(
            &format!("pos/staff/{manager}/pin"),
            json!({ "pin": "2468" }),
        )
        .await;
        self.post(
            &format!("pos/staff/{cashier}/pin"),
            json!({ "pin": "1357" }),
        )
        .await;
        ok(self
            .boss(
                Method::PUT,
                "pos/settings",
                json!({ "shopName": "Corner Cafe", "discountLimit": 10, "requireShift": true }),
            )
            .await);
        Till {
            register,
            manager,
            cashier,
            tea,
            cake,
        }
    }

    pub(crate) async fn open(&self, t: &Till, cash: f64) -> Value {
        let body = json!({ "register": t.register, "staff": t.cashier, "pin": "1357", "openingCash": cash });
        self.post("pos/shifts", body).await
    }
}

fn bill(t: &Till, id: &str, pay: Value) -> Value {
    json!({
        "clientId": id, "register": t.register, "lines": [{ "item": t.tea, "qty": 2 }, { "item": t.cake, "qty": 1 }],
        "payments": [pay],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn sells_once_for_the_same_id_and_counts_the_drawer() {
    let w = World::new().await;
    let t = w.till().await;
    let not_yet = w
        .hand(
            Method::POST,
            "pos/sales",
            bill(&t, "x0", json!({ "type": "cash", "amount": 472.5 })),
        )
        .await;
    assert_eq!(not_yet.0, StatusCode::CONFLICT, "{}", not_yet.1);
    let shift = w.open(&t, 500.0).await;
    let cart = bill(
        &t,
        "x1",
        json!({ "type": "cash", "amount": 472.5, "tendered": 500 }),
    );
    let first = ok(w.hand(Method::POST, "pos/sales", cart.clone()).await);
    assert_eq!(first["values"]["total"], 472.5, "{first}");
    assert_eq!(
        (
            first["values"]["tax"].as_f64(),
            first["detail"]["change"].as_f64()
        ),
        (Some(22.5), Some(27.5))
    );
    assert_eq!(first["values"]["status"], "completed");
    let again = ok(w.hand(Method::POST, "pos/sales", cart).await);
    assert_eq!(
        (again["id"].clone(), again["replay"].clone()),
        (first["id"].clone(), json!(true))
    );
    let list = w.get("m/sales").await;
    assert_eq!(list["total"], 1);
    let close = w
        .post(
            &format!("pos/shifts/{}/close", shift["id"].as_str().unwrap()),
            json!({ "closingCash": 960 }),
        )
        .await;
    assert_eq!(
        (
            close["values"]["expectedCash"].as_f64(),
            close["values"]["variance"].as_f64()
        ),
        (Some(972.5), Some(-12.5))
    );
    assert_eq!(close["values"]["status"], "closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn pays_in_pieces_and_refuses_what_does_not_add_up() {
    let w = World::new().await;
    let t = w.till().await;
    w.open(&t, 0.0).await;
    let mut split = bill(&t, "s1", json!({}));
    split["payments"] = json!([{ "type": "card", "amount": 400, "reference": "SLIP1" }, { "type": "upi", "amount": 72.5 }]);
    let sold = ok(w.hand(Method::POST, "pos/sales", split).await);
    assert_eq!(
        (
            sold["values"]["paymentType"].clone(),
            sold["values"]["cash"].clone()
        ),
        (json!("split"), json!(0.0))
    );
    for (id, pay) in [
        ("s2", json!({ "type": "cash", "amount": 400 })),
        ("s3", json!({ "type": "bitcoin", "amount": 472.5 })),
        (
            "s4",
            json!({ "type": "card", "amount": 472.5, "tendered": 500 }),
        ),
    ] {
        let said = w.hand(Method::POST, "pos/sales", bill(&t, id, pay)).await;
        assert_eq!(said.0, StatusCode::UNPROCESSABLE_ENTITY, "{id} {}", said.1);
    }
    let empty = w
        .hand(
            Method::POST,
            "pos/sales",
            json!({ "clientId": "e1", "register": t.register, "lines": [], "payments": [] }),
        )
        .await;
    assert_eq!(empty.0, StatusCode::UNPROCESSABLE_ENTITY);
    let anon = w
        .hand(Method::POST, "pos/sales", json!({ "register": t.register }))
        .await;
    assert_eq!(anon.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_big_discount_needs_a_manager_and_is_checked_here() {
    let w = World::new().await;
    let t = w.till().await;
    w.open(&t, 0.0).await;
    let mut cart = bill(&t, "d1", json!({ "type": "cash", "amount": 378 }));
    cart["discount"] = json!({ "kind": "percent", "value": 20 });
    let none = w.hand(Method::POST, "pos/sales", cart.clone()).await;
    assert_eq!(none.0, StatusCode::PRECONDITION_REQUIRED, "{}", none.1);
    cart["approval"] = json!({ "staff": t.cashier, "pin": "1357" });
    assert_eq!(
        w.hand(Method::POST, "pos/sales", cart.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    cart["approval"] = json!({ "staff": t.manager, "pin": "0000" });
    assert_eq!(
        w.hand(Method::POST, "pos/sales", cart.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    cart["approval"] = json!({ "staff": t.manager, "pin": "2468" });
    let sold = ok(w.hand(Method::POST, "pos/sales", cart).await);
    assert_eq!(
        (
            sold["values"]["approvedBy"].clone(),
            sold["values"]["total"].clone()
        ),
        (json!("Mina"), json!(378.0))
    );
    let seen = w.get("pos/managers").await;
    assert_eq!(seen["managers"][0]["name"], "Mina");
}

#[tokio::test(flavor = "multi_thread")]
async fn locks_a_pin_after_five_wrong_tries() {
    let w = World::new().await;
    let t = w.till().await;
    let wrong = json!({ "register": t.register, "staff": t.cashier, "pin": "9999" });
    for _ in 0..5 {
        assert_eq!(
            w.boss(Method::POST, "pos/shifts", wrong.clone()).await.0,
            StatusCode::FORBIDDEN
        );
    }
    let right = json!({ "register": t.register, "staff": t.cashier, "pin": "1357" });
    let locked = w.boss(Method::POST, "pos/shifts", right).await;
    assert_eq!(locked.0, StatusCode::FORBIDDEN);
    assert!(
        locked.1["error"].to_string().contains("ten minutes")
            || locked.1.to_string().contains("ten minutes"),
        "{}",
        locked.1
    );
    let weak = w
        .boss(
            Method::POST,
            &format!("pos/staff/{}/pin", t.cashier),
            json!({ "pin": "12" }),
        )
        .await;
    assert_eq!(weak.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        w.hand(
            Method::POST,
            &format!("pos/staff/{}/pin", t.cashier),
            json!({ "pin": "1234" })
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn voids_and_refunds_need_a_manager_and_keep_the_drawer_right() {
    let w = World::new().await;
    let t = w.till().await;
    let shift = w.open(&t, 100.0).await;
    let sold = ok(w
        .hand(
            Method::POST,
            "pos/sales",
            bill(&t, "v1", json!({ "type": "cash", "amount": 472.5 })),
        )
        .await);
    let id = sold["id"].as_str().unwrap();
    let ask = json!({ "reason": "wrong-bill", "approval": { "staff": t.manager, "pin": "2468" } });
    assert_eq!(
        w.hand(
            Method::POST,
            &format!("pos/sales/{id}/void"),
            json!({ "reason": "wrong-bill" })
        )
        .await
        .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    let voided = ok(w
        .hand(Method::POST, &format!("pos/sales/{id}/void"), ask.clone())
        .await);
    assert_eq!(
        (
            voided["values"]["status"].clone(),
            voided["values"]["refunded"].clone()
        ),
        (json!("voided"), json!(472.5))
    );
    assert_eq!(
        w.hand(Method::POST, &format!("pos/sales/{id}/void"), ask.clone())
            .await
            .0,
        StatusCode::CONFLICT
    );
    let two = ok(w
        .hand(
            Method::POST,
            "pos/sales",
            bill(&t, "v2", json!({ "type": "card", "amount": 472.5 })),
        )
        .await);
    let id2 = two["id"].as_str().unwrap();
    let part = json!({ "reason": "defective", "amount": 100, "method": "card", "approval": { "staff": t.manager, "pin": "2468" } });
    let half = ok(w
        .hand(
            Method::POST,
            &format!("pos/sales/{id2}/refund"),
            part.clone(),
        )
        .await);
    assert_eq!(half["values"]["status"], "partly-refunded");
    let too_much = json!({ "reason": "defective", "amount": 400, "method": "card", "approval": { "staff": t.manager, "pin": "2468" } });
    assert_eq!(
        w.hand(Method::POST, &format!("pos/sales/{id2}/refund"), too_much)
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let rest = json!({ "reason": "defective", "amount": 372.5, "method": "cash", "approval": { "staff": t.manager, "pin": "2468" } });
    let full = ok(w
        .hand(Method::POST, &format!("pos/sales/{id2}/refund"), rest)
        .await);
    assert_eq!(full["values"]["status"], "refunded");
    assert_eq!(
        w.hand(Method::POST, &format!("pos/sales/{id2}/void"), ask)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let shown = w.get(&format!("pos/sales/{id2}")).await;
    assert_eq!(shown["refunds"].as_array().unwrap().len(), 2);
    let close = w
        .post(
            &format!("pos/shifts/{}/close", shift["id"].as_str().unwrap()),
            json!({ "closingCash": 100 }),
        )
        .await;
    assert_eq!(close["values"]["expectedCash"], -272.5, "{close}");
    let refunds = w.get("m/refunds").await;
    assert_eq!(refunds["total"], 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_device_sells_until_it_is_revoked() {
    let w = World::new().await;
    let t = w.till().await;
    let wish = json!({ "name": "Front tablet", "kind": "counter", "register": t.register });
    assert_eq!(
        w.hand(Method::POST, "pos/devices", wish.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.boss(Method::POST, "pos/devices", json!({ "name": " " }))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let made = w.post("pos/devices", wish).await;
    let (id, code) = (
        made["id"].as_str().unwrap().to_owned(),
        made["code"].as_str().unwrap().to_owned(),
    );
    assert_eq!(w.pair("00000000").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(w.pair("").await.0, StatusCode::UNAUTHORIZED);
    let paired = ok(w.pair(&code).await);
    let token = paired["token"].as_str().unwrap().to_owned();
    assert_eq!(
        w.pair(&code).await.0,
        StatusCode::UNAUTHORIZED,
        "a code works once"
    );
    assert_eq!(
        w.device("", Method::GET, "device/catalog", Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.device("nope", Method::GET, "device/catalog", Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let catalog = ok(w
        .device(&token, Method::GET, "device/catalog", Value::Null)
        .await);
    assert_eq!(catalog["items"].as_array().unwrap().len(), 2);
    let cart = json!({ "lines": [{ "item": t.tea, "qty": 1 }] });
    assert_eq!(
        ok(w.device(&token, Method::POST, "device/quote", cart).await)["total"],
        105.0
    );
    let none = ok(w
        .device(&token, Method::GET, "device/shifts/current", Value::Null)
        .await);
    assert!(none["shift"].is_null());
    let start = json!({ "staff": t.cashier, "pin": "1357", "openingCash": 50 });
    let shift = ok(w.device(&token, Method::POST, "device/shifts", start).await);
    assert_eq!(
        ok(
            w.device(&token, Method::GET, "device/shifts/current", Value::Null)
                .await
        )["shift"]["id"],
        shift["id"]
    );
    let mut sale = bill(&t, "d1", json!({ "type": "cash", "amount": 472.5 }));
    sale["register"] = json!("");
    let sold = ok(w.device(&token, Method::POST, "device/sales", sale).await);
    assert_eq!(sold["values"]["register"], json!(t.register));
    let closed = ok(w
        .device(
            &token,
            Method::POST,
            &format!("device/shifts/{}/close", shift["id"].as_str().unwrap()),
            json!({ "closingCash": 522.5, "approval": { "staff": t.manager, "pin": "2468" } }),
        )
        .await);
    assert_eq!(closed["values"]["variance"], 0.0);
    let seen = w.get("m/devices").await;
    assert_eq!(seen["items"][0]["values"]["status"], "paired");
    assert_eq!(
        w.hand(Method::POST, &format!("pos/devices/{id}/revoke"), json!({}))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.post(&format!("pos/devices/{id}/revoke"), json!({})).await["values"]["status"],
        "revoked"
    );
    assert_eq!(
        w.boss(Method::POST, &format!("pos/devices/{id}/revoke"), json!({}))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.device(&token, Method::GET, "device/catalog", Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_adds_up_bills_by_day_item_cashier_and_payment() {
    let w = World::new().await;
    let t = w.till().await;
    w.open(&t, 0.0).await;
    ok(w.hand(
        Method::POST,
        "pos/sales",
        bill(&t, "r1", json!({ "type": "cash", "amount": 472.5 })),
    )
    .await);
    ok(w.hand(
        Method::POST,
        "pos/sales",
        bill(&t, "r2", json!({ "type": "card", "amount": 472.5 })),
    )
    .await);
    let gone = ok(w
        .hand(
            Method::POST,
            "pos/sales",
            bill(&t, "r3", json!({ "type": "card", "amount": 472.5 })),
        )
        .await);
    let ask = json!({ "reason": "wrong-bill", "approval": { "staff": t.manager, "pin": "2468" } });
    ok(w.hand(
        Method::POST,
        &format!("pos/sales/{}/void", gone["id"].as_str().unwrap()),
        ask,
    )
    .await);
    let today = crate::desk::now_iso()[..10].to_owned();
    let r = w.get(&format!("pos/report?from={today}&to={today}")).await;
    assert_eq!(
        (
            r["bills"].clone(),
            r["voided"].clone(),
            r["takings"].clone()
        ),
        (json!(2), json!(1), json!(945.0))
    );
    assert_eq!(r["visitors"]["walkIns"], 2);
    assert_eq!(r["byDay"].as_array().unwrap().len(), 1);
    let tea = r["byItem"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Tea")
        .unwrap()
        .clone();
    assert_eq!(tea["qty"], 4.0);
    let pay: Vec<_> = r["byPayment"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap().to_owned())
        .collect();
    assert!(pay.contains(&"cash".to_owned()) && pay.contains(&"card".to_owned()));
    assert_eq!(r["byStaff"][0]["name"], "Carl");
    assert_eq!(
        w.boss(
            Method::GET,
            &format!("pos/report?from={today}&to=2020-01-01"),
            Value::Null
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let outlet = w
        .get(&format!("pos/report?from={today}&to={today}&outlet=none"))
        .await;
    assert_eq!(outlet["bills"], 0);
    let csv =
        w.h.raw(
            Method::GET,
            &format!("/api/o/{ORG}/pos/report.csv?from={today}&to={today}&by=item"),
            axum::body::Body::empty(),
            None,
            Some(&w.boss),
        )
        .await;
    assert_eq!(csv.status(), StatusCode::OK);
    assert_eq!(
        w.boss(
            Method::GET,
            &format!("pos/report.csv?from={today}&to={today}&by=year"),
            Value::Null
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offer_is_countered_agreed_and_printed() {
    let w = World::new().await;
    w.till().await;
    let offer = json!({ "title": "Monthly milk", "kind": "contract", "party": "Dairy Co", "partyEmail": "sales@dairy.test", "amount": 1200, "terms": "Delivery every morning.\nPaid on the 5th.", "validUntil": "2999-12-31" });
    assert_eq!(
        w.boss(Method::POST, "pos/offers", json!({ "title": " " }))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    for (k, v) in [
        ("party", json!("")),
        ("kind", json!("nope")),
        ("partyEmail", json!("x")),
        ("validUntil", json!("soon")),
        ("amount", json!(0)),
    ] {
        let mut bad = offer.clone();
        bad[k] = v;
        assert_eq!(
            w.boss(Method::POST, "pos/offers", bad).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{k}"
        );
    }
    let made = w.post("pos/offers", offer.clone()).await;
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(
        w.boss(
            Method::GET,
            &format!("pos/offers/{id}/agreement.pdf"),
            Value::Null
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.boss(
            Method::POST,
            &format!("pos/offers/{id}/counter"),
            json!({ "amount": 0 })
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let countered = w
        .post(
            &format!("pos/offers/{id}/counter"),
            json!({ "amount": 1100 }),
        )
        .await;
    assert_eq!(countered["values"]["status"], "countered");
    let revised = w
        .post(
            &format!("pos/offers/{id}/revise"),
            json!({ "amount": 1150 }),
        )
        .await;
    assert_eq!(
        (
            revised["values"]["status"].clone(),
            revised["values"]["amount"].clone()
        ),
        (json!("draft"), json!(1150.0))
    );
    w.post(
        &format!("pos/offers/{id}/counter"),
        json!({ "amount": 1120 }),
    )
    .await;
    let agreed = w.post(&format!("pos/offers/{id}/accept"), json!({})).await;
    assert_eq!(
        (
            agreed["values"]["status"].clone(),
            agreed["values"]["agreedAmount"].clone()
        ),
        (json!("accepted"), json!(1120.0))
    );
    assert_eq!(
        w.boss(Method::POST, &format!("pos/offers/{id}/decline"), json!({}))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let pdf =
        w.h.raw(
            Method::GET,
            &format!("/api/o/{ORG}/pos/offers/{id}/agreement.pdf"),
            axum::body::Body::empty(),
            None,
            Some(&w.boss),
        )
        .await;
    assert_eq!(pdf.status(), StatusCode::OK);
    assert_eq!(pdf.headers()["content-type"], "application/pdf");
    let second = w.post("pos/offers", offer.clone()).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        w.post(&format!("pos/offers/{second}/accept"), json!({}))
            .await["values"]["agreedAmount"],
        1200.0
    );
    let third = w.post("pos/offers", offer.clone()).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        w.post(&format!("pos/offers/{third}/decline"), json!({}))
            .await["values"]["status"],
        "declined"
    );
    let mut old = offer;
    old["validUntil"] = json!("2001-01-01");
    let late = w.post("pos/offers", old).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        w.boss(
            Method::POST,
            &format!("pos/offers/{late}/accept"),
            json!({})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
}
