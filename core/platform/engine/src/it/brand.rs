//! An organization's brand (`brand.rs`): taken from Admin, in the session, its pictures, and in the emails that go out.

use super::{Harness, member_event, org_event, sso};
use crate::brand::EVENT;
use crate::events::Envelope;
use crate::extension::{BoxFuture, Extension};
use crate::records::Records;
use crate::testdata::SAMPLE;
use axum::body::Body;
use axum::http::{Method, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const ASHA: &str = "asha@acme.com";
/// A PNG of one pixel's header, enough to tell what it is.
const PNG: &str = "iVBORw0KGgo=";

fn brand(org: &str, at: &str, values: Value) -> Envelope {
    let mut ev = Envelope::new(EVENT, "admin", org, "", 0, json!({ "values": values }));
    ev.occurred_at = at.into();
    ev
}

#[tokio::test]
async fn every_portal_shows_the_brand_of_its_organization() {
    let h = Harness::new(SAMPLE, true, false).await;
    for org in ["acme", "globex"] {
        h.send(org_event(org, 1, org)).await;
        h.send(member_event(org, ASHA, "owner", &[], 1)).await;
    }
    let me = sso(ASHA, false);
    let session = async || {
        let (_, v) = h.call(Method::GET, "/api/session", None, Some(&me)).await;
        v["orgs"].clone()
    };
    assert!(session().await[0]["brand"].is_null());
    let values = json!({ "name": "Acme Foods", "primary": "#0f766e", "tokens": { "dark": { "surface": "#101010" } },
        "pictures": { "logo": PNG, "favicon": "bm90IGEgcGljdHVyZQ==" } });
    h.send(brand("acme", "2026-12-19T10:00:00.000Z", values))
        .await;
    // An older word, and one that Admin did not send, change nothing.
    h.send(brand(
        "acme",
        "2026-12-19T09:00:00.000Z",
        json!({ "name": "Old" }),
    ))
    .await;
    let mut stranger = brand(
        "acme",
        "2026-12-19T11:00:00.000Z",
        json!({ "name": "Evil" }),
    );
    stranger.source = "crm".into();
    h.send(stranger).await;

    let orgs = session().await;
    let b = &orgs[0]["brand"];
    assert_eq!(
        (&b["name"], &b["primary"]),
        (&json!("Acme Foods"), &json!("#0f766e"))
    );
    assert_eq!(b["tokens"]["dark"]["surface"], "#101010");
    assert!(b["favicon"].is_null(), "not a picture");
    assert!(orgs[1]["brand"].is_null(), "another organization");

    // Emails show it too, so it needs no sign-in.
    let path = b["logo"].as_str().unwrap();
    let res = h.raw(Method::GET, path, Body::empty(), None, None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/png");
    let kept = res.headers()["cache-control"].to_str().unwrap();
    assert!(kept.contains("immutable"));
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.starts_with(b"\x89PNG"));
    let res = h
        .raw(Method::GET, "/brand/00ff", Body::empty(), None, None)
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    h.drop().await;
}

/// Keeps the bodies it was asked to send.
#[derive(Default)]
struct Sender(Mutex<Vec<String>>);

impl Extension for Sender {
    fn on_event<'a>(
        &'a self,
        _: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if let Some(body) = ev.data["values"]["body"].as_str() {
                self.0.lock().unwrap().push(body.to_owned());
            }
            Ok(())
        })
    }
}

#[tokio::test]
async fn emails_go_out_in_the_organizations_frame() {
    let def = SAMPLE.replacen("\"crm\"", "\"integrations\"", 1);
    let sender = Arc::new(Sender::default());
    let h = Harness::with_ext(&def, true, false, Some(sender.clone())).await;
    let ask = |org: &str, change: Value| {
        let mut values = json!({ "channel": "email", "status": "queued", "body": "<p>Hello</p>" });
        let more = change.as_object().unwrap().clone();
        values.as_object_mut().unwrap().extend(more);
        Envelope::new(
            "communications.messages.created",
            "communications",
            org,
            "",
            0,
            json!({ "values": values }),
        )
    };
    let sent = async |ev: Envelope| {
        h.send(ev).await;
        sender.0.lock().unwrap().pop().unwrap()
    };
    assert_eq!(sent(ask("acme", json!({}))).await, "<p>Hello</p>");
    let look = json!({ "name": "Acme Foods", "pictures": { "emailLogo": PNG } });
    h.send(brand("acme", "2026-12-19T10:00:00.000Z", look))
        .await;
    let body = sent(ask("acme", json!({}))).await;
    assert!(
        body.contains("<p>Hello</p>") && body.contains("alt=\"Acme Foods\""),
        "{body}"
    );
    assert!(body.contains("src=\"http://localhost:"), "a whole address");
    for other in [
        ask("globex", json!({})),
        ask("acme", json!({ "channel": "sms" })),
        ask("acme", json!({ "status": "sent" })),
        ask("acme", json!({ "template": "welcome" })),
    ] {
        assert_eq!(sent(other).await, "<p>Hello</p>");
    }
    h.drop().await;
}
