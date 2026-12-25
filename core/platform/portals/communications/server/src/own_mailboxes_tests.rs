//! My mailboxes, end to end against MongoDB; Integrations is played by the test.

use crate::slack_tests::reply;
use crate::tests::{ORG, world};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

#[tokio::test]
async fn a_member_connects_and_manages_their_own() {
    let (w, _, _) = world().await;
    let mine = json!({ "items": [{ "id": "m1", "address": "asha@gmail.com", "usual": true }], "apps": [{ "id": "c1", "kind": "gmail", "name": "Gmail" }] });
    let ((s, v), asked) = tokio::join!(w.get("/my-mailboxes"), reply(&w, ORG, Ok(mine.clone())));
    assert_eq!((s, &v["items"]), (StatusCode::OK, &mine["items"]));
    assert!(v["integrations"].as_str().unwrap().contains("/connections"));
    assert_eq!(asked["kind"], "mailbox.own-accounts");

    let going = json!({ "id": "m2", "url": "https://accounts.google.com/x" });
    let ((s, v), asked) = tokio::join!(
        w.post("/my-mailboxes", json!({ "like": "c1" })),
        reply(&w, ORG, Ok(going.clone()))
    );
    assert_eq!((s, &v), (StatusCode::OK, &going));
    assert_eq!(asked["kind"], "mailbox.own-add");
    assert_eq!(asked["args"]["like"], "c1");
    for action in ["connect", "usual", "test", "disconnect"] {
        let path = format!("/my-mailboxes/m1/{action}");
        let ((s, _), asked) = tokio::join!(w.post(&path, json!({})), reply(&w, ORG, Ok(json!({}))));
        assert_eq!(s, StatusCode::OK, "{action}");
        assert_eq!(asked["kind"], format!("mailbox.own-{action}"));
        assert_eq!(asked["args"], json!({ "connection": "m1" }));
    }
    let (s, _) = w.post("/my-mailboxes/m1/read", json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // The assistant of a person has the same doors.
    w.boss(Method::GET, "/compose", None).await;
    let mut mcp = w.h.mcp_as(ORG, "boss@acme.com", true).await;
    let (said, _) = tokio::join!(
        mcp.call("list_my_mailboxes", json!({})),
        reply(&w, ORG, Ok(mine))
    );
    assert_eq!(said.unwrap()["items"][0]["id"], "m1");
    for (action, kind) in [("add", "mailbox.own-add"), ("test", "mailbox.own-test")] {
        let args = json!({ "mailbox": "c1", "action": action, "reason": "asked" });
        let (said, asked) = tokio::join!(
            mcp.call("manage_my_mailbox", args),
            reply(&w, ORG, Ok(going.clone()))
        );
        assert!(said.is_ok());
        assert_eq!(asked["kind"], kind);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn an_email_goes_from_the_mailbox_of_who_writes_it() {
    let (w, _, _) = world().await;
    let mut draft = json!({ "channel": "email", "to": "ravi@x.com", "subject": "Hi", "body": "Hello", "connection": "mine" });
    let (s, v) = w.post("/compose/send", draft.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["ids"][0].as_str().unwrap().to_owned();
    let path = format!("/m/messages/{id}");
    let (_, message) = w.get(&path).await;
    let values = &message["values"];
    assert_eq!(values["sendAs"], "asha@acme.com");
    assert!(values["connection"].as_str().unwrap_or_default().is_empty());
    draft["channel"] = json!("sms");
    draft["to"] = json!("+919876543210");
    let (s, v) = w.post("/compose/check", draft).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["errors"]["connection"].is_string(), "{v}");

    // Nobody else changes it or sends it again; they can only stop it. Nor does a person write as another.
    let change = |key: &str, to: &str| {
        let mut values = values.clone();
        values[key] = json!(to);
        json!({ "values": values, "version": message["version"] })
    };
    let (s, v) = w
        .boss(Method::PUT, &path, Some(change("subject", "Pay me")))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (_, v) = w
        .boss(
            Method::POST,
            "/messages/retry",
            Some(json!({ "ids": [id] })),
        )
        .await;
    assert!(v.to_string().contains("somebody's own mailbox"), "{v}");
    let (s, v) = w
        .boss(Method::PUT, &path, Some(change("status", "cancelled")))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let as_boss = json!({ "values": { "recipient": "ravi@x.com", "channel": "email", "subject": "Hi", "body": "x", "status": "queued", "sendAs": "boss@acme.com" } });
    let (s, v) = w.post("/m/messages", as_boss).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    // The CRM says who writes.
    let values = json!({ "recipient": "lead@x.com", "channel": "email", "subject": "Offer", "body": "<p>x</p>", "status": "queued", "sendAs": "boss@acme.com" });
    let data = json!({ "id": "b1", "title": "x", "values": values, "changed": [], "source": null });
    let ev = Envelope::new(
        "crm.broadcast-messages.created",
        "crm",
        ORG,
        "boss@acme.com",
        0,
        data,
    );
    w.h.send(ev).await;
    let (_, all) = w.get("/m/messages").await;
    let found = |v: &Value| {
        v["values"]["recipient"] == "lead@x.com" && v["values"]["sendAs"] == "boss@acme.com"
    };
    assert!(all["items"].as_array().unwrap().iter().any(found), "{all}");
    w.h.drop().await;
}
