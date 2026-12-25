use crate::tests::{ORG, World, world};
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use portal_engine::bell::TEST_KEY;
use portal_engine::events::Envelope;
use portal_engine::internal::records_token;
use portal_engine::testing::member_event;
use serde_json::{Value, json};
use tower::ServiceExt;

const ASHA: &str = "asha@acme.com";
/// Belongs to the organization, and has no Employee portal.
const NINA: &str = "nina@acme.com";

impl World {
    async fn asks(&self, token: &str, who: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let req = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(format!("/api/internal/o/{path}"))
            .header("authorization", format!("Bearer {token}"))
            .header("x-internal-service", "crm")
            .header("x-portal-request", "1")
            .header("x-internal-actor", who)
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let app = portal_engine::http::router(self.h.state.clone());
        let res = app.oneshot(req).await.unwrap();
        let status = res.status().as_u16();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    async fn mail(&self, id: &str, source: Value, values: Value) {
        let data =
            json!({ "id": id, "title": "", "changed": [], "source": source, "values": values });
        let kind = crate::bell::WRITTEN;
        let ev = Envelope::new(kind, "communications", ORG, "x@acme.com", 0, data);
        self.h.send(ev.clone()).await;
        self.h.send(ev).await;
    }
}

#[tokio::test]
async fn other_portals_show_a_person_the_notices_kept_here() {
    let w = world().await;
    w.h.send(member_event(ORG, NINA, "member", &["crm"], 1))
        .await;
    let letter = |to: &str, subject: &str| json!({ "recipient": to, "channel": "email", "category": "support", "subject": subject });
    let ticket = || json!("support.outbox:o1");
    w.mail("m1", ticket(), letter(NINA, "Ticket 12 is yours"))
        .await;
    w.mail(
        "m2",
        json!("logs.alert-messages:a1"),
        letter(NINA, "CRM is slow"),
    )
    .await;
    // Nobody here; no portal asked for it; told here already; a code; by phone; to many; without a subject.
    w.mail("m3", ticket(), letter("someone@else.com", "Hello"))
        .await;
    w.mail("m4", Value::Null, letter(NINA, "Lunch?")).await;
    w.mail("m5", json!("employee.notices:n1"), letter(NINA, "Leave"))
        .await;
    for (key, value) in [
        ("secret", json!(true)),
        ("channel", json!("sms")),
        ("category", json!("marketing")),
        ("subject", json!("")),
    ] {
        let mut v = letter(NINA, "Not this");
        v[key] = value;
        w.mail(&format!("m-{key}"), ticket(), v).await;
    }

    let token = records_token(TEST_KEY, "crm");
    let all = format!("{ORG}/notices");
    let (s, v) = w.asks(&token, NINA, &all, None).await;
    assert_eq!((s, &v["unread"]), (200, &json!(2)), "{v}");
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["title"], "CRM is slow", "newest first");
    assert_eq!(items[1]["title"], "Ticket 12 is yours");
    assert_eq!(
        items[1]["detail"],
        "From Support. The whole message is in your email."
    );
    assert!(items[1]["href"].as_str().unwrap().ends_with("/o/acme"));

    let read = format!("{all}/read");
    let one = json!({ "id": items[0]["id"] });
    let (_, v) = w.asks(&token, NINA, &read, Some(one.clone())).await;
    assert_eq!(v["unread"], 1, "{v}");
    assert_eq!(v["items"][0]["unread"], false);
    let (s, _) = w.asks(&token, ASHA, &read, Some(one)).await;
    assert_eq!(s, 404, "somebody else's");
    let (_, v) = w.asks(&token, NINA, &read, Some(json!({}))).await;
    assert_eq!(v["unread"], 0);

    let (s, _) = w.asks(&token, "someone@else.com", &all, None).await;
    assert_eq!(s, 403);
    let wrong = records_token(TEST_KEY, "hr");
    assert_eq!(w.asks(&wrong, NINA, &all, None).await.0, 401);
    w.h.drop().await;
}
