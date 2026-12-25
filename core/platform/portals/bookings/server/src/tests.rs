//! The portal as its visitors, its team and other portals use it, against a real MongoDB.

mod answers;
mod app;
mod approval;
mod booking;
mod calendar;
mod chat;
mod door;
mod event;
mod group;
mod hourly;
mod insight;
mod invited;
mod links;
mod meetings;
mod money;
mod online;
mod page;
mod partner;
mod salon;
mod tax;
mod team;
mod tickets;
mod upi;

use crate::cx::{DAY, Read, Values, iso, now, values};
use crate::{Bookings, DEFINITION};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{add_days, weekday};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub const ORG: &str = "aurora";
pub const BOSS: &str = "owner@aurora.test";
pub const HAND: &str = "hand@aurora.test";

pub struct World {
    pub h: Harness,
    boss: String,
    hand: String,
    /// Every visitor has an address of their own, so nobody meets a limit.
    next: AtomicU32,
}

/// The status and body of an answer.
pub type Said = (StatusCode, Value);

pub fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

/// The problem with one field.
pub fn field(said: &Said, name: &str) -> String {
    assert_eq!(said.0, 422, "{}", said.1);
    said.1["fields"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no {name} in {}", said.1))
        .to_owned()
}

/// The first Monday at least ten days from now.
pub fn monday() -> String {
    let today = iso(now())[..10].to_owned();
    let days = (10..17).map(|n| add_days(&today, n));
    days.into_iter().find(|d| weekday(d) == Some(1)).unwrap()
}

impl World {
    pub async fn new() -> Self {
        Self::with(Bookings::default()).await
    }

    pub async fn with(ext: Bookings) -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(ext))).await;
        h.send(org_event(ORG, 1, "Aurora Studio")).await;
        h.send(org_event("other", 1, "Other")).await;
        h.send(member_event(ORG, BOSS, "owner", &["bookings"], 1))
            .await;
        h.send(member_event(ORG, HAND, "member", &["bookings"], 1))
            .await;
        h.send(member_event(
            "other",
            "x@other.test",
            "owner",
            &["bookings"],
            1,
        ))
        .await;
        let w = Self {
            h,
            boss: sso(BOSS, false),
            hand: sso(HAND, false),
            next: AtomicU32::new(1),
        };
        w.settings(json!({ "page": true, "timeZone": "Europe/Lisbon" }))
            .await;
        w
    }

    pub async fn boss(&self, method: Method, path: &str, body: Value) -> Said {
        self.as_one(&self.boss, method, path, body).await
    }

    pub async fn hand(&self, method: Method, path: &str, body: Value) -> Said {
        self.as_one(&self.hand, method, path, body).await
    }

    pub async fn as_one(&self, cookie: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call(method, &format!("/api/o/{ORG}/{path}"), body, Some(cookie))
            .await
    }

    pub async fn get(&self, path: &str) -> Value {
        ok(self.boss(Method::GET, path, Value::Null).await)
    }

    pub async fn post(&self, path: &str, body: Value) -> Value {
        ok(self.boss(Method::POST, path, body).await)
    }

    /// Changes some settings.
    pub async fn settings(&self, changes: Value) {
        let mut now = self.get("bookings/settings").await;
        let all = now.as_object_mut().unwrap();
        for extra in ["usedName", "usedZone", "address", "canEdit"] {
            all.remove(extra);
        }
        all.extend(values(changes));
        ok(self.boss(Method::PUT, "bookings/settings", now).await);
    }

    /// A record of a module the team edits directly; its id.
    pub async fn add(&self, module: &str, v: Value) -> String {
        let made = self
            .post(&format!("m/{module}"), json!({ "values": v }))
            .await;
        made["id"].as_str().unwrap().to_owned()
    }

    pub async fn values(&self, module: &str, id: &str) -> Values {
        let all = self.h.records.get(ORG, module, id).await.unwrap().unwrap();
        all.values
    }

    /// A person who works every day of the week from 9 to 17.
    pub async fn person(&self, name: &str) -> String {
        let id = self.add("resources", json!({ "name": name, "kind": "person", "email": format!("{}@aurora.test", name.to_lowercase()) })).await;
        let day = json!([{ "from": "09:00", "until": "17:00" }]);
        let week = json!({ "hours": { "week": vec![day; 7] } });
        ok(self
            .boss(Method::PUT, &format!("bookings/hours/{id}"), week)
            .await);
        id
    }

    /// A service of one hour with these people.
    pub async fn service(&self, name: &str, more: Value, people: &[&str]) -> String {
        let mut v = json!({ "name": name, "duration": 60, "price": 40 });
        v.as_object_mut().unwrap().extend(values(more));
        let id = self.add("services", v).await;
        ok(self
            .boss(
                Method::PUT,
                &format!("bookings/services/{id}/crew"),
                json!({ "people": people }),
            )
            .await);
        id
    }

    /// A visitor on the booking page.
    pub async fn visit(&self, method: Method, path: &str, body: Value, key: &str) -> Said {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        let ip = format!("10.1.{}.{}", n / 250, n % 250);
        let headers = [("x-real-ip", ip.as_str()), ("x-booking-key", key)];
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/public/bookings/{ORG}{path}");
        self.h.call_with(method, &path, body, None, &headers).await
    }

    pub async fn see(&self, path: &str) -> Value {
        ok(self.visit(Method::GET, path, Value::Null, "").await)
    }

    /// Confirms an address with the code from the message. The proof.
    pub async fn proof(&self, email: &str) -> String {
        let ticket = ok(self
            .visit(Method::POST, "/code", json!({ "email": email }), "")
            .await)["ticket"]
            .clone();
        let mail = self
            .mails("code", email)
            .await
            .pop()
            .expect("a message with the code");
        let code: String = mail.s("subject").chars().take(6).collect();
        let proof = ok(self
            .visit(
                Method::POST,
                "/verify",
                json!({ "ticket": ticket, "code": code }),
                "",
            )
            .await);
        proof["proof"].as_str().unwrap().to_owned()
    }

    /// Books on the page as `email`.
    pub async fn book(&self, email: &str, more: Value) -> Said {
        let proof = self.proof(email).await;
        let mut wish = json!({ "name": "Nina", "guests": 1, "accepted": true, "proof": proof });
        wish.as_object_mut().unwrap().extend(values(more));
        self.visit(Method::POST, "/book", wish, "").await
    }

    /// What Communications got to send, of one kind to one address, oldest first.
    pub async fn mails(&self, kind: &str, to: &str) -> Vec<Values> {
        let all = self.h.told("bookings.notices.created").await;
        let all = all.into_iter().map(values);
        all.filter(|v| v.s("kind") == kind && v.s("email") == to)
            .collect()
    }

    /// The free times of a day as `09:00`.
    pub async fn free(&self, service: &str, day: &str) -> Vec<String> {
        let all = self
            .see(&format!("/slots?service={service}&from={day}&days=1"))
            .await;
        let slots = all["slots"].as_array().unwrap();
        slots
            .iter()
            .map(|s| s["time"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The moment it is `time` of `day` in Lisbon.
    pub async fn at(&self, day: &str, time: &str) -> String {
        let zone = crate::zone::zone(&self.h.records.db, "Europe/Lisbon")
            .await
            .unwrap();
        iso(zone.parse(&format!("{day}T{time}")).unwrap())
    }

    /// Changes a stored record behind everybody's back: lets time pass.
    pub async fn set(&self, module: &str, id: &str, set: Document) {
        let coll = self.h.records.coll(module);
        coll.update_one(doc! { "_id": id }, doc! { "$set": set })
            .await
            .unwrap();
    }

    /// Five minutes later.
    pub async fn tick(&self) {
        crate::clock::round(self.h.records.clone()).await.unwrap();
    }

    /// An event in three days with these values; its id. Not open yet.
    pub async fn event(&self, more: Value) -> String {
        let start = format!("{}T18:00", &iso(now() + 3 * DAY)[..10]);
        let mut plan = json!({ "title": "Pottery evening", "start": start, "minutes": 120, "seats": 5, "price": 30 });
        plan.as_object_mut().unwrap().extend(values(more));
        let made = self.post("bookings/events", plan).await;
        made["record"]["id"].as_str().unwrap().to_owned()
    }

    pub async fn open_event(&self, more: Value) -> String {
        let id = self.event(more).await;
        self.post(&format!("bookings/events/{id}/publish"), json!({}))
            .await;
        id
    }
}

/// The private key in a message.
pub fn key(mail: &Values) -> String {
    let mut words = mail.s("body").split(|c: char| !c.is_ascii_alphanumeric());
    words
        .find(|k| k.len() == 48)
        .expect("a private link")
        .to_owned()
}
