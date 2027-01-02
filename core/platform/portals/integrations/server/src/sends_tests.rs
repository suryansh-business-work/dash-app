//! Sending once: what is tried again and what is not, when a request is dropped, and which connection sends.

use crate::inbound_tests::{connect, harness, harness_with, number_reply};
use crate::mock_tests::{Reply, answer, mock_live, ok};
use crate::{Integrations, sends};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};

const MESSAGES: &str = "/v27.0/77/messages";

fn sent() -> Reply {
    ok(json!({ "messages": [{ "id": "wamid.1" }] }))
}

fn busy(wait: &'static str) -> Reply {
    (
        429,
        json!({ "error": { "message": "Too many messages" } }),
        vec![("retry-after", wait)],
    )
}

fn event(portal: &str, action: &str, id: &str, more: Value) -> Envelope {
    let mut values = json!({ "status": "queued", "channel": "whatsapp", "recipient": "+919876543210", "body": "Hello" });
    values
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    Envelope::new(
        &format!("{portal}.messages.{action}"),
        portal,
        "demo",
        "asha@example.com",
        0,
        json!({ "id": id, "title": "Hello", "changed": ["status"], "source": null, "values": values }),
    )
}

async fn delivery(h: &Harness, source: &str) -> Value {
    let d = h
        .records
        .find_by_source("demo", "deliveries", source)
        .await
        .unwrap()
        .unwrap();
    json!(d.values)
}

fn claims(h: &Harness) -> mongodb::Collection<Document> {
    h.records.db.collection("_sends")
}

/// Runs the schedule as if the next try were due.
async fn next(h: &Harness, ext: &Integrations) {
    let now = DateTime::from_millis(DateTime::now().timestamp_millis() - 1000);
    claims(h)
        .update_many(
            doc! { "state": "waiting" },
            doc! { "$set": { "nextAt": now } },
        )
        .await
        .unwrap();
    sends::sweep(ext, &h.records).await.unwrap();
}

#[tokio::test]
async fn a_busy_provider_is_asked_again() {
    let (ctx, seen, replies) = mock_live(vec![number_reply(), (MESSAGES, busy("90"))]).await;
    let (h, ext) = harness_with(ctx).await;
    let id = connect(&h, "Main").await;
    let asks = || {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path == MESSAGES)
            .count()
    };
    let ev = event("communications", "created", "m1", json!({}));
    h.send(ev.clone()).await;
    let d = delivery(&h, "communications.messages:m1").await;
    assert_eq!(
        (&d["status"], &d["attempts"]),
        (&json!("retrying"), &json!(1)),
        "{d}"
    );
    let at = DateTime::parse_rfc3339_str(d["nextTryAt"].as_str().unwrap()).unwrap();
    let wait = at.timestamp_millis() - DateTime::now().timestamp_millis();
    assert!((80_000..=90_000).contains(&wait), "{wait}");
    // Nothing is sent before its time, and the event again changes nothing.
    sends::sweep(&ext, &h.records).await.unwrap();
    h.send(ev.clone()).await;
    assert_eq!(asks(), 1);
    let kept = claims(&h).find_one(doc! {}).await.unwrap().unwrap();
    assert!(
        !format!("{kept:?}").contains("9876543210"),
        "the request waits sealed"
    );
    let (_, why) = h
        .get(&format!("/api/o/demo/connections/{id}/diagnostics"))
        .await;
    assert!(
        why.to_string().contains("1 wait for their next try"),
        "{why}"
    );

    next(&h, &ext).await;
    let d = delivery(&h, "communications.messages:m1").await;
    assert_eq!(
        (&d["status"], &d["attempts"]),
        (&json!("retrying"), &json!(2))
    );
    answer(&replies, MESSAGES, sent());
    next(&h, &ext).await;
    let d = delivery(&h, "communications.messages:m1").await;
    assert_eq!(
        (
            &d["status"],
            &d["attempts"],
            &d["reference"],
            &d["nextTryAt"]
        ),
        (&json!("sent"), &json!(3), &json!("wamid.1"), &Value::Null)
    );
    assert!(d["error"].as_str().unwrap_or_default().is_empty(), "{d}");
    next(&h, &ext).await;
    h.send(ev).await;
    assert_eq!(asks(), 3, "sent once, never again");
    h.drop().await;
}

#[tokio::test]
async fn what_may_have_gone_out_is_not_sent_again() {
    let (ctx, seen, replies) = mock_live(vec![
        number_reply(),
        (
            MESSAGES,
            (500, json!({ "error": { "message": "Oops" } }), vec![]),
        ),
    ])
    .await;
    let (h, ext) = harness_with(ctx).await;
    connect(&h, "Main").await;
    h.send(event("communications", "created", "m1", json!({})))
        .await;
    next(&h, &ext).await;
    let d = delivery(&h, "communications.messages:m1").await;
    assert_eq!(
        (&d["status"], &d["attempts"]),
        (&json!("failed"), &json!(1))
    );
    let asks = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.path == MESSAGES)
        .count();
    assert_eq!(asks, 1);
    // A person who sets it to queued once more sends it again.
    answer(&replies, MESSAGES, sent());
    h.send(event("communications", "updated", "m1", json!({})))
        .await;
    assert_eq!(
        delivery(&h, "communications.messages:m1").await["status"],
        "sent"
    );
    // A refusal says the provider's words at once.
    let refused = (
        400,
        json!({ "error": { "message": "Number not allowed" } }),
        vec![],
    );
    answer(&replies, MESSAGES, refused);
    h.send(event("communications", "created", "m2", json!({})))
        .await;
    let d = delivery(&h, "communications.messages:m2").await;
    assert_eq!(d["status"], "failed");
    let why = d["error"].as_str().unwrap();
    assert!(
        why.contains("Number not allowed") && !why.contains("may have"),
        "{why}"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_provider_that_is_not_reached_took_nothing() {
    let (ctx, _, _) = mock_live(vec![number_reply(), (MESSAGES, sent())]).await;
    let (h, ext) = harness_with(ctx).await;
    connect(&h, "Main").await;
    // A port nobody listens on.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let mut away = (*ext).clone();
    away.ctx.base = Some(closed);
    let ev = event("communications", "created", "m1", json!({}));
    crate::dispatch::handle(&away, &h.records, &ev)
        .await
        .unwrap();
    let d = delivery(&h, "communications.messages:m1").await;
    assert_eq!(d["status"], "retrying", "{d}");
    next(&h, &ext).await;
    assert_eq!(
        delivery(&h, "communications.messages:m1").await["status"],
        "sent"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_changed_or_removed_request_is_dropped() {
    let (ctx, seen, replies) = mock_live(vec![number_reply(), (MESSAGES, busy("1"))]).await;
    let (h, ext) = harness_with(ctx).await;
    connect(&h, "Main").await;
    h.send(event("communications", "created", "m1", json!({})))
        .await;
    h.send(event("workflows", "created", "m2", json!({}))).await;
    answer(&replies, MESSAGES, sent());
    h.send(event(
        "communications",
        "updated",
        "m1",
        json!({ "status": "draft" }),
    ))
    .await;
    h.send(event("workflows", "deleted", "m2", json!({}))).await;
    next(&h, &ext).await;
    for source in ["communications.messages:m1", "workflows.messages:m2"] {
        let d = delivery(&h, source).await;
        assert_eq!(d["status"], "cancelled", "{source}");
    }
    assert_eq!(
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path == MESSAGES)
            .count(),
        2
    );
    h.drop().await;
}

#[tokio::test]
async fn a_send_left_by_a_stopped_server_is_reported_not_repeated() {
    let (ctx, seen, _) = mock_live(vec![number_reply(), (MESSAGES, sent())]).await;
    let (h, ext) = harness_with(ctx).await;
    connect(&h, "Main").await;
    let ev = event("communications", "created", "m1", json!({}));
    let long_ago = DateTime::from_millis(DateTime::now().timestamp_millis() - 3_600_000);
    claims(&h)
        .insert_one(doc! { "_id": &ev.id, "org": "demo", "portal": "communications", "module": "messages",
            "source": "communications.messages:m1", "hops": 0_i64, "attempt": 1_i64, "state": "sending", "at": long_ago })
        .await
        .unwrap();
    h.send(ev).await;
    sends::sweep(&ext, &h.records).await.unwrap();
    let d = delivery(&h, "communications.messages:m1").await;
    assert_eq!(d["status"], "failed");
    assert!(d["error"].as_str().unwrap().contains("may have gone out"));
    assert!(seen.lock().unwrap().iter().all(|s| s.path != MESSAGES));

    // Sent, but the delivery was not written: only that is done.
    claims(&h)
        .insert_one(doc! { "_id": "e2", "org": "demo", "portal": "communications", "module": "messages",
            "source": "communications.messages:m2", "hops": 0_i64, "attempt": 1_i64, "state": "sent", "at": long_ago,
            "delivery": { "summary": "Hi", "channel": "whatsapp", "status": "sent", "reference": "wamid.7" } })
        .await
        .unwrap();
    sends::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(
        delivery(&h, "communications.messages:m2").await["reference"],
        "wamid.7"
    );
    assert!(seen.lock().unwrap().iter().all(|s| s.path != MESSAGES));
    h.drop().await;
}

#[tokio::test]
async fn a_post_on_its_way_is_not_sent_twice() {
    let (ctx, _, _) = mock_live(vec![number_reply()]).await;
    let (h, ext) = harness_with(ctx).await;
    let ago =
        |minutes: i64| DateTime::from_millis(DateTime::now().timestamp_millis() - minutes * 60_000);
    let uploading = |id: &str, post: &str, minutes: i64| {
        doc! { "_id": id, "org": "demo", "portal": "marketing", "module": "posts",
        "source": format!("marketing.posts:{post}"), "hops": 0_i64, "attempt": 1_i64,
        "state": "sending", "at": ago(minutes) }
    };
    claims(&h)
        .insert_many([uploading("slow", "p1", 60), uploading("lost", "p2", 180)])
        .await
        .unwrap();
    // Taken back and published again while the video still uploads.
    h.send(Envelope::new(
        "marketing.posts.updated",
        "marketing",
        "demo",
        "asha@example.com",
        0,
        json!({ "id": "p1", "title": "Video", "changed": ["status"], "source": null,
            "values": { "status": "queued", "network": "youtube", "title": "Video" } }),
    ))
    .await;
    assert_eq!(claims(&h).count_documents(doc! {}).await.unwrap(), 2);
    sends::sweep(&ext, &h.records).await.unwrap();
    // An hour is a long upload, not a stopped server; three hours is one.
    let state = |d: Option<Document>| d.unwrap().get_str("state").unwrap().to_owned();
    let slow = claims(&h).find_one(doc! { "_id": "slow" }).await.unwrap();
    assert_eq!(state(slow), "sending");
    assert_eq!(delivery(&h, "marketing.posts:p2").await["status"], "failed");
    h.drop().await;
}

#[tokio::test]
async fn a_connection_kept_for_a_portal_sends_for_it() {
    let (ctx, _, _) = mock_live(vec![number_reply(), (MESSAGES, sent())]).await;
    let h = harness(ctx).await;
    connect(&h, "Main").await;
    let own = connect(&h, "Agents only").await;
    let (_, all) = h.get("/api/o/demo/connections").await;
    let mut c = all["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(own))
        .unwrap()
        .clone();
    let body = json!({ "name": c["name"].take(), "portals": ["agents"], "notes": "  The support team's number. ",
        "values": { "phone_number_id": "77" }, "version": c["version"] });
    let (s, c) = h.put(&format!("/api/o/demo/connections/{own}"), body).await;
    assert_eq!(s, 200, "{c}");
    assert_eq!(
        (&c["notes"], &c["portals"]),
        (&json!("The support team's number."), &json!(["agents"]))
    );
    h.post(&format!("/api/o/demo/connections/{own}/test"), json!({}))
        .await;
    h.send(event("agents", "created", "a1", json!({}))).await;
    h.send(event("communications", "created", "m1", json!({})))
        .await;
    assert_eq!(
        delivery(&h, "agents.messages:a1").await["connection"],
        "Agents only"
    );
    assert_eq!(
        delivery(&h, "communications.messages:m1").await["connection"],
        "Main"
    );
    h.drop().await;
}
