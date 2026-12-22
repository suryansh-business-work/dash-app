//! The status cards: how each kind of connection stands, kept as records for other portals.

use crate::health_tests::{MEMBER, OWNER, STRANGER, by, company};
use crate::mock_tests::mock;
use crate::slot_status::{MODULE, status, sweep, sync_org};
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::testing::Harness;
use serde_json::{Value, json};

async fn resend(h: &Harness) -> String {
    let body = json!({ "provider": "resend", "name": "Mail", "values": { "api_key": "re_key", "from_email": "a@x.example" } });
    let (s, c) = by(
        h,
        OWNER,
        Method::POST,
        "/api/o/acme/connections",
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    c["id"].as_str().unwrap().to_owned()
}

async fn kept(h: &Harness, org: &str) -> Vec<Document> {
    h.records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": mongodb::bson::Bson::Null })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap()
}

fn of(d: &Document) -> (String, String) {
    let v = d.get_document("values").unwrap();
    (
        v.get_str("state").unwrap().to_owned(),
        v.get_str("message").unwrap().to_owned(),
    )
}

#[test]
fn a_kind_of_connection_comes_to_one_of_four_states() {
    let one = |more: Document| {
        let mut d = doc! { "name": "Mail", "provider": "resend", "isDefault": true, "active": true, "status": "connected" };
        d.extend(more);
        d
    };
    let say = |d: Document| {
        let s = status("email", &[&d]);
        (
            s["state"].as_str().unwrap().to_owned(),
            s["message"].as_str().unwrap().to_owned(),
        )
    };
    assert_eq!(
        say(one(doc! {})),
        ("working".into(), "Sends through Mail.".into())
    );
    assert_eq!(
        say(one(doc! { "active": false })),
        ("off".into(), "Mail is switched off.".into())
    );
    assert_eq!(
        say(one(doc! { "status": "error" })).1,
        "Mail does not work: test it, or fix its keys."
    );
    assert_eq!(
        say(one(doc! { "status": "error", "statusMessage": "Bad key." })).1,
        "Mail does not work: Bad key."
    );
    assert_eq!(
        say(one(doc! { "lastTest": { "ok": false } })).1,
        "The last test of Mail failed."
    );
    assert_eq!(
        say(one(doc! { "balance": { "low": true } })),
        ("attention".into(), "Mail is low on credit.".into())
    );
    // Without a default, nothing is chosen; the card still counts what is there.
    let spare = one(doc! { "isDefault": false });
    let s = status("email", &[&spare]);
    assert_eq!(
        (&s["state"], &s["connections"], &s["connection"]),
        (&json!("off"), &json!(1), &json!(""))
    );
    assert_eq!(s["message"], "No connection is chosen to send through.");
    let s = status("email", &[&one(doc! {})]);
    assert_eq!(
        (&s["provider"], &s["connection"]),
        (&json!("Resend"), &json!("Mail"))
    );
}

#[tokio::test]
async fn the_records_follow_the_connections_and_only_what_changed_is_written() {
    let (ctx, _) = mock(vec![]).await;
    let h = company(ctx).await;
    let id = resend(&h).await;
    sync_org(&h.records, "acme").await.unwrap();
    let rows = kept(&h, "acme").await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let slot = rows[0]
        .get_document("values")
        .unwrap()
        .get_str("slot")
        .unwrap()
        .to_owned();
    assert_eq!(slot, "email");
    let first = rows[0].get_i64("version").unwrap_or(1);

    // Nothing changed: nothing is written.
    sync_org(&h.records, "acme").await.unwrap();
    let rows = kept(&h, "acme").await;
    assert_eq!(rows[0].get_i64("version").unwrap_or(1), first);

    // A connection switched off changes the card.
    let (s, _) = by(
        &h,
        OWNER,
        Method::PUT,
        &format!("/api/o/acme/connections/{id}/active"),
        Some(json!({ "active": false })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    sync_org(&h.records, "acme").await.unwrap();
    let rows = kept(&h, "acme").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(of(&rows[0]), ("off".into(), "Mail is switched off.".into()));

    // The last one removed: the card says "none", once.
    let (s, _) = by(
        &h,
        OWNER,
        Method::DELETE,
        &format!("/api/o/acme/connections/{id}"),
        None,
    )
    .await;
    assert!(s.is_success(), "{s}");
    sweep(&h.records).await.unwrap();
    let rows = kept(&h, "acme").await;
    assert_eq!(
        of(&rows[0]),
        ("none".into(), "Nothing is connected.".into())
    );
    let version = rows[0].get_i64("version").unwrap_or(1);
    sweep(&h.records).await.unwrap();
    assert_eq!(
        kept(&h, "acme").await[0].get_i64("version").unwrap_or(1),
        version
    );
    // Another organization has nothing, so nothing was kept for it.
    assert!(kept(&h, "other").await.is_empty());
}

#[tokio::test]
async fn a_member_reads_the_status_of_every_kind_and_a_stranger_does_not() {
    let (ctx, _) = mock(vec![]).await;
    let h = company(ctx).await;
    resend(&h).await;
    let (s, v) = by(&h, MEMBER, Method::GET, "/api/o/acme/slots", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let all = v["slots"].as_array().unwrap();
    let email = all.iter().find(|s| s["slot"] == "email").unwrap();
    assert_eq!(email["state"], "working");
    assert!(
        all.iter().any(|s| s["state"] == "none"
            && s["message"] == "Nothing is connected."
            && s["group"].is_string()),
        "{all:?}"
    );
    let (s, _) = by(&h, STRANGER, Method::GET, "/api/o/acme/slots", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_ai_client_asks_for_one_kind_or_all() {
    let (ctx, _) = mock(vec![]).await;
    let h = company(ctx).await;
    resend(&h).await;
    let mut mcp = h.mcp_as("acme", OWNER, false).await;
    let v: Value = mcp
        .call(
            "get_connection_status",
            json!({ "org": "acme", "slot": " email " }),
        )
        .await
        .unwrap();
    let one = v["slots"].as_array().unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0]["state"], "working");
    let v = mcp
        .call("get_connection_status", json!({ "org": "acme" }))
        .await
        .unwrap();
    assert!(v["slots"].as_array().unwrap().len() > 1);
}
