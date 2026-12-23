//! Calls people make to the organization's number: each carrier's post becomes one `integrations.inbound-calls.created`.

use crate::inbound_tests::{harness, outside, sent};
use crate::mock_tests::{conn, mock};
use crate::rings::{Ring, read};
use crate::routes_tests::{LIST, add};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

fn ring(provider: &str, post: Value) -> Option<Ring> {
    read(&conn(provider, json!({}), json!({})), &post)
}

#[test]
fn reads_the_ringing_call_of_each_carrier() {
    let twilio = ring(
        "twilio-voice",
        json!({ "CallSid": "CA1", "CallStatus": "ringing", "Direction": "inbound", "From": "+919876543210",
            "To": "+14155550100", "CallerName": "Asha" }),
    )
    .unwrap();
    assert_eq!(
        twilio,
        Ring {
            from: "+919876543210".into(),
            to: "+14155550100".into(),
            reference: "CA1".into(),
            name: "Asha".into(),
        }
    );
    let plivo = ring(
        "plivo-voice",
        json!({ "CallUUID": "u1", "Direction": "inbound", "Event": "StartApp", "From": "919876543210", "To": "911234567890" }),
    )
    .unwrap();
    assert_eq!(
        (plivo.reference.as_str(), plivo.from.as_str()),
        ("u1", "919876543210")
    );
    let exotel = ring(
        "exotel",
        json!({ "CallSid": "e1", "Direction": "incoming", "CallFrom": "09876543210", "CallTo": "08012345678" }),
    )
    .unwrap();
    assert_eq!(
        (
            exotel.from.as_str(),
            exotel.to.as_str(),
            exotel.name.as_str()
        ),
        ("09876543210", "08012345678", "")
    );
}

#[test]
fn everything_else_is_no_ring() {
    let inbound = |extra: Value| {
        let mut v = json!({ "CallSid": "CA1", "Direction": "inbound", "From": "+919876543210", "To": "+14155550100" });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    // The end of a call, a call somebody made out, a post without caller or id, and other kinds of provider.
    assert!(
        ring(
            "twilio-voice",
            inbound(json!({ "CallStatus": "completed" }))
        )
        .is_none()
    );
    assert!(
        ring(
            "twilio-voice",
            inbound(json!({ "Direction": "outbound-api" }))
        )
        .is_none()
    );
    assert!(ring("twilio-voice", inbound(json!({ "From": "" }))).is_none());
    assert!(ring("twilio-voice", inbound(json!({ "CallSid": "" }))).is_none());
    assert!(
        ring(
            "twilio-voice",
            json!({ "CallSid": "CA1", "From": "+91", "CallStatus": "ringing" })
        )
        .is_none()
    );
    assert!(ring("twilio-sms", inbound(json!({}))).is_none());
    assert!(ring("meta-whatsapp", inbound(json!({}))).is_none());
}

#[tokio::test]
async fn a_ringing_call_reaches_the_portals_once() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let voice = json!({ "auth_id": "A1", "from": "+911234567890", "auth_token": "t" });
    let id = add(&h, "plivo-voice", "Phone", voice).await;
    let (_, a) = h.post(&format!("{LIST}/{id}/inbound"), json!({})).await;
    let url = a["url"].as_str().unwrap();
    let path = &url[url.find("/api/").unwrap()..];
    let ring = "CallUUID=u1&Direction=inbound&CallStatus=ringing&From=919876543210&To=911234567890";
    for _ in 0..2 {
        let (s, _) = outside(&h, Method::POST, path, ring, None).await;
        assert_eq!(s, StatusCode::OK);
    }
    let told = sent(&h, "integrations.inbound-calls.created").await;
    assert_eq!(
        told.len(),
        1,
        "a carrier that posts again does not ring twice"
    );
    let values = &told[0]["data"]["values"];
    assert_eq!(
        (&values["from"], &values["to"], &values["reference"]),
        (&json!("919876543210"), &json!("911234567890"), &json!("u1"))
    );
    assert_eq!(
        (
            &values["provider"],
            &values["connection"],
            &values["contact"]
        ),
        (&json!("plivo-voice"), &json!(id), &Value::Null)
    );
    let (_, log) = h.get("/api/o/demo/webhooks").await;
    assert_eq!(log["webhooks"][0]["kind"], "calls");
    assert_eq!(log["webhooks"][0]["items"][0]["what"], "call");
    // How it ended is a report, not a second ring.
    let end =
        "CallUUID=u1&Direction=inbound&CallStatus=completed&From=919876543210&To=911234567890";
    let (s, _) = outside(&h, Method::POST, path, end, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        sent(&h, "integrations.inbound-calls.created").await.len(),
        1
    );
    // A switched-off connection does not tell about calls.
    let (s, _) = h
        .put(&format!("{LIST}/{id}/active"), json!({ "active": false }))
        .await;
    assert_eq!(s, StatusCode::OK);
    let again =
        "CallUUID=u2&Direction=inbound&CallStatus=ringing&From=919876543211&To=911234567890";
    outside(&h, Method::POST, path, again, None).await;
    assert_eq!(
        sent(&h, "integrations.inbound-calls.created").await.len(),
        1
    );
    h.drop().await;
}
