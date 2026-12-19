//! The limiter of a portal end to end: Tech's rules arrive by event, a caller over a limit gets 429, and the portal
//! says so.

use super::place::{Block, Book};
use super::rules::{Global, Rule};
use super::*;
use crate::testing::{Harness, member_event, org_event, sso};
use axum::http::Method;

const SUMMARY: &str = "/api/o/acme/summary";

fn rule(id: &str, limit: i64) -> Rule {
    Rule {
        id: id.into(),
        name: format!("Rule {id}"),
        limit,
        window_seconds: 3600,
        paths: vec!["/api/o/*/summary".into()],
        ..Rule::default()
    }
}

fn book(rules: Vec<Rule>) -> Book {
    Book {
        global: Global {
            enabled: true,
            default_message: "Slow down".into(),
            ..Global::default()
        },
        headers: true,
        log: true,
        alert_after: 10,
        rules,
        ..Book::default()
    }
}

async fn say(h: &Harness, source: &str, at: i64, book: Option<Book>) {
    let data = json!(Told { at, book });
    h.send(Envelope::new(RULES, source, "ops", "limits@tech", 0, data))
        .await;
}

async fn world(def: &str, portal: &str) -> Harness {
    let h = Harness::new(def, true, true).await;
    h.send(org_event("acme", 1, "Acme")).await;
    for (email, v) in [("max@acme.com", 1), ("asha@acme.com", 1)] {
        h.send(member_event("acme", email, "member", &[portal], v))
            .await;
    }
    h
}

async fn ask(h: &Harness, email: &str, ip: &str) -> (StatusCode, Value) {
    let who = sso(email, email.starts_with("root@"));
    h.call_with(Method::GET, SUMMARY, None, Some(&who), &[("x-real-ip", ip)])
        .await
}

#[tokio::test]
async fn techs_rules_work_in_every_portal() {
    let h = world(crate::testdata::SAMPLE, "crm").await;
    let mut watching = rule("w", 1);
    watching.mode = "monitor".into();
    let mut by_person = rule("p", 2);
    by_person.key_by = "user".into();
    by_person.message = Some("Wait an hour".into());
    let rules = vec![watching, by_person];
    // Only Tech may say it.
    say(&h, "crm", 5, Some(book(vec![rule("x", 0)]))).await;
    say(&h, "tech", 10, Some(book(rules.clone()))).await;
    say(&h, "tech", 9, Some(book(vec![rule("old", 0)]))).await;
    for _ in 0..2 {
        assert_eq!(ask(&h, "max@acme.com", "1.1.1.1").await.0, StatusCode::OK);
    }
    let (s, v) = ask(&h, "max@acme.com", "1.1.1.1").await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::TOO_MANY_REQUESTS, &json!("Wait an hour"))
    );
    assert_eq!(
        ask(&h, "max@acme.com", "2.2.2.2").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(ask(&h, "asha@acme.com", "3.3.3.3").await.0, StatusCode::OK);
    let mcp = h.call_with(
        Method::POST,
        "/mcp",
        Some(json!({})),
        None,
        &[("authorization", "Bearer dash_pat_secret")],
    );
    mcp.await;
    assert_eq!(
        h.call(Method::GET, "/health", None, None).await.0,
        StatusCode::OK
    );

    let told = h.told("crm.blocked-requests.created").await;
    let shown: Vec<_> = told
        .iter()
        .map(|v| (v["mode"].clone(), v["client"].clone(), v["hits"].clone()))
        .collect();
    assert_eq!(
        shown,
        [
            (json!("monitor"), json!("1.1.1.1"), json!(2)),
            (json!("enforce"), json!("max@acme.com"), json!(3)),
        ]
    );
    assert_eq!(
        (&told[1]["path"], &told[1]["app"]),
        (&json!(SUMMARY), &json!("crm"))
    );

    flush(&h.records).await.unwrap();
    let outbox = h.records.db.collection::<Document>(OUTBOX);
    let sent = outbox
        .find_one(doc! { "routingKey": "crm.traffic.snapshot" })
        .await
        .unwrap()
        .unwrap();
    assert!(
        !sent.to_string().contains("dash_pat_secret"),
        "no key leaves the portal"
    );
    let sent: Value = serde_json::from_str(sent.get_str("body").unwrap()).unwrap();
    let counts = sent["data"]["counts"].as_array().unwrap();
    let of = |kind: &str, name: &str| {
        counts
            .iter()
            .find(|c| c["kind"] == kind && c["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(of("system", "portal/crm")["requests"], 5);
    assert_eq!(of("system", "api/crm")["requests"], 1);
    assert_eq!(of("rule", "p")["refused"], 2);

    // Another process finds the rules in the database; somebody let in again may go on; then the rules are gone.
    let mut lifted = book(rules);
    let max = Block {
        client: "max@acme.com".into(),
        key_by: "user".into(),
        rule: "p".into(),
        since: DateTime::now().timestamp_millis(),
        until: None,
    };
    lifted.lifted = vec![max];
    say(&h, "tech", 11, Some(lifted)).await;
    assert_eq!(ask(&h, "max@acme.com", "4.4.4.4").await.0, StatusCode::OK);
    h.records.traffic.renew(Vec::new());
    assert!(h.records.traffic.idle());
    load(&h.records).await.unwrap();
    assert!(!h.records.traffic.idle());
    say(&h, "tech", 12, None).await;
    assert!(h.records.traffic.idle());
    h.drop().await;
}

#[tokio::test]
async fn answers_say_how_much_is_left() {
    let h = world(crate::testdata::SAMPLE, "crm").await;
    say(&h, "tech", 1, Some(book(vec![rule("a", 1)]))).await;
    let get = async |ip: &str| {
        let req = axum::http::Request::get("/api/o/acme/summary").header("x-real-ip", ip);
        let req = req.body(axum::body::Body::empty()).unwrap();
        tower::ServiceExt::oneshot(h.app.clone(), req)
            .await
            .unwrap()
    };
    let word =
        |res: &Response, k: &str| res.headers().get(k).map(|v| v.to_str().unwrap().to_owned());
    let res = get("9.9.9.9").await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(word(&res, "ratelimit-remaining").as_deref(), Some("0"));
    let res = get("9.9.9.9").await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(word(&res, "retry-after").is_some());
    assert_eq!(word(&res, "cache-control").as_deref(), Some("no-store"));
    h.drop().await;
}

#[tokio::test]
async fn a_platform_admin_can_always_undo_a_rule_in_tech() {
    let def = crate::testdata::SAMPLE.replacen(
        r#""id": "crm", "name": "CRM""#,
        r#""id": "tech", "name": "Tech""#,
        1,
    );
    let h = world(&def, "tech").await;
    say(&h, "tech", 1, Some(book(vec![rule("a", 1)]))).await;
    for _ in 0..3 {
        assert_eq!(
            ask(&h, "root@dashapp.cloud", "1.1.1.1").await.0,
            StatusCode::OK
        );
    }
    ask(&h, "max@acme.com", "1.1.1.1").await;
    assert_eq!(
        ask(&h, "max@acme.com", "1.1.1.1").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    h.drop().await;
}

#[test]
fn a_path_says_where_and_not_about_whom() {
    for (path, is) in [
        ("/api/o/acme/m/deals", "/api/o/acme/m/deals"),
        (
            "/api/o/acme/m/deals/675c1f2e9b1d4c0012345678",
            "/api/o/acme/m/deals/:id",
        ),
        ("/api/t/AbCdEf", "/api/t/:id"),
        ("/api/shared/AbCdEf", "/api/shared/:id"),
    ] {
        assert_eq!(pattern(path), is);
    }
}
