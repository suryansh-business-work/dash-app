//! The transcript of a call from its recording: a link saved by hand, the organization's transcription connection
//! reading it, and what happens when none is connected or it fails.

use super::comms::{self, NewLog};
use super::tab_tests::{Lead, ORG, World, world};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use serde_json::{Value, json};
use std::time::Duration;

const RECORDING: &str = "https://files.example/calls/1.mp3";

async fn call(w: &World, lead: &str) -> String {
    let log = NewLog {
        kind: "CALL".into(),
        lead: lead.into(),
        contact_name: "Asha".into(),
        contact_value: "+91 98765 43210".into(),
        status: "COMPLETED".into(),
        provider: "Integrations".into(),
        by: "max@acme.com".into(),
        ..NewLog::default()
    };
    comms::create(&w.h.records, ORG, log).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What Integrations tells once the carrier has the recording of the call `c1`.
async fn carrier_has_it(w: &World) {
    let values = json!({ "status": "completed", "recordingUrl": RECORDING });
    let data = json!({ "id": "d1", "source": "crm.calls:c1", "values": values });
    let kind = "integrations.deliveries.updated";
    let ev = Envelope::new(kind, "integrations", ORG, "integrations@events", 0, data);
    w.h.send(ev).await;
}

async fn put_recording(w: &World, log: &str, url: &str) -> (StatusCode, Value) {
    w.call(
        &w.member,
        Method::PUT,
        &format!("/comms/{log}/recording"),
        Some(json!({ "url": url })),
    )
    .await
}

async fn ask(w: &World, log: &str) -> Value {
    w.ok(
        &w.member,
        Method::POST,
        &format!("/comms/{log}/transcript"),
        Some(json!({})),
    )
    .await
}

#[tokio::test]
async fn a_recording_link_is_saved_once_it_is_an_https_address() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let log = call(&w, &lead).await;
    for bad in [
        "",
        "http://files.example/1.mp3",
        "https://files example/1.mp3",
        &format!("https://x.example/{}", "a".repeat(2000)),
    ] {
        let (s, e) = put_recording(&w, &log, bad).await;
        assert_eq!(
            (s, e["fields"]["url"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("Enter a full link starting with https://")
            ),
            "{bad}"
        );
    }
    let (s, saved) = put_recording(&w, &log, &format!(" {RECORDING} ")).await;
    assert_eq!(
        (s, saved["recordingUrl"].as_str()),
        (StatusCode::OK, Some(RECORDING))
    );
    // An email has no recording, and a log that is not there is not found.
    let email = comms::create(
        &w.h.records,
        ORG,
        NewLog {
            kind: "EMAIL".into(),
            lead: lead.clone(),
            ..NewLog::default()
        },
    )
    .await
    .unwrap();
    let (s, _) = put_recording(&w, email["id"].as_str().unwrap(), RECORDING).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = put_recording(&w, "nothing", RECORDING).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_recording_without_a_connection_says_so_and_is_tried_again_with_a_new_link() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let log = call(&w, &lead).await;
    assert_eq!(
        ask(&w, &log).await["transcriptStatus"],
        "PENDING",
        "no recording yet: it waits"
    );
    put_recording(&w, &log, RECORDING).await;
    let failed = ask(&w, &log).await;
    assert_eq!(failed["transcriptStatus"], "FAILED");
    assert_eq!(
        failed["errorMessage"],
        "Transcribing recordings is not connected for this organization yet."
    );
    let (_, again) = put_recording(&w, &log, "https://files.example/calls/2.mp3").await;
    assert_eq!(again["transcriptStatus"], "NONE");
    w.h.drop().await;
}

#[tokio::test]
async fn the_connected_service_reads_the_recording_and_the_text_is_kept() {
    let w = world(true).await;
    w.h.connect_lookups(ORG, &["transcript"]);
    let lead = w.lead(json!({})).await;
    let log = call(&w, &lead).await;
    put_recording(&w, &log, RECORDING).await;
    let path = format!("/comms/{log}/transcript");
    let asking = w.call(&w.member, Method::POST, &path, Some(json!({})));
    let reply = w.h.lookup_reply(
        ORG,
        Ok(json!({ "text": " Hello, call me tomorrow. ", "language": "en", "seconds": 12 })),
    );
    let ((s, done), seen) = tokio::join!(asking, reply);
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(
        (
            done["transcriptStatus"].as_str(),
            done["transcript"].as_str()
        ),
        (Some("READY"), Some("Hello, call me tomorrow."))
    );
    assert_eq!(
        (seen["kind"].as_str(), seen["query"].as_str()),
        (Some("transcript"), Some(RECORDING))
    );

    // Nothing was said, and a service that refuses: both are written on the log, and each can be asked again.
    let quiet = call(&w, &lead).await;
    put_recording(&w, &quiet, RECORDING).await;
    let path = format!("/comms/{quiet}/transcript");
    let asking = w.call(&w.member, Method::POST, &path, Some(json!({})));
    let reply = w.h.lookup_reply(ORG, Ok(json!({ "text": "  " })));
    let ((_, empty), _) = tokio::join!(asking, reply);
    assert_eq!(
        (
            empty["transcriptStatus"].as_str(),
            empty["errorMessage"].as_str()
        ),
        (Some("FAILED"), Some("There is no speech in the recording."))
    );
    let asking = w.call(&w.member, Method::POST, &path, Some(json!({})));
    let reply =
        w.h.lookup_reply(ORG, Err((415, "That file type cannot be read")));
    let ((_, refused), _) = tokio::join!(asking, reply);
    assert_eq!(
        (
            refused["transcriptStatus"].as_str(),
            refused["errorMessage"].as_str()
        ),
        (Some("FAILED"), Some("That file type cannot be read"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_saves_the_link_and_asks_for_the_text() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let log = call(&w, &lead).await;
    let mut mcp = w.h.mcp().await;
    let saved = mcp
        .call(
            "crm_set_call_recording",
            json!({ "org": ORG, "reason": "From the carrier", "id": log, "url": RECORDING }),
        )
        .await
        .unwrap();
    assert_eq!(saved["recordingUrl"], RECORDING);
    assert!(
        mcp.call(
            "crm_set_call_recording",
            json!({ "org": ORG, "id": log, "url": RECORDING })
        )
        .await
        .is_err(),
        "a reason is needed"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_transcript_that_waits_is_read_when_the_carrier_has_the_recording() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let log = call(&w, &lead).await;
    let logs =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(comms::COMMS);
    let set = doc! { "$set": { "record": "c1" } };
    logs.update_one(doc! { "_id": &log }, set).await.unwrap();
    assert_eq!(ask(&w, &log).await["transcriptStatus"], "PENDING");
    carrier_has_it(&w).await;
    let mut now = json!(null);
    for _ in 0..50 {
        now = comms::get(&w.h.records, ORG, &log).await.unwrap();
        if now["transcriptStatus"] != "PENDING" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(now["recordingUrl"], RECORDING);
    // Nothing is connected here that could read it, and the log says so.
    assert_eq!(now["transcriptStatus"], "FAILED", "{now}");
    w.h.drop().await;
}
