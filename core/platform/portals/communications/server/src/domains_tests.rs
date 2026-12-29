//! The daily check of the domains email goes out from, with a provider and a name system that answer from tables.

use crate::domains;
use crate::tests::{ORG, world};
use crate::warmup::{self, fakes};
use axum::http::StatusCode;
use portal_engine::testing::member_event;
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;
/// Far ahead (the year 2100): the routes ask with the real time, which must not be later than the rounds of these tests.
const T0: i64 = 4_102_444_800_000;

#[tokio::test]
async fn a_domain_that_got_worse_is_told_to_those_who_run_the_organization() {
    let (w, _, _) = world().await;
    for (email, role) in [("owner@acme.com", "owner"), ("ravi@acme.com", "member")] {
        let one = member_event(ORG, email, role, &["communications"], 1);
        w.h.send(one).await;
    }
    let r = &w.h.records;
    let (fake, dns) = fakes::install(r);
    fake.set_accounts(
        &[("g1", "me@gmail.com")],
        &[("c1", "news@acme.test"), ("c2", "Shop <shop@ACME.test>")],
    );
    dns.healthy("acme.test");
    let svc = warmup::stack(r);
    let round = async |at: i64| domains::round(r, ORG, &svc, at).await.unwrap();
    let mails = async || -> Vec<Value> {
        let (_, v) = w.get("/m/messages?pageSize=100").await;
        let all = v["items"].as_array().unwrap().clone();
        all.into_iter()
            .filter(|m| {
                m["values"]["subject"]
                    .as_str()
                    .unwrap_or_default()
                    .contains(" dropped from ")
            })
            .collect()
    };

    round(T0).await;
    let (s, v) = w.get("/email/domains").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // Nobody here can change the records of a public mailbox.
    assert_eq!(v["items"].as_array().unwrap().len(), 1, "{v}");
    let one = &v["items"][0];
    assert_eq!(
        (&one["domain"], &one["score"], &one["before"]),
        (&json!("acme.test"), &json!(100), &Value::Null)
    );

    // A lookup that breaks once is no news.
    let dmarc = "_dmarc.acme.test";
    dns.broken.lock().unwrap().insert(dmarc.into());
    round(T0 + HOUR).await;
    round(T0 + 24 * HOUR).await;
    let (_, v) = w.get("/email/domains").await;
    assert_eq!(v["items"][0]["score"], 100, "{v}");
    dns.broken.lock().unwrap().clear();
    round(T0 + 25 * HOUR).await;
    assert!(mails().await.is_empty());

    // A record that is gone is.
    dns.txt.lock().unwrap().remove(dmarc);
    round(T0 + 49 * HOUR).await;
    round(T0 + 50 * HOUR).await;
    let (_, v) = w.get("/email/domains").await;
    let one = &v["items"][0];
    assert!(
        one["score"].as_i64().unwrap() < 100 && one["before"] == 100,
        "{v}"
    );
    let told = mails().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["values"]["recipient"], "owner@acme.com");
    let body = told[0]["values"]["body"].as_str().unwrap();
    assert!(body.contains("DMARC is missing"), "{body}");
    assert!(
        told[0]["values"]["subject"]
            .as_str()
            .unwrap()
            .starts_with("acme.test dropped from 100 to")
    );
    round(T0 + 74 * HOUR).await;
    assert_eq!(mails().await.len(), 1, "once per drop");

    // The connection is gone, and so is its domain.
    fake.set_accounts(&[], &[("c3", "a@other.test")]);
    round(T0 + 99 * HOUR).await;
    let (_, v) = w.get("/email/domains").await;
    assert_eq!(v["items"][0]["domain"], "other.test");
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_checks_a_sending_domain_now() {
    let (w, _, _) = world().await;
    let (fake, dns) = fakes::install(&w.h.records);
    fake.set_accounts(&[], &[("c1", "news@acme.test")]);
    let (_, v) = w.get("/email/domains").await;
    assert_eq!(v["items"][0]["score"], Value::Null, "{v}");
    dns.healthy("acme.test");
    let check = async |name: &str| {
        w.post("/email/domains/check", json!({ "domain": name }))
            .await
    };
    let (s, v) = check(" Acme.test").await;
    assert_eq!((s, &v["score"]), (StatusCode::OK, &json!(100)), "{v}");
    // Somebody is looking: a lower score counts at once.
    dns.mx.lock().unwrap().clear();
    let (_, v) = check("acme.test").await;
    assert!(
        v["score"].as_i64().unwrap() < 100 && v["before"] == 100,
        "{v}"
    );
    let (s, v) = check("someone-else.test").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["domain"].is_string(), "{v}");

    let mut mcp = w.h.mcp().await;
    let org = json!({ "org": ORG });
    let all = mcp.call("list_sending_domains", org).await.unwrap();
    assert_eq!(all["items"][0]["domain"], "acme.test");
    let one = json!({ "org": ORG, "domain": "acme.test" });
    let now = mcp.call("check_sending_domain", one).await.unwrap();
    assert_eq!(now["mx"]["ok"], false);
    w.h.drop().await;
}
