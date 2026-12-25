//! Recorded calls become text and a summary; Integrations and the AI portal are played by the test.

use crate::call_words;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const RECORDING: &str = "https://integrations.example/api/voice/recording/d1/k";
const ANSWER: &str = r#"{"summary":" Asha wants the blue one on Friday. ","sentiment":"Positive","outcome":"Order agreed"}"#;

impl World {
    async fn recorded(&self, more: Value) -> String {
        let mut v = json!({ "contact": "Asha", "phone": "+919876543210", "status": "completed", "recordingUrl": RECORDING });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.seed("calls", v).await
    }

    async fn call_values(&self, id: &str) -> Value {
        self.get(&format!("/m/calls/{id}")).await.1["values"].clone()
    }
}

#[tokio::test]
async fn a_person_asks_what_was_said() {
    let (w, _, _) = world().await;
    let id = w.recorded(json!({})).await;
    let path = format!("/calls/{id}/words");
    let (s, e) = w.post(&path, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("connected"), "{e}");

    w.h.connect_lookups(ORG, &["transcript"]);
    let silent = w.h.lookup_reply(ORG, Ok(json!({ "text": " " })));
    let ((s, e), _) = tokio::join!(w.post(&path, json!({})), silent);
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");

    // The AI is away: what was heard is kept, and is not heard (and paid) again.
    let said = Ok(json!({ "text": "Agent: Which one?\nAsha: The blue one, on Friday." }));
    let ((s, _), asked, _) = tokio::join!(
        w.post(&path, json!({})),
        w.h.lookup_reply(ORG, said),
        w.h.ai_reply(ORG, Err("The AI is busy."), 0)
    );
    assert!(!s.is_success());
    assert_eq!(asked["query"], RECORDING);
    let ((s, v), _) =
        tokio::join!(w.post(&path, json!({})), w.h.ai_reply(ORG, Ok(ANSWER), 100));
    assert_eq!(s, StatusCode::OK, "{v}");
    let v = w.call_values(&id).await;
    assert_eq!(v["summary"], "Asha wants the blue one on Friday.");
    assert_eq!(
        (&v["sentiment"], &v["outcome"]),
        (&json!("positive"), &json!("Order agreed"))
    );
    assert!(v["transcript"].as_str().unwrap().starts_with("Agent:"));

    let none = w.recorded(json!({ "recordingUrl": null })).await;
    let (s, _) = w.post(&format!("/calls/{none}/words"), json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = w.post("/calls/nope/words", json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn every_recorded_call_is_written_down_once_it_is_switched_on() {
    let (w, _, _) = world().await;
    let r = &w.h.records;
    w.h.connect_lookups(ORG, &["transcript"]);
    let before = w.recorded(json!({})).await;
    call_words::round(r, ORG).await.unwrap();
    let on = Some(json!({ "automatic": true }));
    let (s, _) = w.call(Method::PUT, "/calls/words", on.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.boss(Method::PUT, "/calls/words", on).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.get("/calls/words").await.1["automatic"], true);

    let id = w.recorded(json!({})).await;
    let said = Ok(json!({ "text": "Asha: The blue one." }));
    let (done, _, _) = tokio::join!(
        call_words::round(r, ORG),
        w.h.lookup_reply(ORG, said),
        w.h.ai_reply(ORG, Ok(ANSWER), 100)
    );
    done.unwrap();
    assert_eq!(w.call_values(&id).await["outcome"], "Order agreed");
    assert!(w.call_values(&before).await["transcript"].is_null());

    // One that fails says why in the call's log and waits for a person.
    let bad = w.recorded(json!({})).await;
    let refusal = Err((415, "That file type cannot be read"));
    let (done, _) = tokio::join!(call_words::round(r, ORG), w.h.lookup_reply(ORG, refusal));
    done.unwrap();
    call_words::round(r, ORG).await.unwrap();
    let (_, v) = w.get(&format!("/m/call-events?f.call={bad}")).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1, "{v}");
    let line = v["items"][0]["values"]["message"].as_str().unwrap();
    assert!(line.contains("cannot be read"), "{line}");

    let off = Some(json!({ "automatic": false }));
    w.boss(Method::PUT, "/calls/words", off).await;
    assert_eq!(w.get("/calls/words").await.1["automatic"], false);
    w.h.drop().await;
}
