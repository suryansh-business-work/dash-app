//! Delivery reports: each provider's own words, the order they come in, and the way of one from the provider's post to
//! the delivery, the log and back again.

use crate::inbound_tests::{connect, harness, number_reply, outside, sent, sign};
use crate::mock_tests::{conn, mock, ok};
use crate::providers::Category;
use crate::receipts::{Report, State, after, read};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};

/// (provider, post, the id looked for, state, part of the reason)
fn posts() -> Vec<(&'static str, Value, &'static str, State, &'static str)> {
    let meta = |s: Value| json!({ "entry": [{ "changes": [{ "field": "messages", "value": { "statuses": [s] } }] }] });
    let gupshup = |p: Value| json!({ "type": "message-event", "timestamp": 1_760_000_000_000_i64, "payload": p });
    let postal = |event: &str, p: Value| json!({ "event": event, "timestamp": 1_760_000_000.5, "payload": p });
    vec![
        (
            "meta-whatsapp",
            meta(json!({ "id": "w1", "status": "delivered", "timestamp": "1760000000" })),
            "w1",
            State::Delivered,
            "",
        ),
        (
            "wapi",
            meta(
                json!({ "id": "w1", "status": "failed", "errors": [{ "title": "Not on WhatsApp", "error_data": { "details": "131026" } }] }),
            ),
            "w1",
            State::Failed,
            "Not on WhatsApp: 131026",
        ),
        (
            "wati",
            json!({ "eventType": "sentMessageDELIVERED_v2", "localMessageId": "l1", "whatsappMessageId": "w1" }),
            "l1",
            State::Delivered,
            "",
        ),
        (
            "wati",
            json!({ "eventType": "sentMessageREAD_v2", "localMessageId": "l1" }),
            "l1",
            State::Read,
            "",
        ),
        (
            "wati",
            json!({ "eventType": "templateMessageFailed", "localMessageId": "l1", "failedDetail": "Bad number" }),
            "l1",
            State::Failed,
            "Bad number",
        ),
        (
            "gupshup",
            gupshup(
                json!({ "gsId": "g1", "id": "w1", "type": "read", "payload": { "ts": 1_760_000_000 } }),
            ),
            "g1",
            State::Read,
            "",
        ),
        (
            "gupshup",
            gupshup(json!({ "id": "g1", "type": "failed", "payload": { "reason": "Opted out" } })),
            "g1",
            State::Failed,
            "Opted out",
        ),
        (
            "gupshup",
            meta(json!({ "id": "w1", "gs_id": "g1", "status": "sent" })),
            "g1",
            State::Sent,
            "",
        ),
        (
            "interakt",
            json!({ "type": "message_api_delivered", "data": { "message": { "id": "i1", "delivered_at_utc": "2025-10-09T08:53:20" } } }),
            "i1",
            State::Delivered,
            "",
        ),
        (
            "interakt",
            json!({ "type": "message_api_failed", "data": { "message": { "id": "i1", "channel_failure_reason": "Blocked" } } }),
            "i1",
            State::Failed,
            "Blocked",
        ),
        (
            "aisensy",
            json!({ "topic": "message.status.updated", "data": { "message": { "submitted_message_id": "a1", "status": "READ" } } }),
            "a1",
            State::Read,
            "",
        ),
        (
            "aisensy",
            json!({ "data": { "message": { "messageId": "a1", "status": "FAILED", "failureResponse": { "reason": "No credit" } } } }),
            "a1",
            State::Failed,
            "No credit",
        ),
        (
            "twilio-sms",
            json!({ "MessageSid": "SM1", "MessageStatus": "delivered" }),
            "SM1",
            State::Delivered,
            "",
        ),
        (
            "twilio-sms",
            json!({ "SmsSid": "SM1", "SmsStatus": "undelivered", "ErrorCode": "30003" }),
            "SM1",
            State::Failed,
            "Twilio error 30003",
        ),
        (
            "twilio-voice",
            json!({ "CallSid": "CA1", "CallStatus": "busy" }),
            "CA1",
            State::Failed,
            "The line was busy.",
        ),
        (
            "plivo-voice",
            json!({ "RequestUUID": "r1", "CallUUID": "u1", "CallStatus": "completed", "Duration": "61" }),
            "r1",
            State::Completed,
            "",
        ),
        (
            "exotel",
            json!({ "CallSid": "e1", "Status": "no-answer" }),
            "e1",
            State::Failed,
            "Nobody answered.",
        ),
        (
            "msg91",
            json!({ "data": "[{\"requestId\":\"m1\",\"report\":[{\"status\":\"1\",\"number\":\"919876543210\",\"desc\":\"DELIVERED\"}]}]" }),
            "m1",
            State::Delivered,
            "",
        ),
        (
            "msg91",
            json!({ "requestId": "m1", "status": "failed", "description": "NDNC", "failedReason": "blocked" }),
            "m1",
            State::Failed,
            "NDNC: blocked",
        ),
        (
            "vonage",
            json!({ "messageId": "v1", "status": "delivered", "message-timestamp": "2025-10-09 08:53:20" }),
            "v1",
            State::Delivered,
            "",
        ),
        (
            "vonage",
            json!({ "messageId": "v1", "status": "rejected", "err-code": "6" }),
            "v1",
            State::Failed,
            "Vonage: rejected (error 6)",
        ),
        (
            "plivo-sms",
            json!({ "MessageUUID": "p1", "Status": "delivered" }),
            "p1",
            State::Delivered,
            "",
        ),
        (
            "plivo-sms",
            json!({ "MessageUUID": "p2", "ParentMessageUUID": "p1", "Status": "undelivered", "ErrorCode": "300" }),
            "p1",
            State::Failed,
            "Plivo error 300",
        ),
        (
            "sendgrid",
            json!([{ "event": "delivered", "sg_message_id": "s1.recvd-1.2", "timestamp": 1_760_000_000 }]),
            "s1",
            State::Delivered,
            "",
        ),
        (
            "sendgrid",
            json!([{ "event": "bounce", "sg_message_id": "s1.x", "reason": "550 no such user" }]),
            "s1",
            State::Failed,
            "550 no such user",
        ),
        (
            "resend",
            json!({ "type": "email.opened", "created_at": "2025-10-09T08:53:20.000Z", "data": { "email_id": "r1", "to": ["asha@example.com"] } }),
            "r1",
            State::Read,
            "",
        ),
        (
            "resend",
            json!({ "type": "email.bounced", "data": { "email_id": "r1", "bounce": { "message": "Full mailbox" } } }),
            "r1",
            State::Failed,
            "Full mailbox",
        ),
        (
            "postmark",
            json!({ "RecordType": "Delivery", "MessageID": "k1", "DeliveredAt": "2025-10-09T08:53:20Z", "Recipient": "a@example.com" }),
            "k1",
            State::Delivered,
            "",
        ),
        (
            "postmark",
            json!({ "RecordType": "Bounce", "Type": "HardBounce", "MessageID": "k1", "Description": "Unknown user" }),
            "k1",
            State::Failed,
            "Unknown user",
        ),
        (
            "mailgun",
            json!({ "event-data": { "event": "delivered", "timestamp": 1_760_000_000.2, "message": { "headers": { "message-id": "n1@x" } } } }),
            "<n1@x>",
            State::Delivered,
            "",
        ),
        (
            "mailgun",
            json!({ "event-data": { "event": "failed", "severity": "permanent", "delivery-status": { "message": "No MX" }, "message": { "headers": { "message-id": "n1@x" } } } }),
            "n1@x",
            State::Failed,
            "No MX",
        ),
        (
            "brevo",
            json!({ "event": "unique_opened", "message-id": "<b1@x>", "ts_event": 1_760_000_000 }),
            "<b1@x>",
            State::Read,
            "",
        ),
        (
            "brevo",
            json!({ "event": "hard_bounce", "message-id": "<b1@x>", "reason": "No such user" }),
            "<b1@x>",
            State::Failed,
            "No such user",
        ),
        (
            "postal",
            postal(
                "MessageSent",
                json!({ "message": { "message_id": "q1@x", "to": "a@example.com" } }),
            ),
            "q1@x",
            State::Delivered,
            "",
        ),
        (
            "postal",
            postal(
                "MessageBounced",
                json!({ "original_message": { "message_id": "q1@x" } }),
            ),
            "q1@x",
            State::Failed,
            "no reason",
        ),
    ]
}

#[test]
fn reads_every_providers_reports() {
    for (provider, post, id, state, reason) in posts() {
        let c = conn(provider, json!({}), json!({}));
        let all = read(&c, &post);
        assert_eq!(all.len(), 1, "{provider}: {post}");
        let r = &all[0];
        assert!(r.refs.iter().any(|x| x == id), "{provider}: {:?}", r.refs);
        assert_eq!(r.state, state, "{provider}: {post}");
        assert!(r.reason.contains(reason), "{provider}: {}", r.reason);
        assert_eq!(reason.is_empty(), r.reason.is_empty(), "{provider}");
    }
    let at = |provider: &str, post: Value| read(&conn(provider, json!({}), json!({})), &post)[0].at;
    assert_eq!(
        at(
            "vonage",
            json!({ "messageId": "v", "status": "delivered", "message-timestamp": "2025-10-09 08:53:20" })
        ),
        Some(1_760_000_000_000),
        "a time without a zone is UTC"
    );
    assert_eq!(
        at(
            "postmark",
            json!({ "RecordType": "Delivery", "MessageID": "k", "DeliveredAt": "2025-10-09T08:53:20Z" })
        ),
        Some(1_760_000_000_000)
    );
    assert_eq!(
        at(
            "sendgrid",
            json!([{ "event": "open", "sg_message_id": "s", "timestamp": 1_760_000_000 }])
        ),
        Some(1_760_000_000_000)
    );
}

#[test]
fn leaves_what_is_no_news() {
    for (provider, post) in [
        (
            "sendgrid",
            json!([{ "event": "open", "sg_machine_open": true, "sg_message_id": "s" }, { "event": "processed", "sg_message_id": "s" }]),
        ),
        (
            "postmark",
            json!({ "RecordType": "Bounce", "Type": "Transient", "MessageID": "k" }),
        ),
        (
            "mailgun",
            json!({ "event-data": { "event": "failed", "severity": "temporary", "message": { "headers": { "message-id": "n" } } } }),
        ),
        ("msg91", json!({ "requestId": "m", "status": "submitted" })),
        (
            "twilio-sms",
            json!({ "MessageSid": "SM1", "MessageStatus": "queued" }),
        ),
        (
            "twilio-voice",
            json!({ "CallSid": "CA1", "CallStatus": "ringing", "Direction": "inbound" }),
        ),
        (
            "gupshup",
            json!({ "type": "message-event", "payload": { "type": "enqueued", "id": "g" } }),
        ),
        (
            "wati",
            json!({ "eventType": "newContactMessageReceived", "id": "x" }),
        ),
        (
            "resend",
            json!({ "type": "email.clicked", "data": { "email_id": "r" } }),
        ),
        ("twilio-sms", json!({ "MessageStatus": "delivered" })),
        ("slack", json!({ "ok": true })),
    ] {
        let c = conn(provider, json!({}), json!({}));
        assert!(read(&c, &post).is_empty(), "{provider}: {post}");
    }
}

#[test]
fn a_delivery_never_goes_back() {
    let report = |state: State| Report {
        refs: vec!["x".into()],
        state,
        at: Some(1_760_000_000_000),
        reason: "because".into(),
        to: String::new(),
        seconds: None,
        category: None,
        call: String::new(),
    };
    let of = |now: &str| json!({ "status": now }).as_object().unwrap().clone();
    let status = |now: &str, then: State, c: Category| {
        after(&of(now), &report(then), c).map(|v| v["status"].as_str().unwrap().to_owned())
    };
    use State::{Completed, Delivered, Failed, Read, Sent};
    let wa = Category::Whatsapp;
    for (now, then, end) in [
        ("sent", Delivered, Some("delivered")),
        ("sent", Read, Some("read")),
        ("sent", Failed, Some("failed")),
        ("sent", Sent, None),
        ("delivered", Read, Some("read")),
        ("delivered", Delivered, None),
        ("delivered", Failed, None),
        ("read", Failed, None),
        ("read", Delivered, Some("read")),
        ("failed", Delivered, None),
        ("cancelled", Read, None),
        ("initiated", Completed, Some("completed")),
        ("initiated", Failed, Some("failed")),
        ("completed", Failed, None),
    ] {
        assert_eq!(status(now, then, wa).as_deref(), end, "{now} {then:?}");
    }
    assert_eq!(
        status("delivered", Failed, Category::Email).as_deref(),
        Some("failed"),
        "a mail server may take an email and return it"
    );
    let late = after(&of("read"), &report(Delivered), wa).unwrap();
    assert_eq!(late["deliveredAt"], "2025-10-09T08:53:20Z");
    assert!(after(&late, &report(Delivered), wa).is_none());
    assert_eq!(
        after(&of("sent"), &report(Failed), wa).unwrap()["error"],
        "because"
    );
    // What WhatsApp billed is news by itself, once.
    let billed = Report {
        category: Some("utility"),
        ..report(Sent)
    };
    let v = after(&of("sent"), &billed, wa).unwrap();
    assert_eq!(
        v,
        *json!({ "status": "sent", "category": "utility" })
            .as_object()
            .unwrap()
    );
    assert!(after(&v, &billed, wa).is_none());
}

fn ask(id: &str) -> Envelope {
    Envelope::new(
        "communications.messages.created",
        "communications",
        "demo",
        "asha@example.com",
        0,
        json!({ "id": id, "title": "Hello", "changed": [], "source": null, "values": { "status": "queued",
            "channel": "whatsapp", "recipient": "+919876543210", "body": "Hello" } }),
    )
}

async fn delivery(h: &Harness, id: &str) -> Value {
    let d = h
        .records
        .find_by_source(
            "demo",
            "deliveries",
            &format!("communications.messages:{id}"),
        )
        .await
        .unwrap()
        .unwrap();
    json!(d.values)
}

fn status_of(id: &str, status: &str, at: i64) -> String {
    json!({ "entry": [{ "changes": [{ "field": "messages", "value": {
        "statuses": [{ "id": id, "status": status, "timestamp": at.to_string(), "recipient_id": "919876543210" }] } }] }] })
    .to_string()
}

/// Organization demo with a number that takes messages and reports: the portal, the connection and where Meta posts.
async fn receiving() -> (Harness, String, String) {
    let (ctx, _) = mock(vec![
        number_reply(),
        (
            "/v27.0/77/messages",
            ok(json!({ "messages": [{ "id": "wamid.1" }] })),
        ),
    ])
    .await;
    let h = harness(ctx).await;
    let id = connect(&h, "Main").await;
    let (_, a) = h
        .post(&format!("/api/o/demo/connections/{id}/inbound"), json!({}))
        .await;
    let url = a["url"].as_str().unwrap();
    let path = url[url.find("/api/").unwrap()..].to_owned();
    (h, id, path)
}

#[tokio::test]
async fn a_report_reaches_the_portal_that_asked() {
    let (h, id, path) = receiving().await;
    let path = path.as_str();
    let post = async |body: String| {
        let (s, e) = outside(&h, Method::POST, path, &body, Some(&sign(&body))).await;
        assert_eq!(s, StatusCode::OK, "{e}");
    };
    // "Delivered" is here before the answer to the send.
    let mut early: Value =
        serde_json::from_str(&status_of("wamid.1", "delivered", 1_760_000_010)).unwrap();
    early["entry"][0]["changes"][0]["value"]["statuses"][0]["pricing"] =
        json!({ "billable": true, "pricing_model": "PMP", "category": "marketing_lite" });
    post(early.to_string()).await;
    h.send(ask("m1")).await;
    let d = delivery(&h, "m1").await;
    assert_eq!(d["category"], "marketing", "as Meta billed it");
    assert_eq!(
        (
            &d["status"],
            &d["reference"],
            &d["connectionId"],
            &d["deliveredAt"]
        ),
        (
            &json!("delivered"),
            &json!("wamid.1"),
            &json!(id),
            &json!("2025-10-09T08:53:30Z")
        )
    );
    post(status_of("wamid.1", "read", 1_760_000_020)).await;
    post(status_of("wamid.1", "read", 1_760_000_020)).await;
    post(status_of("wamid.1", "delivered", 1_760_000_011)).await;
    post(status_of("wamid.1", "failed", 1_760_000_030)).await;
    let d = delivery(&h, "m1").await;
    assert_eq!(
        (&d["status"], &d["readAt"], &d["deliveredAt"]),
        (
            &json!("read"),
            &json!("2025-10-09T08:53:40Z"),
            &json!("2025-10-09T08:53:30Z")
        )
    );
    // The portal's reaction needs the source and the new status.
    let told = sent(&h, "integrations.deliveries.updated").await;
    let steps: Vec<(&Value, &Value)> = told
        .iter()
        .map(|e| (&e["data"]["source"], &e["data"]["values"]["status"]))
        .collect();
    let source = json!("communications.messages:m1");
    assert_eq!(
        steps,
        [(&source, &json!("delivered")), (&source, &json!("read"))]
    );

    // Nobody's id is kept for later, and the log says so.
    post(status_of("wamid.other", "delivered", 1_760_000_010)).await;
    let (s, log) = h.get("/api/o/demo/webhooks?limit=10").await;
    assert_eq!(s, StatusCode::OK);
    let rows = log["webhooks"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(
        (
            &rows[0]["result"],
            &rows[0]["unknown"],
            &rows[0]["signature"],
            &rows[0]["replayable"]
        ),
        (&json!("unknown"), &json!(1), &json!("ok"), &json!(true))
    );
    assert_eq!(rows[0]["items"][0]["who"], "9198•••10");
    assert!(!log.to_string().contains("919876543210"), "{log}");
    assert_eq!(rows[1]["result"], "handled");

    // A failure of the connection of another organization changes nothing here.
    let (_, none) = h.get("/api/o/other/webhooks").await;
    assert!(
        none["webhooks"].as_array().is_none_or(Vec::is_empty),
        "{none}"
    );
    h.drop().await;
}

#[tokio::test]
async fn the_log_keeps_a_post_to_handle_it_again() {
    let (h, id, path) = receiving().await;
    let path = path.as_str();
    h.send(ask("m1")).await;
    let body = status_of("wamid.1", "read", 1_760_000_020);
    let (s, _) = outside(&h, Method::POST, path, &body, Some("sha256=00")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = outside(&h, Method::POST, path, "hello", Some(&sign("hello"))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = outside(&h, Method::POST, path, &body, Some(&sign(&body))).await;
    assert_eq!(s, StatusCode::OK);
    let rows = async |q: &str| {
        let (s, v) = h.get(&format!("/api/o/demo/webhooks{q}")).await;
        assert_eq!(s, StatusCode::OK);
        v["webhooks"].as_array().unwrap().clone()
    };
    let refused = rows("?result=refused").await;
    assert_eq!(
        (refused.len(), &refused[0]["replayable"]),
        (1, &json!(false))
    );
    assert_eq!(rows("?result=unreadable").await.len(), 1);
    let good = rows(&format!("?connection={id}&result=handled")).await;
    let row = good[0]["id"].as_str().unwrap();

    let again = format!("/api/o/demo/webhooks/{row}/replay");
    let (s, v) = h.post(&again, json!({})).await;
    assert_eq!(
        (s, &v["replays"], &v["result"]),
        (StatusCode::OK, &json!(1), &json!("handled")),
        "{v}"
    );
    assert_eq!(delivery(&h, "m1").await["status"], "read");
    let (s, _) = h.post("/api/o/demo/webhooks/nope/replay", json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let refused = format!(
        "/api/o/demo/webhooks/{}/replay",
        refused[0]["id"].as_str().unwrap()
    );
    let (s, e) = h.post(&refused, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");

    // What is kept is sealed.
    let kept = h
        .records
        .db
        .collection::<mongodb::bson::Document>(crate::webhooks::BODIES)
        .find_one(doc! { "_id": row })
        .await
        .unwrap()
        .unwrap();
    assert!(!format!("{kept:?}").contains("wamid"));
    h.drop().await;
}

#[tokio::test]
async fn twilio_is_told_where_to_report() {
    let (ctx, seen) = mock(vec![
        (
            "/2010-04-01/Accounts/AC1.json",
            ok(json!({ "status": "active", "friendly_name": "Acme" })),
        ),
        (
            "/2010-04-01/Accounts/AC1/Messages.json",
            ok(json!({ "sid": "SM1" })),
        ),
    ])
    .await;
    let h = harness(ctx).await;
    let (s, c) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": "twilio-sms", "name": "Texts",
                "values": { "account_sid": "AC1", "from": "+14155550100", "auth_token": "12345" } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap();
    let (_, t) = h
        .post(&format!("/api/o/demo/connections/{id}/test"), json!({}))
        .await;
    assert_eq!(t["ok"], true, "{t}");
    let mut ev = ask("m1");
    ev.data["values"]["channel"] = json!("sms");
    h.send(ev).await;
    assert_eq!(delivery(&h, "m1").await["status"], "sent");
    let form: std::collections::HashMap<String, String> = {
        let seen = seen.lock().unwrap();
        let s = seen
            .iter()
            .find(|s| s.path.ends_with("Messages.json"))
            .unwrap();
        url::form_urlencoded::parse(s.body.as_bytes())
            .into_owned()
            .collect()
    };
    let back = &form["StatusCallback"];
    assert!(
        back.starts_with("https://integrations.example/api/inbound/"),
        "{back}"
    );
    let path = &back[back.find("/api/").unwrap()..];
    // Without Twilio's own signature nothing is taken.
    let (s, _) = outside(
        &h,
        Method::POST,
        path,
        "MessageSid=SM1&MessageStatus=delivered",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(delivery(&h, "m1").await["status"], "sent");
    h.drop().await;
}
