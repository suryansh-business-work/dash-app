//! The warm-up end to end against MongoDB: the routes, as an admin, a plain member and another organization use them.
//! The providers and the name system are the fakes of [`super::fakes`]; the AI is answered by the test.

use super::fakes::{Fake, FakeDns, install};
use super::log::{self, New};
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};
use std::future::Future;
use std::sync::Arc;

pub const MAIL: &str =
    r#"{"subject":"Lunch on Friday","body":"Hi, shall we have lunch on Friday? Thanks."}"#;
pub const DAY: i64 = 86_400_000;

pub struct Pool {
    pub w: World,
    pub fake: Arc<Fake>,
    pub dns: Arc<FakeDns>,
}

/// A mailbox of the pool: its id and its address.
#[derive(Clone)]
pub struct Box2 {
    pub id: String,
    pub email: String,
}

pub async fn pool() -> Pool {
    let (w, _, _) = world().await;
    let (fake, dns) = install(&w.h.records);
    fake.set_accounts(
        &[
            ("g1", "ravi@acme.com"),
            ("g2", "meera@acme.com"),
            ("g3", "kiran@acme.com"),
        ],
        &[("s1", "news@acme.com")],
    );
    Pool { w, fake, dns }
}

pub fn now() -> i64 {
    crate::routes::now_ms()
}

impl Pool {
    pub async fn boss(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.w.boss(method, &format!("/warmup{path}"), body).await
    }

    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.boss(Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.boss(Method::POST, path, Some(body)).await
    }

    pub async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.boss(Method::PUT, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> (StatusCode, Value) {
        self.boss(Method::DELETE, path, None).await
    }

    /// Puts an account in the pool.
    pub async fn join(&self, kind: &str, connection: &str, email: &str) -> Box2 {
        let (s, r) = self
            .post(
                "/mailboxes",
                json!({ "connection": connection, "kind": kind }),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
        Box2 {
            id: r["id"].as_str().unwrap().to_owned(),
            email: email.to_owned(),
        }
    }

    pub async fn gmail(&self, n: usize) -> Vec<Box2> {
        let all = [
            ("g1", "ravi@acme.com"),
            ("g2", "meera@acme.com"),
            ("g3", "kiran@acme.com"),
        ];
        let mut out = Vec::new();
        for (id, email) in &all[..n] {
            out.push(self.join("gmail", id, email).await);
        }
        out
    }

    pub async fn on(&self, b: &Box2) -> Value {
        let (s, r) = self
            .post(&format!("/mailboxes/{}/enable", b.id), json!({}))
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
        r
    }

    /// A mailbox record as the engine keeps it.
    pub async fn mailbox(&self, b: &Box2) -> super::pool::Mailbox {
        super::pool::find(&self.w.h.records, ORG, &b.id)
            .await
            .unwrap()
    }

    pub async fn change(&self, b: &Box2, edit: impl Fn(&mut serde_json::Map<String, Value>)) {
        let actor = portal_engine::records::Actor::person("test@acme.com");
        super::pool::patch(&self.w.h.records, ORG, &b.id, &actor, edit)
            .await
            .unwrap();
    }

    /// Writes a row of the log as if the engine had.
    pub async fn row(
        &self,
        from: &Box2,
        to: &Box2,
        kind: &'static str,
        status: &'static str,
        placement: &str,
        at: i64,
    ) -> String {
        let row = New {
            kind,
            from_mailbox: from.id.clone(),
            from_email: from.email.clone(),
            to_mailbox: to.id.clone(),
            to_email: to.email.clone(),
            subject: format!("Subject {placement}"),
            status,
            error: if status == "sent" {
                String::new()
            } else {
                "It did not go.".to_owned()
            },
            tag: "AAAAAA".to_owned(),
            code: crate::warmup::chance::tag(),
            sent_ms: at,
        };
        let id = log::insert(&self.w.h.records, ORG, &row).await.unwrap();
        if status == "sent" && placement != "pending" {
            log::set(&self.w.h.records, ORG, &id, doc! { "placement": placement })
                .await
                .unwrap();
        }
        id
    }

    pub fn stack(&self) -> super::Stack {
        super::stack(&self.w.h.records)
    }

    /// One round at `at`.
    pub async fn tick(&self, at: i64) -> super::engine::Report {
        let stack = self.stack();
        super::engine::tick(&self.w.h.records, ORG, &stack.services(), at, None)
            .await
            .unwrap()
    }

    /// Runs `fut` while the AI answers `n` requests with a mail.
    pub async fn with_ai<T>(&self, n: usize, fut: impl Future<Output = T>) -> T {
        let answers = async {
            for _ in 0..n {
                self.w.h.ai_reply(ORG, Ok(MAIL), 10).await;
            }
        };
        tokio::join!(fut, answers).0
    }

    /// A plan that is open all day, every day, with answers switched off unless said.
    pub async fn open_plan(&self, reply_rate: i64) {
        let plan = json!({ "startPerDay": 2, "rampPerDay": 1, "maxPerDay": 40, "replyRate": reply_rate,
            "weekdaysOnly": false, "windowStart": "00:00", "windowEnd": "23:59", "timezone": "UTC", "label": "Warm-up",
            "languages": ["english"], "pauseFailureRate": 3 });
        let (s, r) = self.put("/plan", plan).await;
        assert_eq!(s, StatusCode::OK, "{r}");
    }

    pub async fn logs(&self, query: &str) -> Value {
        let (s, r) = self.get(&format!("/logs?{query}")).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        r
    }
}

/// Another organization with an owner of its own.
pub async fn globex(p: &Pool) -> String {
    p.w.h.send(org_event("globex", 1, "Globex")).await;
    p.w.h
        .send(member_event(
            "globex",
            "eve@globex.com",
            "owner",
            &["communications"],
            1,
        ))
        .await;
    sso("eve@globex.com", false)
}

pub async fn as_eve(
    p: &Pool,
    cookie: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    p.w.h
        .call(
            method,
            &format!("/api/o/globex/warmup{path}"),
            body,
            Some(cookie),
        )
        .await
}

#[tokio::test]
async fn only_owners_and_admins_use_the_warmup() {
    let p = pool().await;
    let eve = globex(&p).await;
    let b = p.gmail(1).await.remove(0);
    let id = &b.id;
    let plan = json!({ "startPerDay": 2, "rampPerDay": 1, "maxPerDay": 40, "replyRate": 30, "weekdaysOnly": false,
        "windowStart": "09:00", "windowEnd": "19:00", "timezone": "UTC", "label": "Warm-up", "languages": ["english"], "pauseFailureRate": 3 });
    let routes: Vec<(Method, String, Option<Value>)> = vec![
        (Method::GET, "/dashboard".into(), None),
        (Method::GET, "/mailboxes".into(), None),
        (
            Method::POST,
            "/mailboxes".into(),
            Some(json!({ "connection": "g2", "kind": "gmail" })),
        ),
        (Method::PUT, format!("/mailboxes/{id}"), Some(json!({}))),
        (Method::DELETE, format!("/mailboxes/{id}"), None),
        (
            Method::POST,
            format!("/mailboxes/{id}/enable"),
            Some(json!({})),
        ),
        (
            Method::POST,
            format!("/mailboxes/{id}/disable"),
            Some(json!({})),
        ),
        (
            Method::POST,
            format!("/mailboxes/{id}/run"),
            Some(json!({})),
        ),
        (Method::GET, "/accounts".into(), None),
        (
            Method::POST,
            "/accounts".into(),
            Some(json!({ "like": "g1", "name": "Sales" })),
        ),
        (
            Method::POST,
            "/accounts/g1/authorize".into(),
            Some(json!({})),
        ),
        (Method::GET, "/logs".into(), None),
        (Method::GET, "/plan".into(), None),
        (Method::PUT, "/plan".into(), Some(plan.clone())),
        (Method::POST, "/plan/tag".into(), Some(json!({}))),
        (Method::GET, "/domains".into(), None),
        (
            Method::POST,
            "/domains/check".into(),
            Some(json!({ "domain": "acme.com" })),
        ),
    ];
    for (method, path, body) in routes {
        // A plain member is turned away.
        let (s, _) =
            p.w.call(method.clone(), &format!("/warmup{path}"), body.clone())
                .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "member {method} {path}");
        // Nobody signed in is turned away.
        let (s, _) =
            p.w.h
                .call(
                    method.clone(),
                    &format!("/api/o/{ORG}/warmup{path}"),
                    body.clone(),
                    None,
                )
                .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "anonymous {method} {path}");
        // The owner of another organization cannot reach this one.
        let (s, _) =
            p.w.h
                .call(
                    method.clone(),
                    &format!("/api/o/{ORG}/warmup{path}"),
                    body.clone(),
                    Some(&eve),
                )
                .await;
        assert!(
            s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
            "{s} {method} {path}"
        );
    }
    p.w.h.drop().await;
}

#[tokio::test]
async fn an_organization_sees_only_its_own_pool_and_cannot_touch_another() {
    let p = pool().await;
    let eve = globex(&p).await;
    let b = p.gmail(2).await;
    p.on(&b[0]).await;
    p.on(&b[1]).await;
    p.row(&b[0], &b[1], "send", "sent", "inbox", now()).await;
    let (s, r) = as_eve(&p, &eve, Method::GET, "/mailboxes", None).await;
    assert_eq!(
        (s, r["items"].as_array().unwrap().len()),
        (StatusCode::OK, 0),
        "{r}"
    );
    let (_, r) = as_eve(&p, &eve, Method::GET, "/logs", None).await;
    assert_eq!(r["total"], 0);
    let (_, r) = as_eve(&p, &eve, Method::GET, "/dashboard", None).await;
    assert_eq!(r["mailboxes"]["total"], 0);
    assert_eq!(r["week"]["sent"], 0);
    let id = &b[0].id;
    for (method, path) in [
        (Method::PUT, format!("/mailboxes/{id}")),
        (Method::DELETE, format!("/mailboxes/{id}")),
        (Method::POST, format!("/mailboxes/{id}/enable")),
        (Method::POST, format!("/mailboxes/{id}/disable")),
        (Method::POST, format!("/mailboxes/{id}/run")),
    ] {
        let (s, _) = as_eve(&p, &eve, method.clone(), &path, Some(json!({}))).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{method} {path}");
    }
    // The plans are apart: a tag of one is not the tag of the other.
    let (_, mine) = p.get("/plan").await;
    let (_, theirs) = as_eve(&p, &eve, Method::GET, "/plan", None).await;
    assert_ne!(mine["tag"], theirs["tag"]);
    // Nothing of Acme's was touched.
    let (_, r) = p.get("/mailboxes").await;
    assert_eq!(r["items"].as_array().unwrap().len(), 2);
    p.w.h.drop().await;
}

#[tokio::test]
async fn accounts_are_offered_and_a_mailbox_joins_the_pool_once() {
    let p = pool().await;
    let (s, r) = p.get("/accounts").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["gmail"].as_array().unwrap().len(), 3);
    assert_eq!(r["senders"][0]["address"], "news@acme.com");
    assert_eq!(r["note"], "");
    let b = p.join("gmail", "g1", "ravi@acme.com").await;
    let (_, list) = p.get("/mailboxes").await;
    let item = &list["items"][0];
    assert_eq!(item["email"], "ravi@acme.com");
    assert_eq!(
        (item["enabled"].clone(), item["status"].clone()),
        (json!(false), json!("paused"))
    );
    assert_eq!(list["most"], 100);
    assert_eq!(item["todayQuota"], 0);
    // Joining again is the same mailbox, not a second one.
    let again = p.join("gmail", "g1", "ravi@acme.com").await;
    assert_eq!(again.id, b.id);
    let (_, list) = p.get("/mailboxes").await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    // The sender joins as smtp.
    p.join("smtp", "s1", "news@acme.com").await;
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_bad_account_is_refused_with_the_field() {
    let p = pool().await;
    for (body, field) in [
        (json!({ "connection": "g1", "kind": "pop" }), "kind"),
        (json!({ "connection": "", "kind": "gmail" }), "connection"),
        (
            json!({ "connection": "nope", "kind": "gmail" }),
            "connection",
        ),
        (json!({ "connection": "s1", "kind": "gmail" }), "connection"),
        (json!({ "connection": "g1", "kind": "smtp" }), "connection"),
    ] {
        let (s, r) = p.post("/mailboxes", body.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(r["fields"][field].is_string(), "{body}: {r}");
    }
    // The same address as the other kind.
    p.join("gmail", "g1", "ravi@acme.com").await;
    p.fake
        .set_accounts(&[("g1", "ravi@acme.com")], &[("s9", "ravi@acme.com")]);
    let (s, r) = p
        .post("/mailboxes", json!({ "connection": "s9", "kind": "smtp" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r["fields"]["connection"]
            .as_str()
            .unwrap()
            .contains("a Gmail mailbox"),
        "{r}"
    );
    // Unknown fields are refused.
    let (s, _) = p
        .post(
            "/mailboxes",
            json!({ "connection": "g1", "kind": "gmail", "extra": 1 }),
        )
        .await;
    assert!(s.is_client_error());
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_pool_holds_a_hundred_mailboxes_at_most() {
    let p = pool().await;
    let actor = portal_engine::records::Actor::person("test@acme.com");
    for n in 0..100 {
        let v = json!({ "email": format!("box{n}@acme.com"), "kind": "gmail", "enabled": false, "status": "paused", "connection": format!("c{n}") });
        p.w.h
            .records
            .create(
                ORG,
                "warmup-mailboxes",
                v.as_object().unwrap(),
                None,
                &actor,
            )
            .await
            .unwrap();
    }
    let (s, r) = p
        .post("/mailboxes", json!({ "connection": "g1", "kind": "gmail" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["error"].as_str().unwrap().contains("at most 100"), "{r}");
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_sender_list_failing_is_said_and_gmail_still_works() {
    let p = pool().await;
    p.fake.accounts.lock().unwrap().note = "The email senders could not be read.".to_owned();
    let (_, r) = p.get("/accounts").await;
    assert_eq!(r["note"], "The email senders could not be read.");
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_is_switched_on_and_off_and_keeps_its_first_day() {
    let p = pool().await;
    let b = p.gmail(1).await.remove(0);
    let on = p.on(&b).await;
    assert_eq!(
        (
            on["enabled"].clone(),
            on["status"].clone(),
            on["day"].clone()
        ),
        (json!(true), json!("warming"), json!(1))
    );
    assert_eq!(on["todayQuota"], 2);
    assert!(on["startedAt"].is_string());
    let started = on["startedAt"].clone();
    let (s, off) = p
        .post(&format!("/mailboxes/{}/disable", b.id), json!({}))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            off["enabled"].clone(),
            off["status"].clone(),
            off["todayQuota"].clone()
        ),
        (json!(false), json!("paused"), json!(0))
    );
    // Switching on again does not restart the ramp.
    let again = p.on(&b).await;
    assert_eq!(again["startedAt"], started);
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_that_must_sign_in_again_cannot_be_switched_on() {
    let p = pool().await;
    let b = p.gmail(1).await.remove(0);
    p.change(&b, |v| {
        v.insert("status".into(), json!("error"));
        v.insert("lastError".into(), json!("Sign in again."));
    })
    .await;
    let (s, r) = p
        .post(&format!("/mailboxes/{}/enable", b.id), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("Connect this mailbox again"),
        "{r}"
    );
    // Joining it again with a fresh connection clears the problem.
    p.join("gmail", "g1", "ravi@acme.com").await;
    let m = p.mailbox(&b).await;
    assert_eq!(
        (m.status, m.last_error.as_str()),
        (super::plan::Status::Paused, "")
    );
    p.on(&b).await;
    p.w.h.drop().await;
}

#[tokio::test]
async fn unknown_mailboxes_are_not_found() {
    let p = pool().await;
    for (method, path) in [
        (Method::PUT, "/mailboxes/nope"),
        (Method::DELETE, "/mailboxes/nope"),
        (Method::POST, "/mailboxes/nope/enable"),
        (Method::POST, "/mailboxes/nope/disable"),
        (Method::POST, "/mailboxes/nope/run"),
    ] {
        let (s, _) = p.boss(method.clone(), path, Some(json!({}))).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{method} {path}");
    }
    p.w.h.drop().await;
}

#[tokio::test]
async fn limits_of_a_mailbox_are_checked_and_change_its_quota() {
    let p = pool().await;
    let b = p.gmail(1).await.remove(0);
    p.on(&b).await;
    for (body, field) in [
        (json!({ "maxPerDay": 101 }), "maxPerDay"),
        (json!({ "maxPerDay": -1 }), "maxPerDay"),
        (json!({ "replyRate": 101 }), "replyRate"),
        (json!({ "languages": ["klingon"] }), "languages"),
    ] {
        let (s, r) = p.put(&format!("/mailboxes/{}", b.id), body.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(r["fields"][field].is_string(), "{body}: {r}");
    }
    let (s, r) = p
        .put(
            &format!("/mailboxes/{}", b.id),
            json!({ "maxPerDay": 1, "replyRate": 0, "languages": ["hinglish", "hindi"] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (
            r["maxPerDay"].clone(),
            r["replyRate"].clone(),
            r["todayQuota"].clone()
        ),
        (json!(1), json!(0), json!(1))
    );
    assert_eq!(r["languages"], json!(["hinglish", "hindi"]));
    // Empty follows the plan again.
    let (_, r) = p.put(&format!("/mailboxes/{}", b.id), json!({})).await;
    assert_eq!(
        (
            r["maxPerDay"].clone(),
            r["replyRate"].clone(),
            r["todayQuota"].clone()
        ),
        (Value::Null, Value::Null, json!(2))
    );
    // A mailbox that is set to send none is never due.
    let (_, r) = p
        .put(&format!("/mailboxes/{}", b.id), json!({ "maxPerDay": 0 }))
        .await;
    assert_eq!(r["todayQuota"], 0);
    p.w.h.drop().await;
}

#[tokio::test]
async fn removing_a_mailbox_takes_its_history_and_its_domain_with_it() {
    let p = pool().await;
    let b = p.gmail(2).await;
    p.row(&b[0], &b[1], "send", "sent", "inbox", now()).await;
    p.row(&b[1], &b[0], "send", "sent", "spam", now()).await;
    p.dns.healthy("acme.com");
    let (s, _) = p
        .post("/domains/check", json!({ "domain": "acme.com" }))
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, r) = p.delete(&format!("/mailboxes/{}", b[0].id)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (r["removed"].clone(), r["logRows"].clone()),
        (json!(true), json!(2))
    );
    assert_eq!(p.logs("").await["total"], 0);
    let (_, list) = p.get("/mailboxes").await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    // The domain is still used by the other mailbox, so its answer stays.
    let (_, d) = p.get("/domains").await;
    assert_eq!(d["items"][0]["score"], 100);
    let (s, _) = p.delete(&format!("/mailboxes/{}", b[1].id)).await;
    assert_eq!(s, StatusCode::OK);
    let (_, d) = p.get("/domains").await;
    assert_eq!(d["items"], json!([]));
    let kept =
        p.w.h
            .records
            .db
            .collection::<mongodb::bson::Document>(super::domain::DOMAINS)
            .count_documents(doc! {})
            .await
            .unwrap();
    assert_eq!(kept, 0);
    let (s, _) = p.delete(&format!("/mailboxes/{}", b[1].id)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_plan_starts_with_defaults_is_saved_checked_and_renews_its_tag() {
    let p = pool().await;
    let (s, plan) = p.get("/plan").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            plan["startPerDay"].clone(),
            plan["rampPerDay"].clone(),
            plan["maxPerDay"].clone(),
            plan["replyRate"].clone()
        ),
        (json!(2), json!(1), json!(40), json!(30))
    );
    assert_eq!(
        (
            plan["windowStart"].clone(),
            plan["windowEnd"].clone(),
            plan["label"].clone()
        ),
        (json!("09:00"), json!("19:00"), json!("Warm-up"))
    );
    assert_eq!(
        (
            plan["weekdaysOnly"].clone(),
            plan["pauseFailureRate"].clone(),
            plan["languages"].clone()
        ),
        (json!(false), json!(3), json!(["english"]))
    );
    assert_eq!(plan["tag"].as_str().unwrap().len(), 6);
    let (_, again) = p.get("/plan").await;
    assert_eq!(again["tag"], plan["tag"], "the defaults are saved once");

    let mut next = json!({ "startPerDay": 5, "rampPerDay": 2, "maxPerDay": 50, "replyRate": 40, "weekdaysOnly": true,
        "windowStart": "08:30", "windowEnd": "17:45", "timezone": "Asia/Kolkata", "label": "Team talk",
        "languages": ["english", "hinglish"], "pauseFailureRate": 10 });
    let (s, r) = p.put("/plan", next.clone()).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        (
            r["timezone"].clone(),
            r["label"].clone(),
            r["weekdaysOnly"].clone()
        ),
        (json!("Asia/Kolkata"), json!("Team talk"), json!(true))
    );
    assert_eq!(r["tag"], plan["tag"], "saving the plan keeps the tag");
    let (_, saved) = p.get("/plan").await;
    assert_eq!(saved["languages"], json!(["english", "hinglish"]));

    for (field, value) in [
        ("startPerDay", json!(0)),
        ("startPerDay", json!(101)),
        ("rampPerDay", json!(11)),
        ("maxPerDay", json!(4)),
        ("maxPerDay", json!(101)),
        ("replyRate", json!(101)),
        ("pauseFailureRate", json!(0)),
        ("pauseFailureRate", json!(51)),
        ("windowStart", json!("9am")),
        ("windowEnd", json!("08:00")),
        ("label", json!("x")),
        ("languages", json!([])),
        ("languages", json!(["klingon"])),
        ("timezone", json!("Mars/Base")),
        ("timezone", json!("")),
    ] {
        let mut bad = next.clone();
        bad[field] = value.clone();
        let (s, r) = p.put("/plan", bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{field}={value}");
        assert!(r["fields"][field].is_string(), "{field}={value}: {r}");
    }
    next["extra"] = json!(1);
    let (s, _) = p.put("/plan", next).await;
    assert!(s.is_client_error());
    let (s, _) = p.put("/plan", json!({})).await;
    assert!(s.is_client_error());

    let (s, renewed) = p.post("/plan/tag", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_ne!(renewed["tag"], plan["tag"]);
    assert_eq!(renewed["label"], "Team talk");
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_log_is_searched_filtered_sorted_and_paged() {
    let p = pool().await;
    let b = p.gmail(2).await;
    let t = now();
    p.row(&b[0], &b[1], "send", "sent", "inbox", t - 5000).await;
    p.row(&b[0], &b[1], "send", "sent", "spam", t - 4000).await;
    p.row(&b[1], &b[0], "reply", "sent", "promotions", t - 3000)
        .await;
    p.row(&b[1], &b[0], "send", "failed", "x", t - 2000).await;
    p.row(&b[0], &b[1], "send", "skipped", "x", t - 1000).await;
    let all = p.logs("").await;
    assert_eq!(
        (
            all["total"].clone(),
            all["page"].clone(),
            all["pageSize"].clone()
        ),
        (json!(5), json!(1), json!(25))
    );
    assert_eq!(all["items"][0]["status"], "skipped", "newest first");
    let item = &all["items"][4];
    assert_eq!(
        (
            item["fromEmail"].clone(),
            item["toEmail"].clone(),
            item["placement"].clone()
        ),
        (
            json!("ravi@acme.com"),
            json!("meera@acme.com"),
            json!("inbox")
        )
    );
    assert_eq!(item["opened"], false);
    for (query, total) in [
        ("kind=reply", 1),
        ("kind=send", 4),
        ("status=sent", 3),
        ("status=failed", 1),
        ("placement=spam", 1),
        ("placement=pending", 0),
        ("fromEmail=MEERA", 2),
        ("toEmail=ravi", 2),
        ("search=Subject%20spam", 1),
        ("search=did%20not%20go", 2),
        ("search=nothing-like-this", 0),
        ("search=.*", 0),
    ] {
        assert_eq!(p.logs(query).await["total"], total, "{query}");
    }
    let from = crate::rules::iso(t - 3500);
    let to = crate::rules::iso(t - 1500);
    assert_eq!(p.logs(&format!("from={from}&to={to}")).await["total"], 2);
    let page = p.logs("pageSize=10&sort=sentAt&dir=asc").await;
    assert_eq!(
        (
            page["items"][0]["placement"].clone(),
            page["pageSize"].clone()
        ),
        (json!("inbox"), json!(10))
    );
    let two = p.logs("pageSize=10&page=2").await;
    assert_eq!(two["items"], json!([]));
    assert_eq!(two["total"], 5);
    assert_eq!(p.logs("pageSize=7").await["pageSize"], 25);
    assert_eq!(p.logs("page=0").await["page"], 1);
    let sorted = p.logs("sort=fromEmail&dir=desc&pageSize=100").await;
    assert_eq!(sorted["items"][0]["fromEmail"], "ravi@acme.com");
    for bad in [
        "kind=x",
        "status=x",
        "placement=x",
        "sort=x",
        "from=yesterday",
        "to=soon",
    ] {
        let (s, r) = p.get(&format!("/logs?{bad}")).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert!(r["fields"].is_object(), "{bad}: {r}");
    }
    p.w.h.drop().await;
}

#[tokio::test]
async fn the_dashboard_adds_up_the_pool_and_the_week() {
    let p = pool().await;
    let (s, empty) = p.get("/dashboard").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            empty["mailboxes"]["total"].clone(),
            empty["mailboxes"]["averageHealth"].clone()
        ),
        (json!(0), Value::Null)
    );
    assert_eq!(empty["chart"].as_array().unwrap().len(), 14);
    let b = p.gmail(3).await;
    p.on(&b[0]).await;
    p.on(&b[1]).await;
    p.change(&b[0], |v| {
        v.insert("health".into(), json!(80));
    })
    .await;
    p.change(&b[1], |v| {
        v.insert("health".into(), json!(91));
        v.insert("status".into(), json!("ready"));
    })
    .await;
    let t = now();
    p.row(&b[0], &b[1], "send", "sent", "inbox", t).await;
    p.row(&b[0], &b[1], "send", "sent", "promotions", t).await;
    p.row(&b[0], &b[1], "send", "sent", "other-tab", t).await;
    p.row(&b[0], &b[1], "send", "sent", "spam", t).await;
    p.row(&b[0], &b[1], "send", "sent", "not-found", t).await;
    p.row(&b[0], &b[1], "send", "sent", "pending", t).await;
    p.row(&b[1], &b[0], "reply", "sent", "inbox", t).await;
    p.row(&b[1], &b[0], "send", "failed", "x", t).await;
    p.row(&b[1], &b[0], "send", "skipped", "x", t).await;
    // Older than a week: not in the week, but in the longer chart.
    p.row(&b[1], &b[0], "send", "sent", "inbox", t - 10 * DAY)
        .await;
    p.dns.healthy("acme.com");
    p.post("/domains/check", json!({ "domain": "acme.com" }))
        .await;
    let (_, d) = p.get("/dashboard").await;
    assert_eq!(d["mailboxes"]["total"], 3);
    assert_eq!(d["mailboxes"]["enabled"], 2);
    assert_eq!(d["mailboxes"]["averageHealth"], 86);
    assert_eq!(
        d["mailboxes"]["byStatus"],
        json!({ "warming": 1, "ready": 1, "needs-recovery": 0, "paused": 1, "error": 0 })
    );
    let w = &d["week"];
    assert_eq!(
        (
            w["sent"].clone(),
            w["replies"].clone(),
            w["failed"].clone(),
            w["skipped"].clone()
        ),
        (json!(6), json!(1), json!(1), json!(1))
    );
    assert_eq!(
        (
            w["inbox"].clone(),
            w["promotions"].clone(),
            w["otherTab"].clone(),
            w["spam"].clone(),
            w["notFound"].clone(),
            w["waiting"].clone()
        ),
        (json!(2), json!(1), json!(1), json!(1), json!(1), json!(1))
    );
    let chart = d["chart"].as_array().unwrap();
    assert_eq!(chart.len(), 14);
    let today = chart.last().unwrap();
    assert_eq!(
        (
            today["sent"].clone(),
            today["replies"].clone(),
            today["spam"].clone()
        ),
        (json!(6), json!(1), json!(1))
    );
    assert!(chart[0]["date"].as_str().unwrap() < today["date"].as_str().unwrap());
    assert_eq!(d["domains"][0]["score"], 100);
    for (days, len) in [(7, 7), (14, 14), (30, 30)] {
        let (_, r) = p.get(&format!("/dashboard?days={days}")).await;
        assert_eq!(
            (r["chart"].as_array().unwrap().len(), r["days"].clone()),
            (len, json!(days))
        );
    }
    let (_, r) = p.get("/dashboard?days=5").await;
    assert_eq!(r["days"], 14);
    let (_, r) = p.get("/dashboard?days=x").await;
    assert_eq!(r["days"], 14);
    // Ten days ago shows in the 14 day chart.
    let (_, r) = p.get("/dashboard?days=14").await;
    let total: i64 = r["chart"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["sent"].as_i64().unwrap())
        .sum();
    assert_eq!(total, 7);
    p.w.h.drop().await;
}

#[tokio::test]
async fn domains_are_checked_scored_and_explained() {
    let p = pool().await;
    p.gmail(2).await;
    p.join("smtp", "s1", "news@acme.com").await;
    let (_, d) = p.get("/domains").await;
    assert_eq!(
        d["items"].as_array().unwrap().len(),
        1,
        "one domain for all three"
    );
    assert_eq!(
        (
            d["items"][0]["domain"].clone(),
            d["items"][0]["score"].clone()
        ),
        (json!("acme.com"), Value::Null)
    );
    // Nothing set up: only the block lists score.
    let (s, r) = p
        .post("/domains/check", json!({ "domain": "ACME.com " }))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["score"], 15);
    assert_eq!(r["fixes"].as_array().unwrap().len(), 4);
    assert_eq!(
        (
            r["spf"]["ok"].clone(),
            r["dkim"]["ok"].clone(),
            r["dmarc"]["ok"].clone(),
            r["mx"]["ok"].clone()
        ),
        (json!(false), json!(false), json!(false), json!(false))
    );
    assert_eq!(r["blocklists"].as_array().unwrap().len(), 3);
    // Everything in place.
    p.dns.healthy("acme.com");
    let (_, r) = p
        .post("/domains/check", json!({ "domain": "acme.com" }))
        .await;
    assert_eq!(
        (r["score"].clone(), r["fixes"].clone()),
        (json!(100), json!([]))
    );
    assert_eq!(
        (
            r["spf"]["ok"].clone(),
            r["dkim"]["selector"].clone(),
            r["dmarc"]["policy"].clone()
        ),
        (json!(true), json!("google"), json!("reject"))
    );
    assert_eq!(r["mx"]["hosts"], json!(["aspmx.l.google.com"]));
    // Listed on one list, refused by another, broken for the third.
    p.dns.set_a("acme.com.dbl.spamhaus.org", "127.0.1.2");
    p.dns.set_a("acme.com.multi.uribl.com", "127.0.0.1");
    p.dns
        .broken
        .lock()
        .unwrap()
        .insert("acme.com.multi.surbl.org".to_owned());
    let (_, r) = p
        .post("/domains/check", json!({ "domain": "acme.com" }))
        .await;
    assert_eq!(r["score"], 85);
    let lists = r["blocklists"].as_array().unwrap();
    assert_eq!(
        (
            lists[0]["listed"].clone(),
            lists[1]["listed"].clone(),
            lists[1]["checked"].clone()
        ),
        (json!(true), json!(false), json!(true))
    );
    assert_eq!(
        (lists[2]["listed"].clone(), lists[2]["checked"].clone()),
        (json!(false), json!(false))
    );
    assert!(r["fixes"][0].as_str().unwrap().contains("Spamhaus DBL"));
    let (_, d) = p.get("/domains").await;
    assert_eq!(d["items"][0]["score"], 85, "the answer is kept");
    // Only a domain of the pool is looked up.
    for bad in ["other.com", "", "  "] {
        let (s, r) = p.post("/domains/check", json!({ "domain": bad })).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert!(r["fields"]["domain"].is_string());
    }
    p.w.h.drop().await;
}

#[tokio::test]
async fn run_now_needs_a_mailbox_that_is_on_and_signed_in() {
    let p = pool().await;
    let b = p.gmail(2).await;
    let (s, r) = p
        .post(&format!("/mailboxes/{}/run", b[0].id), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r["error"].as_str().unwrap().contains("Switch warm-up on"),
        "{r}"
    );
    p.change(&b[0], |v| {
        v.insert("status".into(), json!("error"));
    })
    .await;
    let (s, r) = p
        .post(&format!("/mailboxes/{}/run", b[0].id), json!({}))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("Connect this mailbox again"),
        "{r}"
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn only_a_mailbox_that_gave_its_permission_joins_and_the_pool_tells_each_state() {
    let p = pool().await;
    p.fake.set_warmup("g2", "off");
    p.fake.set_warmup("g3", "reauthorize");
    // The picker tells every Gmail mailbox's state; a sender has none.
    let (_, r) = p.get("/accounts").await;
    let states: Vec<Value> = r["gmail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["warmup"].clone())
        .collect();
    assert_eq!(
        states,
        vec![json!("ready"), json!("off"), json!("reauthorize")]
    );
    assert_eq!(r["senders"][0]["warmup"], Value::Null);
    // Only the ready one joins, and the others are told what to do.
    for (id, word) in [("g2", "first"), ("g3", "again")] {
        let (s, r) = p
            .post("/mailboxes", json!({ "connection": id, "kind": "gmail" }))
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{id}");
        let said = r["fields"]["connection"].as_str().unwrap();
        assert!(said.contains(word), "{said}");
        assert!(said.starts_with("Warm-up"), "{said}");
    }
    p.join("gmail", "g1", "ravi@acme.com").await;
    // An email sender needs no permission.
    p.join("smtp", "s1", "news@acme.com").await;
    let (_, list) = p.get("/mailboxes").await;
    let by = |email: &str| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["email"] == email)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (
            by("ravi@acme.com")["warmup"].clone(),
            by("ravi@acme.com")["connection"].clone()
        ),
        (json!("ready"), json!("g1"))
    );
    assert_eq!(by("news@acme.com")["warmup"], Value::Null);
    // The permission is taken back: the pool says so, and it is not told for a mailbox Integrations does not list.
    p.fake.set_warmup("g1", "reauthorize");
    let (_, list) = p.get("/mailboxes").await;
    assert_eq!(list["items"][0]["warmup"], "reauthorize");
    p.fake.set_accounts(&[], &[]);
    let (s, list) = p.get("/mailboxes").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(list["items"][0]["warmup"], Value::Null);
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_gmail_mailbox_is_signed_in_with_the_warmup_permission_from_the_warmup_screens() {
    let p = pool().await;
    p.fake.set_warmup("g2", "off");
    let (s, r) = p.post("/accounts/g2/authorize", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["url"], "https://accounts.google.com/authorize");
    // A connection that is not a Gmail mailbox of this organization is not found.
    for connection in ["nope", "s1"] {
        let (s, _) = p
            .post(&format!("/accounts/{connection}/authorize"), json!({}))
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{connection}");
    }
    // Another Gmail mailbox, signed in through the app of one that is connected.
    let (s, r) = p
        .post(
            "/accounts",
            json!({ "like": " g1 ", "name": " Warm-up two " }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["url"], "https://accounts.google.com/authorize");
    for (body, field) in [
        (json!({ "like": "g1", "name": "" }), "name"),
        (json!({ "like": "g1", "name": "x".repeat(61) }), "name"),
        (json!({ "like": "s1", "name": "Sales" }), "like"),
        (json!({ "like": "", "name": "Sales" }), "like"),
    ] {
        let (s, r) = p.post("/accounts", body.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(r["fields"][field].is_string(), "{body}: {r}");
    }
    let (s, _) = p
        .post(
            "/accounts",
            json!({ "like": "g1", "name": "A", "warmup": false }),
        )
        .await;
    assert!(s.is_client_error(), "no switch to leave the permission out");
    assert_eq!(
        *p.fake.signed_in.lock().unwrap(),
        vec![
            ("g2".to_owned(), String::new()),
            ("g1".to_owned(), "Warm-up two".to_owned())
        ]
    );
    p.w.h.drop().await;
}
