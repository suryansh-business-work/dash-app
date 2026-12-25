//! The portal as the sales team, accounts, partners and portals use it, against a real MongoDB.

use crate::kit::{Read, Values};
use crate::{DEFINITION, Realstate};
use axum::http::{Method, StatusCode};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

pub const ORG: &str = "skyline";
const BOSS: &str = "owner@skyline.test";
const HAND: &str = "sales@skyline.test";

pub type Said = (StatusCode, Value);

pub fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

pub struct World {
    pub h: Harness,
    pub boss: String,
    hand: String,
}

impl World {
    pub async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Realstate))).await;
        h.send(org_event(ORG, 1, "Skyline Homes")).await;
        h.send(member_event(ORG, BOSS, "owner", &["realstate"], 1))
            .await;
        h.send(member_event(ORG, HAND, "member", &["realstate"], 1))
            .await;
        Self {
            h,
            boss: sso(BOSS, false),
            hand: sso(HAND, false),
        }
    }

    async fn call(&self, cookie: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call(method, &format!("/api/o/{ORG}/{path}"), body, Some(cookie))
            .await
    }

    pub async fn boss(&self, method: Method, path: &str, body: Value) -> Said {
        self.call(&self.boss, method, path, body).await
    }

    pub async fn hand(&self, method: Method, path: &str, body: Value) -> Said {
        self.call(&self.hand, method, path, body).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Value {
        ok(self.boss(Method::POST, path, body).await)
    }

    pub async fn get(&self, path: &str) -> Value {
        ok(self.boss(Method::GET, path, Value::Null).await)
    }

    pub async fn add(&self, module: &str, v: Value) -> String {
        let made = self
            .post(&format!("m/{module}"), json!({ "values": v }))
            .await;
        made["id"].as_str().unwrap().to_owned()
    }

    pub async fn values(&self, module: &str, id: &str) -> Values {
        self.h
            .records
            .get(ORG, module, id)
            .await
            .unwrap()
            .unwrap()
            .values
    }

    /// A launched project with tower A, its units 101–104 and 201–204, a parking charge and a 3-stage plan.
    pub async fn site(&self) -> Site {
        let project = self
            .add(
                "projects",
                json!({
                    "name": "Skyline Heights", "code": "SKY", "kind": "residential", "status": "launched",
                    "areaBasis": "carpet", "baseRate": 10000, "floorRise": 50, "floorRiseFrom": 2,
                    "gstPercent": 5, "stampDutyPercent": 6, "registrationPercent": 1, "forfeitPercent": 10,
                    "brokeragePercent": 2, "brokerageAfterPercent": 10, "towers": ["A"], "city": "Pune",
                }),
            )
            .await;
        let made = self
            .post(
                "realstate/units/generate",
                json!({
                    "project": project, "tower": "A", "floorFrom": 1, "floorTo": 2,
                    "positions": [
                        { "kind": "apartment", "configuration": "2bhk", "carpetArea": 800, "facing": "east" },
                        { "kind": "apartment", "configuration": "2bhk", "carpetArea": 820, "facing": "north" },
                        { "kind": "apartment", "configuration": "3bhk", "carpetArea": 1100, "facing": "east", "corner": true },
                        { "kind": "apartment", "configuration": "1bhk", "carpetArea": 550 },
                    ],
                }),
            )
            .await;
        assert_eq!(made["made"], 8, "{made}");
        self.add("charges", json!({ "name": "Car parking", "project": project, "basis": "fixed", "amount": 300_000, "part": "agreement", "gstPercent": 0, "active": true }))
            .await;
        self.add("charges", json!({ "name": "Maintenance deposit", "project": project, "basis": "area", "amount": 50, "part": "possession", "gstPercent": 18, "active": true }))
            .await;
        let plan = self
            .add(
                "plans",
                json!({
                    "name": "CLP", "project": project, "kind": "construction-linked", "active": true,
                    "stages": "On booking | 10 | booking\nWithin 30 days | 20 | days 30\nOn slab | 70 | stage slab",
                }),
            )
            .await;
        let buyer = self
            .add("buyers", json!({ "name": "Asha Rao", "phone": "9876543210", "email": "asha@buyer.test", "stage": "new", "budgetMin": 8_000_000, "budgetMax": 12_000_000, "configurations": ["2bhk"], "locations": ["Pune"] }))
            .await;
        let units = self
            .get(&format!("realstate/inventory?project={project}"))
            .await;
        let unit = units["towers"][0]["floors"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|f| f["units"].as_array().unwrap().clone())
            .find(|u| u["number"] == "A-201")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        Site {
            project,
            plan,
            buyer,
            unit,
        }
    }

    /// A booking of A-201 for the buyer with a token of 5 lakh.
    pub async fn book(&self, s: &Site) -> Value {
        let q = self
            .post(
                "realstate/quotes",
                json!({ "unit": s.unit, "buyer": s.buyer, "plan": s.plan }),
            )
            .await;
        let token = json!({ "amount": 500_000, "receivedOn": today(), "mode": "neft", "reference": "UTR1", "account": "collection" });
        self.post(
            "realstate/book",
            json!({ "quote": q["record"]["id"], "token": token }),
        )
        .await
    }
}

pub struct Site {
    pub project: String,
    pub plan: String,
    pub buyer: String,
    pub unit: String,
}

pub fn today() -> String {
    crate::kit::today()
}

pub fn id(v: &Value) -> String {
    v["record"]["id"]
        .as_str()
        .or_else(|| v["id"].as_str())
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn a_unit_is_held_for_one_buyer_and_booked_once() {
    let w = World::new().await;
    let s = w.site().await;
    let held = ok(w
        .hand(
            Method::POST,
            &format!("realstate/units/{}/hold", s.unit),
            json!({ "buyer": s.buyer, "hours": 24 }),
        )
        .await);
    assert_eq!(held["values"]["status"], "held");
    // Longer than the setting needs an owner.
    let other = w
        .add(
            "buyers",
            json!({ "name": "Ravi", "phone": "9000000001", "stage": "new" }),
        )
        .await;
    let second = w
        .get(&format!("realstate/inventory?project={}", s.project))
        .await;
    let a202 = second["towers"][0]["floors"][1]["units"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let long = w
        .hand(
            Method::POST,
            &format!("realstate/units/{a202}/hold"),
            json!({ "buyer": other, "hours": 500 }),
        )
        .await;
    assert_eq!(long.0, 422, "{}", long.1);
    // Somebody else cannot quote it to book it.
    let q = w
        .post(
            "realstate/quotes",
            json!({ "unit": s.unit, "buyer": other, "plan": s.plan }),
        )
        .await;
    let token = json!({ "amount": 100_000, "receivedOn": today(), "mode": "upi" });
    let taken = w
        .hand(
            Method::POST,
            "realstate/book",
            json!({ "quote": id(&q), "token": token }),
        )
        .await;
    assert_eq!(taken.0, 409, "{}", taken.1);
    let b = w.book(&s).await;
    assert_eq!(b["record"]["values"]["status"], "booked");
    assert_eq!(w.values("units", &s.unit).await.s("status"), "booked");
    assert_eq!(w.values("buyers", &s.buyer).await.s("stage"), "booked");
    // A second booking of the same unit is refused.
    let again = w
        .boss(
            Method::POST,
            "realstate/quotes",
            json!({ "unit": s.unit, "buyer": s.buyer, "plan": s.plan }),
        )
        .await;
    assert_eq!(again.0, 409, "{}", again.1);
}

#[tokio::test]
async fn cost_sheets_add_up_and_big_discounts_wait_for_an_owner() {
    let w = World::new().await;
    let s = w.site().await;
    let p = w
        .post(
            "realstate/quotes/preview",
            json!({ "unit": s.unit, "buyer": s.buyer, "plan": s.plan }),
        )
        .await;
    // 800 sq ft × (10 000 + 50 floor rise) = 80 40 000 base; parking 3 00 000.
    assert_eq!(p["agreementValue"].as_f64(), Some(8_340_000.0), "{p}");
    let big = ok(w.hand(Method::POST, "realstate/quotes", json!({ "unit": s.unit, "buyer": s.buyer, "plan": s.plan, "discount": 500_000, "discountReason": "Festival" })).await);
    assert_eq!(big["record"]["values"]["status"], "approval");
    let no = w
        .hand(
            Method::POST,
            &format!("realstate/quotes/{}/approve", id(&big)),
            json!({}),
        )
        .await;
    assert_eq!(no.0, 403, "{}", no.1);
    let yes = w
        .post(&format!("realstate/quotes/{}/approve", id(&big)), json!({}))
        .await;
    assert_eq!(yes["record"]["values"]["status"], "approved");
    let pdf =
        w.h.raw(
            Method::GET,
            &format!("/api/o/{ORG}/realstate/quotes/{}/pdf", id(&big)),
            axum::body::Body::empty(),
            None,
            Some(&w.boss),
        )
        .await;
    assert_eq!(pdf.status(), 200);
}

#[tokio::test]
async fn money_pays_the_oldest_dues_and_a_bounce_takes_it_back() {
    let w = World::new().await;
    let s = w.site().await;
    let b = w.book(&s).await;
    let booking = id(&b);
    let dues = b["dues"].as_array().unwrap();
    assert!(dues.len() >= 3, "{b}");
    let total = b["record"]["values"]["total"].as_f64().unwrap();
    assert!(total > 8_000_000.0);
    assert_eq!(b["record"]["values"]["collected"].as_f64(), Some(500_000.0));
    let cheque = w
        .post("realstate/receipts", json!({ "booking": booking, "amount": 1_000_000, "receivedOn": today(), "mode": "cheque", "reference": "000123", "bank": "HDFC" }))
        .await;
    let now = w.get(&format!("realstate/bookings/{booking}")).await;
    assert_eq!(
        now["record"]["values"]["collected"].as_f64(),
        Some(1_500_000.0)
    );
    w.post(
        &format!(
            "realstate/receipts/{}/bounce",
            cheque["id"].as_str().unwrap()
        ),
        json!({}),
    )
    .await;
    let after = w.get(&format!("realstate/bookings/{booking}")).await;
    assert_eq!(
        after["record"]["values"]["collected"].as_f64(),
        Some(500_000.0)
    );
    // A demand letter of the next due.
    let next = after["dues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["values"]["status"] == "upcoming")
        .unwrap();
    let sent = w
        .post(
            &format!("realstate/dues/{}/demand", next["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert!(
        sent["values"]["demandNumber"]
            .as_str()
            .unwrap()
            .starts_with("DL-SKY-")
    );
    let c = w.get("realstate/collections").await;
    assert!(c["dueNow"].as_f64().unwrap() > 0.0, "{c}");
}

#[tokio::test]
async fn a_booking_moves_to_keys_and_a_cancelled_one_gives_money_back() {
    let w = World::new().await;
    let s = w.site().await;
    let b = w.book(&s).await;
    let booking = id(&b);
    let allot = w
        .post(
            &format!("realstate/bookings/{booking}/allot"),
            json!({ "number": "AL-1" }),
        )
        .await;
    assert_eq!(allot["record"]["values"]["status"], "allotted");
    let pdf =
        w.h.raw(
            Method::GET,
            &format!("/api/o/{ORG}/realstate/bookings/{booking}/allotment.pdf"),
            axum::body::Body::empty(),
            None,
            Some(&w.boss),
        )
        .await;
    assert_eq!(pdf.status(), 200);
    // Only an owner cancels.
    let no = w
        .hand(
            Method::POST,
            &format!("realstate/bookings/{booking}/cancel"),
            json!({ "reason": "Changed mind" }),
        )
        .await;
    assert_eq!(no.0, 403, "{}", no.1);
    let off = w
        .post(
            &format!("realstate/bookings/{booking}/cancel"),
            json!({ "reason": "Changed mind", "forfeitPercent": 1 }),
        )
        .await;
    assert_eq!(off["record"]["values"]["status"], "cancelled");
    assert_eq!(w.values("units", &s.unit).await.s("status"), "available");
    let due = off["record"]["values"]["refundDue"].as_f64().unwrap();
    assert!(due > 0.0 && due < 500_000.0, "{off}");
    let back = w
        .post(
            &format!("realstate/bookings/{booking}/refund"),
            json!({ "amount": due, "receivedOn": today(), "mode": "neft", "reference": "R1" }),
        )
        .await;
    assert_eq!(back["record"]["values"]["refundDue"].as_f64(), Some(0.0));
    // Nobody deletes a booking.
    let gone = w
        .boss(
            Method::DELETE,
            &format!("m/bookings/{booking}"),
            Value::Null,
        )
        .await;
    assert!(!gone.0.is_success());
}

#[tokio::test]
async fn partners_own_their_buyers_and_matching_ranks_units() {
    let w = World::new().await;
    let s = w.site().await;
    let partner = w
        .add(
            "partners",
            json!({ "name": "Prime Realty", "status": "applied" }),
        )
        .await;
    let hand_approves = w
        .hand(
            Method::PUT,
            &format!("m/partners/{partner}"),
            json!({ "values": { "status": "approved" }, "version": 1 }),
        )
        .await;
    assert!(!hand_approves.0.is_success());
    let owned = w
        .add(
            "buyers",
            json!({ "name": "Karan", "phone": "9111111111", "stage": "new" }),
        )
        .await;
    assert!(w.values("buyers", &owned).await.s("partner").is_empty());
    let twice = w
        .boss(
            Method::POST,
            "m/buyers",
            json!({ "values": { "name": "Karan again", "phone": "9111111111", "stage": "new" } }),
        )
        .await;
    assert_eq!(twice.0, 409, "{}", twice.1);
    let m = w.get(&format!("realstate/match/buyer/{}", s.buyer)).await;
    let first = &m["matches"][0];
    assert_eq!(first["number"].as_str().unwrap().len(), 5, "{m}");
    assert!(first["score"].as_i64().unwrap() >= 60, "{m}");
    let u = w.get(&format!("realstate/match/unit/{}", s.unit)).await;
    assert!(
        u["matches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["id"] == s.buyer.as_str()),
        "{u}"
    );
}

#[tokio::test]
async fn portals_send_leads_with_the_key() {
    let w = World::new().await;
    let key = w.post("realstate/settings/lead-key", json!({})).await["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let lead = json!({ "name": "Meera", "phone": "+91 99999 00000", "portal": "99acres", "listing": "L-1", "message": "Call me" });
    let path = format!("/api/public/realstate/{ORG}/leads");
    let wrong =
        w.h.call_with(
            Method::POST,
            &path,
            Some(lead.clone()),
            None,
            &[("x-realstate-key", "nope")],
        )
        .await;
    assert_eq!(wrong.0, 401, "{}", wrong.1);
    let first = ok(w
        .h
        .call_with(
            Method::POST,
            &path,
            Some(lead.clone()),
            None,
            &[("x-realstate-key", &key)],
        )
        .await);
    assert_eq!(first["new"], true);
    let second = ok(w
        .h
        .call_with(
            Method::POST,
            &path,
            Some(lead),
            None,
            &[("x-realstate-key", &key)],
        )
        .await);
    assert_eq!(second["new"], false);
    assert_eq!(first["buyer"], second["buyer"]);
    let buyer = w.values("buyers", first["buyer"].as_str().unwrap()).await;
    assert_eq!(buyer.s("origin"), "property-portal");
    assert!(buyer.s("notes").contains("Call me"));
    let settings = w.get("realstate/settings").await;
    assert_eq!(settings["leadKeySet"], true);
    assert!(settings.get("leadKey").is_none());
}

#[tokio::test]
async fn materials_come_in_on_orders_and_go_out_from_stock() {
    let w = World::new().await;
    let s = w.site().await;
    let vendor = w.add("vendors", json!({ "name": "Cement Co" })).await;
    let order = w
        .add("purchases", json!({ "title": "Cement", "kind": "order", "project": s.project, "vendor": vendor, "items": "Cement | 100 | bag | 400 | 18", "status": "approved" }))
        .await;
    let po = w.values("purchases", &order).await;
    assert!(po.s("number").starts_with("PO-"), "{po:?}");
    assert_eq!(po.f("amount"), 40_000.0);
    w.add("purchases", json!({ "title": "Cement in", "kind": "receipt", "project": s.project, "order": order, "items": "Cement | 60 | bag" }))
        .await;
    let too_much = w
        .boss(Method::POST, "m/purchases", json!({ "values": { "title": "Use", "kind": "issue", "project": s.project, "items": "Cement | 80 | bag" } }))
        .await;
    assert_eq!(too_much.0, 422, "{}", too_much.1);
    w.add("purchases", json!({ "title": "Use", "kind": "issue", "project": s.project, "items": "Cement | 20 | bag" })).await;
    let stock = w
        .get(&format!("realstate/stock?project={}", s.project))
        .await;
    assert!(stock.to_string().contains("40"), "{stock}");
    let ran = w.post("realstate/clock/run", json!({})).await;
    assert_eq!(ran["ordersSettled"], 1, "{ran}");
    assert_eq!(
        w.values("purchases", &order).await.s("status"),
        "part-received"
    );
}

#[tokio::test]
async fn mcp_offers_the_desk() {
    let w = World::new().await;
    let mut m = w.h.mcp_as(ORG, BOSS, true).await;
    let names: Vec<String> = m
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    for n in [
        "realstate_inventory",
        "book_unit",
        "record_receipt",
        "cancel_booking",
        "match_units_for_buyer",
    ] {
        assert!(names.iter().any(|x| x == n), "{n} missing from {names:?}");
    }
}
