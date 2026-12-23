//! The portal as its counter, plant, riders, office, customers and AI apps use it, against a real MongoDB.

mod apps;
mod counter;
mod customers;
mod flow;
mod plant;
mod quality;
mod trips;
mod wages;

use crate::kit::{Get, Values, now_ms, stamp};
use crate::{DEFINITION, Laundry};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub const ORG: &str = "suds";
/// Owner.
pub const BOSS: &str = "owner@suds.test";
/// Another owner.
pub const PARTNER: &str = "partner@suds.test";
/// A member at the counter.
pub const HAND: &str = "hand@suds.test";
/// A member who irons.
pub const IRONER: &str = "ironer@suds.test";
pub const RIDER: &str = "rider@suds.test";
pub const RIDER2: &str = "rider2@suds.test";

/// The status and body of an answer.
pub type Said = (StatusCode, Value);

pub fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

/// The problem with one field of a 422.
pub fn field(said: &Said, name: &str) -> String {
    assert_eq!(said.0, 422, "{}", said.1);
    said.1["fields"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no {name} in {}", said.1))
        .to_owned()
}

pub fn today() -> String {
    stamp(now_ms())[..10].to_owned()
}

/// `n` days from today (UTC).
pub fn day(n: i64) -> String {
    add_days(&today(), n)
}

/// A line of an intake.
pub fn line(garment: &str, service: &str, qty: u32) -> Value {
    json!({ "garment": garment, "service": service, "qty": qty })
}

pub fn id(v: &Value) -> String {
    v["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no id in {v}"))
        .to_owned()
}

/// The ids of the setup every test starts from.
pub struct Setup {
    /// Andheri (store and plant), code AND.
    pub a: String,
    /// Bandra (plant), code BAN.
    pub b: String,
    pub cotton: String,
    pub silk: String,
    pub shirt: String,
    pub saree: String,
    pub towel: String,
    /// Ironing only, 10 a piece (a saree 40, 35 at Bandra).
    pub iron: String,
    /// Dry cleaning by fabric, 100.
    pub dc: String,
    /// Wash and fold, 60 a kg, at least 3 kg.
    pub wf: String,
}

pub struct World {
    pub h: Harness,
    next_ip: AtomicU32,
}

impl World {
    pub async fn new() -> Self {
        Self::with_events(true).await
    }

    pub async fn with_events(events: bool) -> Self {
        let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(Laundry))).await;
        h.send(org_event(ORG, 1, "Suds Laundry")).await;
        h.send(org_event("other", 1, "Other")).await;
        for (who, role) in [
            (BOSS, "owner"),
            (PARTNER, "owner"),
            (HAND, "member"),
            (IRONER, "member"),
            (RIDER, "member"),
            (RIDER2, "member"),
        ] {
            h.send(member_event(ORG, who, role, &["laundry"], 1)).await;
        }
        Self {
            h,
            next_ip: AtomicU32::new(1),
        }
    }

    /// A request of `who` to `/api/o/{ORG}/{path}`.
    pub async fn call(&self, who: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        let cookie = sso(who, false);
        let path = format!("/api/o/{ORG}/{path}");
        self.h.call(method, &path, body, Some(&cookie)).await
    }

    pub async fn boss(&self, method: Method, path: &str, body: Value) -> Said {
        self.call(BOSS, method, path, body).await
    }

    pub async fn hand(&self, method: Method, path: &str, body: Value) -> Said {
        self.call(HAND, method, path, body).await
    }

    /// A record of a setup module made through the generic API by the owner; its id.
    pub async fn add(&self, module: &str, v: Value) -> String {
        let made = self
            .boss(Method::POST, &format!("m/{module}"), json!({ "values": v }))
            .await;
        assert_eq!(made.0, 201, "{module}: {}", made.1);
        id(&made.1)
    }

    pub async fn rec(&self, module: &str, id: &str) -> RecordView {
        let r = self.h.records.get(ORG, module, id).await.unwrap();
        r.unwrap_or_else(|| panic!("no {module} {id}"))
    }

    pub async fn all(&self, module: &str) -> Vec<RecordView> {
        self.h
            .records
            .all(ORG, module, &Values::new())
            .await
            .unwrap()
    }

    /// Notices of one kind, oldest first.
    pub async fn notices(&self, kind: &str) -> Vec<Values> {
        let mut all = self.all("notices").await;
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        all.into_iter()
            .filter(|n| n.s("kind") == kind)
            .map(|n| n.values)
            .collect()
    }

    /// Changes some settings as the owner.
    pub async fn settings(&self, changes: Value) -> Value {
        let mut now = ok(self
            .boss(Method::GET, "laundry/settings", Value::Null)
            .await);
        for (k, v) in changes.as_object().unwrap() {
            now[k] = v.clone();
        }
        ok(self.boss(Method::PUT, "laundry/settings", now).await)
    }

    pub async fn setup(&self) -> Setup {
        let a = self
            .add(
                "branches",
                json!({ "name": "Andheri", "code": "and", "kind": "both", "phone": "+91 22 2600 1000",
                    "address": "1 Link Road", "lat": 19.12, "lng": 72.85, "dailyCapacity": 100, "active": true }),
            )
            .await;
        let b = self
            .add(
                "branches",
                json!({ "name": "Bandra", "code": "BAN", "kind": "plant", "lat": 19.06, "lng": 72.83,
                    "active": true }),
            )
            .await;
        let cotton = self
            .add(
                "fabrics",
                json!({ "name": "Cotton", "care": ["wash"], "maxTemp": 40, "multiplier": 1 }),
            )
            .await;
        let silk = self
            .add(
                "fabrics",
                json!({ "name": "Silk", "care": ["dry-clean", "low-heat"], "multiplier": 2 }),
            )
            .await;
        let garment = |name: &str, category: &str, fabric: &str, kg: f64| json!({ "name": name, "category": category, "fabric": fabric, "weightKg": kg, "active": true });
        let shirt = self
            .add("garments", garment("Shirt", "men", &cotton, 0.25))
            .await;
        let saree = self
            .add("garments", garment("Saree", "women", &silk, 0.6))
            .await;
        let towel = self
            .add("garments", garment("Towel", "household", &cotton, 1.0))
            .await;
        let service = |name: &str,
                       code: &str,
                       pricing: &str,
                       base: f64,
                       stages: Value,
                       hours: f64| {
            json!({ "name": name, "code": code, "pricing": pricing, "basePrice": base, "stages": stages,
                "hours": hours, "expressPercent": 50, "expressHours": 24, "active": true })
        };
        let iron = self
            .add(
                "services",
                service("Iron", "i", "piece", 10.0, json!(["ironing"]), 48.0),
            )
            .await;
        let dc = self
            .add(
                "services",
                service(
                    "Dry clean",
                    "dc",
                    "fabric",
                    100.0,
                    json!(["stain", "dry-cleaning"]),
                    72.0,
                ),
            )
            .await;
        let mut wash = service(
            "Wash and fold",
            "wf",
            "kg",
            60.0,
            json!(["washing", "drying"]),
            24.0,
        );
        wash["minKg"] = json!(3);
        let wf = self.add("services", wash).await;
        self.add(
            "rates",
            json!({ "label": "Saree ironing", "service": iron, "garment": saree, "price": 40 }),
        )
        .await;
        self.add(
            "rates",
            json!({ "label": "Saree ironing at Bandra", "service": iron, "garment": saree, "price": 35, "branch": b }),
        )
        .await;
        Setup {
            a,
            b,
            cotton,
            silk,
            shirt,
            saree,
            towel,
            iron,
            dc,
            wf,
        }
    }

    /// A worker or rider of a branch.
    pub async fn staff(&self, email: &str, role: &str, branch: &str, skills: Value) -> String {
        self.add(
            "staff",
            json!({ "name": email.split('@').next().unwrap(), "email": email, "role": role, "branch": branch,
                "skills": skills, "active": true }),
        )
        .await
    }

    /// A customer with a phone, on the map when `at` is given.
    pub async fn customer(&self, name: &str, phone: &str, at: Option<(f64, f64)>) -> String {
        let mut v = json!({ "name": name, "phone": phone, "address": format!("{name}'s home"), "whatsapp": true });
        if let Some((lat, lng)) = at {
            v["lat"] = json!(lat);
            v["lng"] = json!(lng);
        }
        self.add("customers", v).await
    }

    /// Takes an order in as `who`; the answer.
    pub async fn take_in(&self, who: &str, body: Value) -> Said {
        self.call(who, Method::POST, "laundry/orders", body).await
    }

    /// Takes an order in as the counter; `(order id, tags)`.
    pub async fn order(&self, body: Value) -> (String, Vec<String>) {
        let made = ok(self.take_in(HAND, body).await);
        let mut tags: Vec<String> = made["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["values"]["tag"].as_str().unwrap().to_owned())
            .collect();
        tags.sort();
        (id(&made["order"]), tags)
    }

    pub async fn scan(&self, who: &str, tag: &str, act: &str, stage: &str) -> Said {
        let body = json!({ "tag": tag, "act": act, "stage": stage });
        self.call(who, Method::POST, "laundry/scan", body).await
    }

    /// The stage of a piece now.
    pub async fn stage(&self, tag: &str) -> String {
        let t = ok(self
            .hand(Method::GET, &format!("laundry/tag/{tag}"), Value::Null)
            .await);
        t["item"]["values"]["stage"].as_str().unwrap().to_owned()
    }

    /// Scans a piece done as `who` until it is at `stop` (or ready).
    pub async fn until(&self, who: &str, tag: &str, stop: &str) {
        for _ in 0..12 {
            let at = self.stage(tag).await;
            if at == stop || at == "ready" {
                return;
            }
            ok(self.scan(who, tag, "done", &at).await);
        }
        panic!("{tag} never reached {stop}");
    }

    /// A visitor of the customer API (`/api/public/laundry/{ORG}{path}`), with a session when given.
    pub async fn public(&self, method: Method, path: &str, body: Value, session: &str) -> Said {
        self.public_of(ORG, method, path, body, session).await
    }

    pub async fn public_of(
        &self,
        org: &str,
        method: Method,
        path: &str,
        body: Value,
        session: &str,
    ) -> Said {
        let n = self.next_ip.fetch_add(1, Ordering::Relaxed);
        let ip = format!("10.2.{}.{}", n / 250, n % 250);
        let mut headers = vec![("x-real-ip", ip.as_str())];
        if !session.is_empty() {
            headers.push(("x-laundry-session", session));
        }
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/public/laundry/{org}{path}");
        self.h.call_with(method, &path, body, None, &headers).await
    }

    /// The last sign-in code sent to a phone or email.
    pub async fn code_for(&self, to: &str) -> String {
        let codes = self.notices("code").await;
        let sent = codes
            .iter()
            .rev()
            .find(|n| n.s("phone") == to || n.s("email") == to)
            .unwrap_or_else(|| panic!("no code sent to {to}"));
        sent.s("body").chars().take(6).collect()
    }

    /// Signs a customer in with a code; the session.
    pub async fn sign_in(&self, contact: &str, kept_as: &str, name: &str) -> String {
        ok(self
            .public(Method::POST, "/code", json!({ "contact": contact }), "")
            .await);
        let code = self.code_for(kept_as).await;
        let v = json!({ "contact": contact, "code": code, "name": name });
        let done = ok(self.public(Method::POST, "/verify", v, "").await);
        done["session"].as_str().unwrap().to_owned()
    }

    /// Lets every member's AI app in.
    pub async fn opens_mcp(&self) {
        let access = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
        let ev = Envelope::new(
            "mcp.access.snapshot",
            "mcp",
            "platform",
            "system",
            0,
            access,
        );
        self.h.send(ev).await;
    }
}
