//! A portal that is closed for a while (`modes.rs`): who is kept out, who goes on, and what opens it again.

use super::mcp_people::{harness as with_people, status, token};
use super::{Harness, member_event, org_event, sso};
use crate::events::{self, Envelope};
use crate::modes::EVENT;
use crate::testdata::SAMPLE;
use crate::values::stamp;
use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use mongodb::bson::DateTime;
use serde_json::{Value, json};
use std::sync::Arc;

const SHUT: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
const DEALS: &str = "/api/o/acme/m/deals";

/// The moment `seconds` from now.
fn at(seconds: i64) -> String {
    let now = DateTime::now().timestamp_millis();
    stamp(DateTime::from_millis(now + seconds * 1000))
}

/// What Tech says, `ago` seconds ago.
fn told(ago: i64, closed: Value) -> Envelope {
    let data = json!({ "closed": closed, "at": at(-ago) });
    Envelope::new(EVENT, "tech", "platform", "", 0, data)
}

fn closed(portal: &str, message: &str, ends: Option<String>) -> Value {
    json!([{ "portal": "ecomm", "mode": "coming-soon", "message": "Soon", "endsAt": null },
        { "portal": portal, "mode": "maintenance", "message": message, "endsAt": ends }])
}

async fn harness() -> Harness {
    let h = Harness::new(SAMPLE, true, false).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", "asha@acme.com", "owner", &[], 1))
        .await;
    h
}

async fn mode(h: &Harness) -> Value {
    let (s, v) = h.get("/health").await;
    assert_eq!(s, StatusCode::OK);
    v["mode"].clone()
}

#[tokio::test]
async fn a_closed_portal_lets_only_platform_admins_in() {
    let h = harness().await;
    let (asha, root) = (sso("asha@acme.com", false), sso("root@dashapp.cloud", true));
    assert_eq!(mode(&h).await, "live");
    let (_, v) = h.call(Method::GET, "/api/session", None, Some(&root)).await;
    assert_eq!(v["portal"]["closed"], Value::Null);

    let back = at(3600);
    let news = told(0, closed("crm", "Back at noon.", Some(back.clone())));
    h.send(news).await;
    assert_eq!(mode(&h).await, "maintenance");
    let deal = json!({ "values": { "name": "Late" } });
    for (method, path, body) in [
        (Method::GET, "/api/session", None),
        (Method::GET, DEALS, None),
        (Method::POST, DEALS, Some(deal.clone())),
        (Method::GET, "/api/o/acme/live", None),
        (Method::GET, "/api/shared/abc", None),
    ] {
        let (s, v) = h.call(method, path, body, Some(&asha)).await;
        assert_eq!(s, SHUT, "{path}");
        let why = json!({ "error": "Back at noon.",
            "closed": { "mode": "maintenance", "message": "Back at noon.", "endsAt": back } });
        assert_eq!(v, why);
    }
    let res = h
        .raw(Method::GET, DEALS, Body::empty(), None, Some(&asha))
        .await;
    let wait: i64 = res.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((3500..=3601).contains(&wait), "{wait}");
    // Nobody signed in: the way to sign in stays, the rest does not.
    assert_eq!(h.get("/api/session").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(h.get(DEALS).await.0, SHUT);
    // An AI app's sign-in, where a portal has one, is not what is closed.
    let (s, _) = h.get("/api/oauth/request").await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Platform admins work on and see that it is closed.
    let (s, v) = h.call(Method::GET, "/api/session", None, Some(&root)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["portal"]["closed"]["message"], "Back at noon.");
    let (s, v) = h.call(Method::POST, DEALS, Some(deal), Some(&root)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    // Events are still handled.
    h.send(member_event("acme", "new@acme.com", "owner", &[], 1))
        .await;

    h.send(told(0, json!([]))).await;
    assert_eq!(mode(&h).await, "live");
    let new = sso("new@acme.com", false);
    let (s, _) = h.call(Method::GET, DEALS, None, Some(&new)).await;
    assert_eq!(s, StatusCode::OK);
    h.drop().await;
}

#[tokio::test]
async fn only_the_newest_word_of_tech_counts_and_it_survives_a_restart() {
    let h = harness().await;
    let note = |m: &str, ends| closed("crm", m, ends);
    // Not from Tech, not about the platform, or not readable.
    for (source, org) in [("crm", "platform"), ("tech", "acme")] {
        let mut ev = told(0, note("No", None));
        (ev.source, ev.org_id) = (source.into(), org.into());
        h.send(ev).await;
    }
    let body = |ev: &Envelope| serde_json::to_vec(ev).unwrap();
    let mut forged = told(0, note("No", None));
    forged.source = "crm".into();
    assert!(
        events::handle_bytes(&h.records, &forged.kind, &body(&forged))
            .await
            .is_err()
    );
    let mut odd = told(0, note("No", Some("soon".into())));
    assert!(events::handle(&h.records, &odd).await.is_err());
    odd.data = json!({ "closed": "crm" });
    assert!(events::handle(&h.records, &odd).await.is_err());
    assert_eq!(mode(&h).await, "live");

    h.send(told(10, note("", None))).await;
    assert_eq!(mode(&h).await, "maintenance");
    // The queue brings an older one late, and the same one twice.
    h.send(told(20, json!([]))).await;
    h.send(told(10, note("", None))).await;
    assert_eq!(mode(&h).await, "maintenance");
    let (_, v) = h.get(DEALS).await;
    let said = "CRM is closed for maintenance. Please come back later.";
    assert_eq!(v["error"], said);

    // A restart reads it again.
    h.records.mode.set(None);
    crate::modes::load(&h.records).await.unwrap();
    assert_eq!(mode(&h).await, "maintenance");

    // An end that passed opens it by itself.
    h.send(told(5, note("Short", Some(at(-1))))).await;
    assert_eq!(mode(&h).await, "live");
    let soon = json!([{ "portal": "crm", "mode": "coming-soon", "message": "" }]);
    h.send(told(4, soon)).await;
    assert_eq!(h.get(DEALS).await.1["error"], "CRM is not open yet.");
    h.drop().await;
}

#[tokio::test]
async fn tech_is_never_closed() {
    let tech = SAMPLE.replacen(r#""id": "crm""#, r#""id": "tech""#, 1);
    let h = Harness::new(&tech, true, false).await;
    assert!(!events::bindings(&h.records).contains(&EVENT.to_owned()));
    h.send(told(0, closed("tech", "No way back", None))).await;
    assert_eq!(mode(&h).await, "live");
    h.drop().await;
}

#[tokio::test]
async fn ai_apps_wait_too() {
    let mut h = with_people().await;
    let secret = "operator-token-0123456789abcdef";
    let mut cfg = (*h.state.cfg).clone();
    cfg.mcp_token = Some(secret.into());
    h.state.cfg = Arc::new(cfg);
    h.app = crate::app(h.state.clone());
    let mine = token(&h, "asha@acme.com", "mcp:read");
    assert_eq!(status(&h, &mine).await.0, StatusCode::OK);
    h.send(told(0, closed("employee", "Moving house.", None)))
        .await;
    let (s, v) = status(&h, &mine).await;
    assert_eq!(s, SHUT);
    assert!(v.contains("Moving house."), "{v}");
    let (s, _) = status(&h, "not a token").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(status(&h, secret).await.0, StatusCode::OK, "the operator");
    h.send(told(0, json!([]))).await;
    assert_eq!(status(&h, &mine).await.0, StatusCode::OK);
    h.drop().await;
}
