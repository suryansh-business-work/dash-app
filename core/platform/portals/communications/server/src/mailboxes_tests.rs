//! Mailboxes, end to end against MongoDB; Integrations and Support are played by the test.

use crate::slack_tests::reply;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};

impl World {
    async fn support_says(&self, kind: &str, source: &str, org: &str, id: &str, values: Value) {
        let data =
            json!({ "id": id, "title": "x", "values": values, "changed": [], "source": null });
        let kind = format!("support.mailboxes.{kind}");
        let ev = Envelope::new(&kind, source, org, "boss@acme.com", 0, data);
        self.h.send(ev).await;
    }

    async fn rule(&self, kind: &str, id: &str, more: Value) {
        let mut v = json!({ "mailbox": "Help@acme.com", "displayName": "Acme help", "active": true, "aiEnabled": true,
            "ticketType": "support", "slaMinHours": 24, "slaMaxHours": 48, "fromInbox": true, "lastReceivedAt": "2026-12-19T10:00:00Z" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.support_says(kind, "support", ORG, id, v).await;
    }

    async fn mailboxes(&self, accounts: Value) -> Value {
        let ((s, v), asked) = tokio::join!(self.get("/mailboxes"), reply(self, ORG, Ok(accounts)));
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(asked["kind"], "mailbox.accounts");
        v
    }
}

#[tokio::test]
async fn shows_each_inbox_with_the_rule_of_support() {
    let (w, _, _) = world().await;
    w.seed(
        "mailboxes",
        json!({ "email": "help@acme.com", "ticketType": "problem" }),
    )
    .await;
    let one = json!({ "items": [{ "id": "c1", "address": "help@acme.com", "state": "connected" }, { "id": "c2", "address": "" }] });
    let typed = w.mailboxes(one.clone()).await;
    assert_eq!(
        typed["items"][0]["rule"],
        Value::Null,
        "a row typed by hand is no rule"
    );
    assert_eq!(typed["waiting"], json!([]));

    w.rule("created", "r1", json!({})).await;
    w.rule("created", "r1", json!({})).await;
    w.rule(
        "created",
        "r2",
        json!({ "mailbox": "old@acme.com", "slaMaxHours": null, "active": false }),
    )
    .await;
    // Not from Support, and of another organization.
    w.support_says(
        "created",
        "marketing",
        ORG,
        "r3",
        json!({ "mailbox": "x@acme.com" }),
    )
    .await;
    w.support_says(
        "created",
        "support",
        "other",
        "r4",
        json!({ "mailbox": "y@other.com" }),
    )
    .await;
    let v = w.mailboxes(one.clone()).await;
    assert_eq!(
        v["items"][0]["rule"],
        json!({ "address": "help@acme.com", "displayName": "Acme help", "opens": "support", "promise": "24 to 48 hours",
            "ai": true, "answers": true, "takes": true })
    );
    assert_eq!(v["items"][1]["rule"], Value::Null);
    assert_eq!(v["waiting"].as_array().unwrap().len(), 1);
    assert_eq!(v["waiting"][0]["address"], "old@acme.com");
    assert_eq!(v["waiting"][0]["promise"], "24 hours");
    assert!(
        v["support"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/o/{ORG}/mail-automation"))
    );

    // The address of a rule moves, a mail that came is no change, and a deleted rule goes.
    let rows = w.get("/m/mailboxes").await.1;
    assert_eq!(rows["total"], 2, "{rows}");
    w.rule(
        "updated",
        "r1",
        json!({ "lastReceivedAt": "2026-12-19T11:00:00Z" }),
    )
    .await;
    let same = w.get("/m/mailboxes").await.1;
    assert_eq!(rows["items"], same["items"], "nothing was written");
    w.rule("updated", "r1", json!({ "mailbox": "desk@acme.com" }))
        .await;
    w.rule("deleted", "r2", json!({ "mailbox": "old@acme.com" }))
        .await;
    let v = w.mailboxes(one).await;
    assert_eq!(v["items"][0]["rule"], Value::Null);
    assert_eq!(v["waiting"][0]["address"], "desk@acme.com");
    assert_eq!(v["waiting"].as_array().unwrap().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn says_so_when_integrations_does_not_answer() {
    let (w, _, _) = world().await;
    let (s, v) = w.get("/mailboxes").await;
    assert_eq!(s, StatusCode::GATEWAY_TIMEOUT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("in time"), "{v}");
    // The dashboard and New message stand without it.
    let (s, v) = w.get("/channel-connections").await;
    assert_eq!((s, &v["away"]), (StatusCode::OK, &json!(true)), "{v}");
    assert_eq!(v["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn owners_connect_read_and_disconnect() {
    let (w, _, _) = world().await;
    let going = json!({ "id": "c1", "url": "https://accounts.google.com/x" });
    for action in ["connect", "read", "stop", "disconnect"] {
        let path = format!("/mailboxes/c1/{action}");
        assert_eq!(
            w.post(&path, json!({})).await.0,
            StatusCode::FORBIDDEN,
            "{action}"
        );
        let ((s, v), asked) = tokio::join!(
            w.boss(Method::POST, &path, Some(json!({}))),
            reply(&w, ORG, Ok(going.clone()))
        );
        assert_eq!((s, &v), (StatusCode::OK, &going));
        assert_eq!(asked["kind"], format!("mailbox.{action}"));
        assert_eq!(asked["args"], json!({ "connection": "c1" }));
    }
    let (s, _) = w
        .boss(Method::POST, "/mailboxes/c1/dance", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let new = json!({ "like": "c1", "name": " Sales " });
    assert_eq!(
        w.post("/mailboxes", new.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let (s, v) = w
        .boss(Method::POST, "/mailboxes", Some(json!({ "like": "c1" })))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["name"].is_string());
    // The warm-up permission is asked for only from the warm-up screens.
    let (s, _) = w
        .boss(
            Method::POST,
            "/mailboxes",
            Some(json!({ "like": "c1", "name": "Sales", "warmup": true })),
        )
        .await;
    assert!(s.is_client_error());
    let ((s, v), asked) = tokio::join!(
        w.boss(Method::POST, "/mailboxes", Some(new)),
        reply(&w, ORG, Ok(going.clone()))
    );
    assert_eq!((s, v), (StatusCode::OK, going));
    assert_eq!(asked["args"], json!({ "like": "c1", "name": "Sales" }));
    // What Integrations refuses is said as it is.
    let ((s, v), _) = tokio::join!(
        w.boss(Method::POST, "/mailboxes/c1/read", Some(json!({}))),
        reply(&w, ORG, Err("Reading is off."))
    );
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::BAD_REQUEST, &json!("Reading is off."))
    );

    // The rules cannot be typed here, and the assistant has the same doors.
    let typed = json!({ "values": { "email": "a@acme.com" } });
    assert!(
        w.boss(Method::POST, "/m/mailboxes", Some(typed))
            .await
            .0
            .is_client_error()
    );
    let mut mcp = w.h.mcp_as(ORG, "boss@acme.com", true).await;
    let (said, _) = tokio::join!(
        mcp.call("list_inboxes", json!({})),
        reply(&w, ORG, Ok(json!({ "items": [] })))
    );
    assert_eq!(said.unwrap()["items"], json!([]));
    let args = json!({ "mailbox": "c1", "action": "connect", "reason": "asked" });
    let (said, asked) = tokio::join!(
        mcp.call("manage_inbox", args),
        reply(&w, ORG, Ok(json!({ "url": "https://x.example" })))
    );
    assert_eq!(said.unwrap()["url"], "https://x.example");
    assert_eq!(asked["kind"], "mailbox.connect");
    let new = json!({ "like": "c1", "name": "Sales", "reason": "asked" });
    let (said, asked) = tokio::join!(
        mcp.call("add_inbox", new),
        reply(&w, ORG, Ok(json!({ "url": "https://x.example" })))
    );
    assert!(said.is_ok());
    assert_eq!(asked["kind"], "mailbox.add");
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_sees_nothing() {
    let (w, _, _) = world().await;
    w.rule("created", "r1", json!({})).await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "mia@other.com",
        "owner",
        &["communications"],
        1,
    ))
    .await;
    let mia = sso("mia@other.com", false);
    let path = format!("/api/o/{ORG}/mailboxes");
    let (s, _) = w.h.call(Method::GET, &path, None, Some(&mia)).await;
    assert!(s.is_client_error());
    let mine =
        w.h.call(Method::GET, "/api/o/other/mailboxes", None, Some(&mia));
    let ((s, v), _) = tokio::join!(mine, reply(&w, "other", Ok(json!({ "items": [] }))));
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (&v["items"], &v["waiting"]),
        (&json!([]), &json!([])),
        "{v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn says_which_connection_each_channel_goes_through() {
    let (w, _, _) = world().await;
    let said = json!({ "items": [{ "slot": "email", "name": "Email", "state": "working", "message": "Sends through Resend." }] });
    let ((s, v), asked) = tokio::join!(
        w.get("/channel-connections"),
        reply(&w, ORG, Ok(said.clone()))
    );
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked["kind"], "connections.status");
    assert_eq!(v["items"], said["items"]);
    assert_eq!(v["away"], json!(false));
    assert!(v["setup"].as_str().unwrap().ends_with("/connections"));
    w.h.drop().await;
}
