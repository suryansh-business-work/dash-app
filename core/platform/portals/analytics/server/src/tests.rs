//! The Analytics API end to end against MongoDB (`TEST_MONGODB_URI`): an app sends events with an ingestion key and
//! the product views read them back; the business dashboards read records; alerts trip and queue a notice; mails go
//! out on schedule, once.

use crate::Analytics;
use crate::intake::KEY_HEADER;
use crate::mails;
use crate::period::iso;
use crate::store;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tower::ServiceExt;

mod components;
mod control;
mod dashapp;
mod data;
mod departments;
mod own;
mod pictures;
mod places;
mod plan;
mod saved;
mod team;
mod technical;
mod visitors;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";
const MINUTE: i64 = 60_000;

struct World {
    h: Harness,
    owner: String,
    member: String,
}

impl World {
    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(&self.owner, Method::GET, path, None).await
    }

    async fn ingest(
        &self,
        key: Option<&str>,
        origin: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri("/api/analytics/ingest")
            .header("content-type", "application/json");
        // A browser on another site sends no x-portal-request; the route needs none.
        if origin.is_none() {
            req = req.header("x-portal-request", "1");
        }
        if let Some(k) = key {
            req = req.header(KEY_HEADER, k);
        }
        if let Some(o) = origin {
            req = req.header("origin", o);
        }
        let res = self
            .h
            .app
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("olga@acme.com"))
            .await
            .unwrap()
            .id
    }

    async fn deliveries(&self) -> Vec<Value> {
        let (_, page) = self.get("/m/deliveries?pageSize=100").await;
        page["items"].as_array().cloned().unwrap_or_default()
    }

    async fn key_for(&self, source: &str) -> String {
        let (s, made) = self
            .call(
                &self.owner,
                Method::POST,
                "/analytics/keys",
                Some(json!({ "sourceId": source })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{made}");
        made["key"].as_str().unwrap().to_owned()
    }
}

async fn world() -> World {
    world_with(false).await
}

/// With `events`, what the portal tells the others waits in its outbox.
async fn world_with(events: bool) -> World {
    let h = Harness::with_ext(
        DEFINITION,
        true,
        events,
        Some(Arc::new(Analytics::new(
            "https://analytics.example.test".into(),
        ))),
    )
    .await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(
        ORG,
        "olga@acme.com",
        "owner",
        &["analytics"],
        1,
    ))
    .await;
    h.send(member_event(
        ORG,
        "max@acme.com",
        "member",
        &["analytics"],
        1,
    ))
    .await;
    World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
    }
}

fn ago(minutes: i64) -> String {
    iso(store::now() - minutes * MINUTE)
}

/// A visit: a signed-out look at Home, sign-up, then Checkout and a purchase.
fn visit() -> Value {
    json!({
        "deviceId": "dev-1",
        "events": [
            { "eventName": "screen_view", "clientEventId": "e1", "sessionId": "s1", "occurredAt": ago(30), "platform": "web", "screenName": "Home" },
            { "eventName": "element_click", "clientEventId": "e2", "sessionId": "s1", "occurredAt": ago(29), "platform": "web", "screenName": "Home", "elementId": "cta", "elementName": "Start" },
            { "eventName": "sign_up", "clientEventId": "e3", "sessionId": "s1", "occurredAt": ago(28), "platform": "web", "userId": "u-1" },
            { "eventName": "screen_view", "clientEventId": "e4", "sessionId": "s1", "occurredAt": ago(27), "platform": "web", "screenName": "Checkout", "previousScreen": "Home", "userId": "u-1" },
            { "eventName": "purchase", "clientEventId": "e5", "sessionId": "s1", "occurredAt": ago(26), "platform": "web", "userId": "u-1",
              "properties": { "plan": "pro", "card_number": "4111111111111111" } },
        ]
    })
}

#[tokio::test]
async fn an_app_sends_events_with_a_key_and_the_product_views_read_them() {
    let w = world().await;
    let source = w
        .seed(
            "sources",
            json!({ "name": "Web app", "kind": "web-app", "status": "active" }),
        )
        .await;

    // Keys are for owners and admins, made for a source, and shown once.
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/analytics/keys",
            Some(json!({ "sourceId": source })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.owner,
            Method::POST,
            "/analytics/keys",
            Some(json!({ "sourceId": "nope" })),
        )
        .await;
    assert_eq!(
        (s, bad["fields"]["sourceId"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("Choose a source."))
    );
    let key = w.key_for(&source).await;
    let (_, listed) = w.get("/analytics/keys").await;
    assert_eq!(listed["keys"][0]["prefix"], &key[..12]);
    assert!(
        !listed.to_string().contains(&key),
        "the key itself is never listed"
    );

    // No key and a wrong key are refused, also from a browser on another site; with the key, another site gets
    // through the write guard (this batch is refused only for its content).
    assert_eq!(
        w.ingest(None, None, visit()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.ingest(
            Some("pak_wrong"),
            Some("https://shop.example.test"),
            visit()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.ingest(
            Some(&key),
            Some("https://shop.example.test"),
            json!({ "events": [{ "eventName": "Bad Name" }] })
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (s, invalid) = w
        .ingest(
            Some(&key),
            None,
            json!({ "events": [{ "eventName": "Bad Name" }] }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        invalid["fields"]["events.0.eventName"],
        "Event names are snake_case"
    );

    let (s, took) = w.ingest(Some(&key), None, visit()).await;
    assert_eq!(
        (s, took["accepted"].as_u64(), took["duplicates"].as_u64()),
        (StatusCode::ACCEPTED, Some(5), Some(0))
    );
    // A retry of the same batch stores nothing twice.
    let (_, again) = w.ingest(Some(&key), None, visit()).await;
    assert_eq!(
        (again["accepted"].as_u64(), again["duplicates"].as_u64()),
        (Some(0), Some(5))
    );
    let stored = store::coll(&w.h.records.db, store::EVENTS)
        .find_one(doc! { "clientEventId": "e5" })
        .await
        .unwrap()
        .unwrap();
    let props = stored.get_document("properties").unwrap();
    assert_eq!(
        (props.get_str("plan"), props.contains_key("card_number")),
        (Ok("pro"), false)
    );

    // The product views.
    let (s, overview) = w.get("/analytics/product?days=7").await;
    assert_eq!(s, StatusCode::OK, "{overview}");
    assert_eq!(overview["overview"]["now"]["events"], 5);
    assert_eq!(overview["overview"]["now"]["sessions"], 1);
    // The signed-out start of the visit is the same person once the device signed in.
    assert_eq!(overview["overview"]["now"]["activeUsers"], 1);
    let (_, screens) = w.get("/analytics/screens?days=7&name=Home").await;
    assert_eq!(screens["screens"].as_array().unwrap().len(), 2);
    assert_eq!(screens["detail"]["nextScreens"][0]["key"], "Checkout");
    let (_, elements) = w.get("/analytics/elements?days=7").await;
    assert_eq!(elements["elements"][0]["clicks"], 1);
    let (_, events) = w.get("/analytics/events?days=7&name=purchase").await;
    assert_eq!(events["events"].as_array().unwrap().len(), 4);
    assert_eq!(events["recent"][0]["actor"], "u-1");
    let (s, funnel) = w
        .call(
            &w.owner,
            Method::POST,
            "/analytics/funnel?days=7",
            Some(json!({ "steps": "screen:Home\nevent:sign_up\nevent:purchase", "windowDays": 1 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{funnel}");
    let entered: Vec<i64> = funnel["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["entered"].as_i64().unwrap())
        .collect();
    assert_eq!(entered, vec![1, 1, 1]);
    let (s, one) = w
        .call(
            &w.owner,
            Method::POST,
            "/analytics/funnel?days=7",
            Some(json!({ "steps": "screen:Home" })),
        )
        .await;
    assert_eq!(
        (s, one["fields"]["steps"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("A funnel has 2 to 8 steps.")
        )
    );
    let (s, retention) = w.get("/analytics/retention?days=7").await;
    assert_eq!(s, StatusCode::OK, "{retention}");
    assert_eq!(retention["retention"]["rows"][0]["size"], 1);
    let (_, time) = w.get("/analytics/time-spent?days=7").await;
    assert_eq!(time["timeSpent"]["sessions"], 1);
    let (_, users) = w.get("/analytics/users?days=7&q=u-").await;
    assert_eq!(users["users"][0]["actor"], "u-1");
    let (s, profile) = w.get("/analytics/users/u-1").await;
    assert_eq!(s, StatusCode::OK, "{profile}");
    assert_eq!(profile["appTime"]["lifetimeSessions"], 1);
    let (_, session) = w.get("/analytics/sessions/s1").await;
    assert_eq!(session["events"].as_array().unwrap().len(), 5);
    assert_eq!(session["session"]["entryScreen"], "Home");
    let (s, _) = w.get("/analytics/product?days=7&platform=tv").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // The growth funnel reads the same sign-up and purchase.
    let (_, growth) = w.get("/analytics/board/growth?days=7").await;
    let tiles = growth["board"]["tiles"].as_array().unwrap();
    let signups = tiles.iter().find(|t| t["key"] == "growth-signups").unwrap();
    assert_eq!(signups["value"], 1.0);

    // A paused source, then a revoked key, stop taking events.
    let (_, page) = w.get("/m/sources").await;
    let version = page["items"][0]["version"].as_i64().unwrap();
    let (s, _) = w
        .call(&w.owner, Method::PUT, &format!("/m/sources/{source}"), Some(json!({ "values": { "name": "Web app", "kind": "web-app", "status": "paused" }, "version": version })))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        w.ingest(Some(&key), None, visit()).await.0,
        StatusCode::FORBIDDEN
    );
    let id = listed["keys"][0]["id"].as_str().unwrap();
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/analytics/keys/{id}/revoke"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        w.ingest(Some(&key), None, visit()).await.0,
        StatusCode::UNAUTHORIZED
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_business_dashboards_read_records() {
    let w = world().await;
    let today = crate::period::day_key(store::now(), 0);
    w.seed("revenue", json!({ "reference": "P-1", "customer": "Asha", "amount": 1000, "status": "captured", "method": "card", "paidOn": today })).await;
    w.seed("revenue", json!({ "reference": "P-2", "customer": "Ravi", "amount": 500, "status": "refunded", "method": "upi", "paidOn": today, "refundedOn": today })).await;
    w.seed(
        "revenue",
        json!({ "reference": "P-3", "amount": 200, "status": "failed", "paidOn": today }),
    )
    .await;
    w.seed("costs", json!({ "description": "Tokens", "provider": "OpenAI", "category": "ai", "amount": 300, "date": today })).await;
    w.seed("costs", json!({ "description": "WhatsApp", "provider": "Meta", "category": "messaging", "amount": 100, "date": today })).await;
    w.seed("test-runs", json!({ "name": "ci", "suite": "unit", "status": "passed", "startedAt": ago(60), "tests": 10, "testsPassed": 10, "testsFailed": 0, "lineCoverage": 80 })).await;
    w.seed("test-runs", json!({ "name": "ci", "suite": "unit", "status": "failed", "startedAt": ago(30), "tests": 10, "testsPassed": 8, "testsFailed": 2 })).await;

    let tile = |b: &Value, key: &str| {
        b["board"]["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["key"] == key)
            .cloned()
            .unwrap()
    };
    let (s, revenue) = w.get("/analytics/board/revenue?days=30").await;
    assert_eq!(s, StatusCode::OK, "{revenue}");
    assert_eq!(tile(&revenue, "revenue-collected")["value"], 1500.0);
    assert_eq!(tile(&revenue, "revenue-refund-rate")["value"], 33.3);
    assert_eq!(tile(&revenue, "revenue-net")["value"], 1000.0);
    assert_eq!(tile(&revenue, "revenue-success-rate")["value"], 66.7);
    let (_, costs) = w.get("/analytics/board/costs?days=30").await;
    assert_eq!(
        (
            tile(&costs, "costs-total")["value"].clone(),
            tile(&costs, "costs-ai")["value"].clone()
        ),
        (json!(400.0), json!(300.0))
    );
    assert_eq!(
        w.get("/analytics/board/testing?days=7").await.0,
        StatusCode::FORBIDDEN,
        "test runs are the platform team's"
    );
    let root = sso("root@dashapp.cloud", true);
    let board = async |q: &str| {
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/analytics/board/testing?{q}"),
            None,
            Some(&root),
        )
        .await
    };
    let (_, testing) = board("days=7&suite=unit").await;
    assert_eq!(tile(&testing, "testing-run-pass-rate")["value"], 50.0);
    assert_eq!(tile(&testing, "testing-test-pass-rate")["value"], 90.0);
    assert_eq!(tile(&testing, "testing-coverage")["value"], 80.0);
    assert_eq!(
        w.get("/analytics/board/pets?days=7").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(board("suite=load").await.0, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn an_invoice_paid_in_finance_becomes_a_payment() {
    let w = world().await;
    let ev = Envelope::new(
        "finance.invoices.updated",
        "finance",
        ORG,
        "olga@acme.com",
        0,
        json!({ "id": "i1", "title": "INV-7", "values": { "number": "INV-7", "customer": "Globex", "amount": 2500, "status": "paid", "paidOn": "2026-12-01" }, "changed": ["status"], "source": null }),
    );
    w.h.send(ev).await;
    let (_, page) = w.get("/m/revenue").await;
    let item = &page["items"][0]["values"];
    assert_eq!(
        (
            item["reference"].as_str(),
            item["notes"].as_str(),
            item["amount"].as_f64(),
            item["status"].as_str()
        ),
        // The invoice id is the reference (invoices made from CRM deals have no number); the number goes in the notes.
        (Some("i1"), Some("INV-7"), Some(2500.0), Some("captured"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_alert_trips_queues_a_notice_and_reminds_only_when_owed() {
    let w = world().await;
    let today = crate::period::day_key(store::now(), 0);
    w.seed(
        "revenue",
        json!({ "reference": "P-1", "amount": 1000, "status": "captured", "paidOn": today }),
    )
    .await;
    let alert = w
        .seed("alerts", json!({ "name": "Big day", "tile": "revenue-collected", "condition": "above", "threshold": 500, "days": "7", "recipients": ["olga@acme.com"], "active": true }))
        .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/analytics/alerts/{alert}/check"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, out) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/analytics/alerts/{alert}/check"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(
        (
            out["status"].as_str(),
            out["value"].as_f64(),
            out["notified"].as_bool()
        ),
        (Some("triggered"), Some(1000.0), Some(true))
    );
    let sent = w.deliveries().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["values"]["subject"], "Alert: Big day");
    assert_eq!(sent[0]["values"]["recipient"], "olga@acme.com");
    let (_, state) = w.get("/analytics/alerts/state").await;
    assert_eq!(state[&alert]["status"], "triggered");

    // The hourly check skips an alert checked within the hour, and does not repeat a notice inside the day.
    let link = |org: &str| format!("https://analytics.example.test/o/{org}");
    let checked = crate::alerts::check_due(&w.h.records, store::now(), link).await;
    assert_eq!(checked, 0);
    let later = store::now() + 2 * 3_600_000;
    assert_eq!(crate::alerts::check_due(&w.h.records, later, link).await, 1);
    assert_eq!(w.deliveries().await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn mails_go_out_on_schedule_once() {
    let w = world().await;
    let (s, bad) = w
        .call(
            &w.owner,
            Method::PUT,
            "/analytics/mail-settings",
            Some(json!({ "enabled": true, "time": "9am", "weekday": 1, "offset": 0 })),
        )
        .await;
    assert_eq!(
        (s, bad["fields"]["time"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Use a time like 09:00.")
        )
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/analytics/mail-settings",
            Some(json!({ "enabled": true, "time": "00:00", "weekday": 1, "offset": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, saved) = w
        .call(
            &w.owner,
            Method::PUT,
            "/analytics/mail-settings",
            Some(json!({ "enabled": true, "time": "00:00", "weekday": 1, "offset": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(w.get("/analytics/mail-settings").await.1["time"], "00:00");

    let sub = w.seed("mail-subscribers", json!({ "name": "Olga", "email": "olga@acme.com", "pages": ["revenue", "costs"], "frequency": "daily", "days": "7", "active": true })).await;
    // Sent by hand.
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/analytics/mail-subscribers/{sub}/send"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let sent = w.deliveries().await;
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0]["values"]["body"]
            .as_str()
            .unwrap()
            .contains(">Revenue</h2>")
    );
    assert_eq!(sent[0]["values"]["kind"], "report");

    // Last sent two days ago: today's midnight mail is owed, once.
    store::coll(&w.h.records.db, store::MAIL_STATE)
        .update_one(
            doc! { "orgId": ORG, "recordId": &sub },
            doc! { "$set": { "lastSentAt": DateTime::from_millis(store::now() - 2 * 86_400_000) } },
        )
        .await
        .unwrap();
    let link = |org: &str| format!("https://analytics.example.test/o/{org}");
    assert_eq!(mails::run_due(&w.h.records, store::now(), link).await, 1);
    assert_eq!(mails::run_due(&w.h.records, store::now(), link).await, 0);
    assert_eq!(w.deliveries().await.len(), 2);

    // A deleted organization's mails stop and its keys stop working.
    w.h.send(Envelope::new(
        "superadmin.org.deleted",
        "superadmin",
        ORG,
        "root@dashapp.cloud",
        0,
        json!({ "slug": ORG }),
    ))
    .await;
    let settings: Option<Document> = store::coll(&w.h.records.db, store::MAIL_SETTINGS)
        .find_one(doc! { "orgId": ORG })
        .await
        .unwrap();
    assert_eq!(settings.unwrap().get_bool("enabled"), Ok(false));
    w.h.drop().await;
}
