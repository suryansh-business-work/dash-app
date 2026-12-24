//! The live stream of a visitor: their own chat at once, and nothing of anybody else's.

use crate::tests::{ORG, World, world_with};
use axum::body::{Body, BodyDataStream};
use axum::http::{Method, StatusCode};
use futures::StreamExt;
use portal_engine::testing::{member_event, org_event};
use serde_json::json;
use std::time::Duration;
use tokio::time::timeout;

impl World {
    async fn listen(&self, org: &str, key: &str) -> (StatusCode, BodyDataStream) {
        let path = format!("/api/public/o/{org}/support/chats/live");
        let body = Body::from(json!({ "key": key }).to_string());
        let kind = Some("application/json");
        let res = self.h.raw(Method::POST, &path, body, kind, None).await;
        (res.status(), res.into_body().into_data_stream())
    }
}

/// The next words of a stream; None when it stays silent.
async fn heard(s: &mut BodyDataStream) -> Option<String> {
    let next = timeout(Duration::from_millis(700), s.next()).await.ok()?;
    let bytes = next.expect("the stream is open").expect("bytes");
    Some(String::from_utf8(bytes.to_vec()).expect("text"))
}

/// Reads until the stream is silent.
async fn drained(s: &mut BodyDataStream) -> usize {
    let mut n = 0;
    while let Some(text) = heard(s).await {
        assert_eq!(text, "event: changed\ndata: {}\n\n", "a hint and no more");
        n += 1;
    }
    n
}

#[tokio::test]
async fn an_open_page_hears_of_its_own_chat_only() {
    let w = world_with(true).await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "boss@other.com",
        "owner",
        &["support"],
        1,
    ))
    .await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["chat"] }))
        .await;
    let (id, key) = w.visitor("Where is my order?").await;
    let (theirs, other_key) = w.visitor("Do you open on Sunday?").await;

    let (s, mut mine) = w.listen(ORG, &key).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(drained(&mut mine).await, 1, "says once that it listens");

    // A wrong key, a key of another organization, and no key.
    for (org, wrong) in [(ORG, "nope"), (ORG, ""), ("other", key.as_str())] {
        assert_eq!(w.listen(org, wrong).await.0, StatusCode::NOT_FOUND);
    }

    // Another visitor's chat, and the team's own work, stay silent here.
    let (s, mut second) = w.listen(ORG, &other_key).await;
    assert_eq!(s, StatusCode::OK);
    drained(&mut second).await;
    w.post(&format!("/chats/{theirs}/typing"), json!({})).await;
    let hello = json!({ "body": "Yes, until 5." });
    w.post(&format!("/chats/{theirs}/messages"), hello).await;
    w.ticket(json!({})).await;
    assert!(drained(&mut second).await >= 2);
    assert_eq!(drained(&mut mine).await, 0);

    // An agent types, then writes: heard at once, and `look` says what it was.
    w.post(&format!("/chats/{id}/typing"), json!({})).await;
    assert_eq!(drained(&mut mine).await, 1);
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(v["typing"], true);
    let answer = json!({ "body": "It arrives today." });
    w.post(&format!("/chats/{id}/messages"), answer).await;
    assert!(drained(&mut mine).await >= 1);
    assert_eq!(drained(&mut second).await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_chat_is_open_on_a_few_pages_while_it_is_offered() {
    let w = world_with(true).await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["chat"] }))
        .await;
    let (_, key) = w.visitor("Hi").await;
    let mut open = Vec::new();
    for _ in 0..4 {
        let (s, stream) = w.listen(ORG, &key).await;
        assert_eq!(s, StatusCode::OK);
        open.push(stream);
    }
    assert_eq!(w.listen(ORG, &key).await.0, StatusCode::TOO_MANY_REQUESTS);
    open.pop();
    assert_eq!(w.listen(ORG, &key).await.0, StatusCode::OK);
    w.settings(json!({ "helpExtras": [] })).await;
    assert_eq!(w.listen(ORG, &key).await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}
