//! Incoming calls that ring people: each phone in turn, the shared one, the message, and what the portals hear.

use crate::inbound_tests::{harness, outside, sent};
use crate::mock_tests::{conn, mock};
use crate::pickup::{first, route};
use crate::rings::Ring;
use crate::routes_tests::{LIST, add};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

/// The address of the next step in a carrier's instructions, as the carrier would post to it.
fn next(xml: &str) -> String {
    let i = xml.find("/api/voice/ring/").expect(xml);
    let end = xml[i..].find(['"', '<']).unwrap();
    xml[i..i + end].replace("&amp;", "&")
}

#[tokio::test]
async fn a_call_rings_the_named_phones_then_the_shared_one_and_the_portals_hear_the_end() {
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let setup = json!({ "auth_id": "A1", "from": "+911234567890", "auth_token": "t", "ring_people": "yes",
        "ring_phone": "+91 98333 33333", "no_answer_message": "We are closed & asleep.", "record_calls": "yes" });
    let id = add(&h, "plivo-voice", "Phone", setup.clone()).await;
    let (_, a) = h.post(&format!("{LIST}/{id}/inbound"), json!({})).await;
    let url = a["url"].as_str().unwrap();
    let path = &url[url.find("/api/").unwrap()..];
    let ring = "CallUUID=u1&Direction=inbound&CallStatus=ringing&From=919876543210&To=911234567890";
    let (s, xml) = outside(&h, Method::POST, path, ring, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        xml.contains("<Wait length=\"3\"/><Redirect method=\"POST\">"),
        "{xml}"
    );
    let told = sent(&h, "integrations.inbound-calls.created").await;
    assert_eq!(told[0]["data"]["values"]["ringsPeople"], json!(true));

    let mut c = conn("plivo-voice", setup, json!({}));
    c.id.clone_from(&id);
    // The caller's own number and one that is no number are never rung.
    let args = json!({ "reference": "u1", "phones": ["+91 98222 22222", "12", "+91 98765 43210"] });
    assert_eq!(route(&h.records, &c, &args).await.unwrap()["phones"], 2);
    assert!(
        route(&h.records, &c, &json!({ "phones": [] }))
            .await
            .is_err()
    );

    let step = async |xml: &str, body: &str| {
        let (s, xml) = outside(&h, Method::POST, &next(xml), body, None).await;
        assert_eq!(s, StatusCode::OK, "{xml}");
        xml
    };
    let one = step(&xml, "").await;
    assert!(
        one.contains("callerId=\"911234567890\" timeout=\"20\"")
            && one.contains("<Number>919822222222</Number>"),
        "{one}"
    );
    assert!(one.contains("<Record recordSession"));
    let two = step(&one, "DialStatus=no-answer").await;
    assert!(two.contains("<Number>919833333333</Number>"), "{two}");
    let taken = step(&two, "DialStatus=completed&DialBLegDuration=42").await;
    assert!(taken.contains("<Hangup/>") && !taken.contains("Speak"));
    let ended = sent(&h, "integrations.inbound-calls.updated").await;
    let v = &ended[0]["data"]["values"];
    assert_eq!(
        (&v["reference"], &v["status"], &v["phone"], &v["seconds"]),
        (
            &json!("u1"),
            &json!("answered"),
            &json!("+91 98333 33333"),
            &json!(42)
        )
    );

    // Nobody is named in time: only the shared phone rings, and then the caller hears the message.
    let (_, xml) = outside(&h, Method::POST, path, &ring.replace("u1", "u2"), None).await;
    let shared = step(&xml, "").await;
    let sorry = step(&shared, "DialStatus=busy").await;
    assert!(
        sorry.contains("<Speak>We are closed &amp; asleep.</Speak><Hangup/>"),
        "{sorry}"
    );
    let ended = sent(&h, "integrations.inbound-calls.updated").await;
    assert_eq!(ended.len(), 2);

    // An agent after everybody, and one instead of everybody.
    let (_, xml) = outside(&h, Method::POST, path, &ring.replace("u1", "u3"), None).await;
    let last = json!({ "reference": "u3", "phones": [], "last": "+1 415 555 0100" });
    route(&h.records, &c, &last).await.unwrap();
    let shared = step(&xml, "").await;
    assert!(shared.contains("<Number>919833333333</Number>"), "{shared}");
    let agent = step(&shared, "DialStatus=no-answer").await;
    assert!(agent.contains("<Number>14155550100</Number>"), "{agent}");
    step(&agent, "DialStatus=completed").await;
    let ended = sent(&h, "integrations.inbound-calls.updated").await;
    assert_eq!(ended[2]["data"]["values"]["callerId"], "+911234567890");
    let (_, xml) = outside(&h, Method::POST, path, &ring.replace("u1", "u4"), None).await;
    let only = json!({ "reference": "u4", "phones": ["+1 415 555 0100"], "only": true });
    route(&h.records, &c, &only).await.unwrap();
    let agent = step(&xml, "").await;
    assert!(agent.contains("<Number>14155550100</Number>"), "{agent}");
    let sorry = step(&agent, "DialStatus=busy").await;
    assert!(sorry.contains("<Hangup/>"), "{sorry}");

    let wrong = format!("/api/voice/ring/{id}/nope?n=0");
    assert_eq!(
        outside(&h, Method::POST, &wrong, "", None).await.0,
        StatusCode::NOT_FOUND
    );
    let (s, _) = h
        .put(&format!("{LIST}/{id}/active"), json!({ "active": false }))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        outside(&h, Method::POST, &next(&xml), "", None).await.0,
        StatusCode::NOT_FOUND
    );
    h.drop().await;
}

#[tokio::test]
async fn a_connection_that_does_not_ring_people_takes_no_route() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let r = Ring {
        from: "+1".into(),
        to: "+2".into(),
        reference: "CA1".into(),
        name: String::new(),
    };
    let twilio = |yes: &str| {
        conn(
            "twilio-voice",
            json!({ "from": "+14155550100", "ring_people": yes }),
            json!({}),
        )
    };
    let args: Value = json!({ "reference": "CA1", "phones": ["+919822222222"] });
    assert!(route(&h.records, &twilio("no"), &args).await.is_err());
    assert!(route(&h.records, &twilio("yes"), &args).await.is_ok());
    assert!(first(&twilio("yes"), &r).contains("<Pause length=\"3\"/>"));
    h.drop().await;
}
