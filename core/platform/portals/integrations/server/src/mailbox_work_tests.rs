//! Connecting, reading and disconnecting mailboxes for Communications, against MongoDB and a local stand-in for Google
//! and Microsoft.

use crate::asks_tests::{answered, please};
use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Replies, Reply, Seen, answer, mock_live, ok};
use crate::oauth_tests::come_back;
use crate::routes_tests::add;
use crate::{Integrations, mailbox, store};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const TOKEN: &str = "/token";
pub const WHO: &str = "/v1/userinfo";
const REVOKE: &str = "/revoke";
pub const ME: &str = "dev@localhost";

pub struct Desk {
    pub h: Harness,
    ext: Arc<Integrations>,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    pub replies: Replies,
    asked: AtomicU32,
}

pub fn who(address: &str) -> Reply {
    ok(json!({ "sub": address, "email": address }))
}

impl Desk {
    /// Google that knows one account, and a connection with its app that nobody signed in to.
    pub async fn new() -> (Self, String) {
        let tokens =
            json!({ "access_token": "tok-a", "refresh_token": "tok-r", "expires_in": 3600 });
        let (ctx, seen, replies) = mock_live(vec![
            (TOKEN, ok(tokens)),
            (WHO, who("Help@acme.example")),
            (REVOKE, ok(json!({}))),
        ])
        .await;
        let (h, ext) = harness_with(ctx).await;
        let app = json!({ "client_id": "cid", "client_secret": "app-secret", "reply_to": "boss@acme.example" });
        let id = add(&h, "gmail", "Main", app).await;
        let asked = AtomicU32::new(0);
        (
            Self {
                h,
                ext,
                seen,
                replies,
                asked,
            },
            id,
        )
    }

    pub async fn ask_as(&self, org: &str, by: &str, what: &str, args: Value) -> Value {
        let id = format!("m{}", self.asked.fetch_add(1, Ordering::Relaxed));
        let mut ev = please(&id, org, &format!("mailbox.{what}"), &args);
        ev.actor = by.into();
        self.h.send(ev).await;
        answered(&self.h, org, &id).await
    }

    pub async fn ask(&self, what: &str, args: Value) -> Value {
        let v = self.ask_as("demo", ME, what, args).await;
        assert_eq!(v["status"], "completed", "{v}");
        v["data"].clone()
    }

    pub async fn refused(&self, what: &str, args: Value) -> String {
        let v = self.ask_as("demo", ME, what, args).await;
        assert_eq!(v["status"], "failed", "{v}");
        v["error"].as_str().unwrap().to_owned()
    }

    pub async fn one(&self, id: &str) -> Value {
        let all = self.ask("accounts", json!({})).await;
        let items = all["items"].as_array().unwrap();
        items.iter().find(|m| m["id"] == id).cloned().unwrap()
    }

    /// Signs in on the provider's page; where the browser ends.
    pub async fn sign_in(&self, url: &Value) -> String {
        let state = query(url)["state"].clone();
        let (s, to) = come_back(&self.h, &format!("state={state}&code=c1")).await;
        assert!(s.is_redirection());
        to
    }

    pub async fn kept(&self, id: &str) -> Option<Document> {
        let coll = store::coll(&self.h.records.db);
        coll.find_one(doc! { "_id": id }).await.unwrap()
    }

    pub async fn set(&self, id: &str, set: Document) {
        store::coll(&self.h.records.db)
            .update_one(doc! { "_id": id }, doc! { "$set": set })
            .await
            .unwrap();
    }

    pub fn revoked(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        let all = seen.iter().filter(|s| s.path == REVOKE);
        all.map(|s| s.body.clone()).collect()
    }
}

fn query(url: &Value) -> HashMap<String, String> {
    let url = url::Url::parse(url.as_str().unwrap()).unwrap();
    url.query_pairs().into_owned().collect()
}

#[tokio::test]
async fn a_person_signs_in_and_the_inbox_is_read() {
    let (d, id) = Desk::new().await;
    let before = d.one(&id).await;
    assert_eq!(
        (&before["state"], &before["reads"], &before["added"]),
        (&json!("disconnected"), &json!(false), &json!(false))
    );
    let going = d.ask("connect", json!({ "connection": id })).await;
    let q = query(&going["url"]);
    assert!(
        q["scope"].contains("gmail.readonly"),
        "reading is asked for"
    );
    assert_eq!(
        q["redirect_uri"],
        "https://integrations.example/api/oauth/callback"
    );
    assert_eq!(
        d.one(&id).await["reads"],
        false,
        "nothing changes before they agreed"
    );
    let to = d.sign_in(&going["url"]).await;
    let home = portal_engine::config::portal_url("communications");
    assert_eq!(to, format!("{home}/o/demo/mailboxes?connected={id}"));
    let after = d.one(&id).await;
    assert_eq!(
        (&after["state"], &after["reads"], &after["address"]),
        (
            &json!("connected"),
            &json!(true),
            &json!("help@acme.example")
        )
    );
    assert!(after["connectedAt"].is_string());

    // The schedule reads it: from the first run on, each mail once.
    answer(
        &d.replies,
        "/gmail/v1/users/me/messages",
        ok(json!({ "messages": [{ "id": "g1" }] })),
    );
    let mail = json!({ "threadId": "t", "labelIds": ["INBOX"], "internalDate": "1797600000000", "payload": { "mimeType": "text/plain",
        "headers": [{ "name": "From", "value": "Asha <asha@x.example>" }, { "name": "Subject", "value": "Hello" }], "body": { "data": "SGk" } } });
    answer(&d.replies, "/gmail/v1/users/me/messages/g1", ok(mail));
    for _ in 0..3 {
        d.set(&id, doc! { "mail.nextAt": DateTime::now() }).await;
        mailbox::sweep(&d.ext, &d.h.records).await.unwrap();
    }
    let told = sent(&d.h, "integrations.inbound-emails.created").await;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["data"]["values"]["mailbox"], "help@acme.example");
    let read = d.one(&id).await;
    assert!(read["lastReadAt"].is_string());
    assert_eq!(read["lastError"], "");
    let now = d.ask("read", json!({ "connection": id })).await;
    assert_eq!(
        (&now["told"], &now["busy"]),
        (&json!(0), &json!(false)),
        "{now}"
    );

    d.ask("stop", json!({ "connection": id })).await;
    let quiet = d.one(&id).await;
    assert_eq!(
        (&quiet["state"], &quiet["reads"], &quiet["lastReadAt"]),
        (&json!("connected"), &json!(false), &Value::Null)
    );
    assert!(
        d.refused("read", json!({ "connection": id }))
            .await
            .contains("off")
    );

    // What went over the events holds no key and no token.
    let all = format!(
        "{:?}",
        sent(&d.h, "integrations.provider-answers.created").await
    );
    for key in ["app-secret", "tok-a", "tok-r"] {
        assert!(!all.contains(key), "{key}");
    }
    d.h.drop().await;
}

#[tokio::test]
async fn only_who_began_ends_a_sign_in() {
    let (d, id) = Desk::new().await;
    let args = json!({ "connection": id });
    let other = d
        .ask_as("demo", "ravi@acme.example", "connect", args.clone())
        .await;
    let to = d.sign_in(&other["data"]["url"]).await;
    let home = portal_engine::config::portal_url("communications");
    assert!(
        to.starts_with(&format!("{home}/o/demo/mailboxes?error=")) && to.contains("someone+else"),
        "{to}"
    );
    assert_eq!(d.one(&id).await["state"], "disconnected");
    // One that was begun again: the first address no longer works, and each works once.
    let first = d.ask("connect", args.clone()).await;
    let second = d.ask("connect", args.clone()).await;
    let state = |v: &Value| query(&v["url"])["state"].clone();
    let old = come_back(&d.h, &format!("state={}&code=c1", state(&first))).await;
    assert_eq!(old.0, StatusCode::BAD_REQUEST);
    let no = come_back(
        &d.h,
        &format!("state={}&error=access_denied", state(&second)),
    )
    .await;
    assert!(no.1.contains("/mailboxes?error="), "{}", no.1);
    let again = come_back(&d.h, &format!("state={}&code=c1", state(&second))).await;
    assert_eq!(again.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        d.one(&id).await["reads"],
        false,
        "they said no, so nothing is read"
    );

    // Nobody reaches a mailbox of another organization, or one that is not for Communications.
    assert_eq!(
        d.ask_as("other", ME, "accounts", json!({})).await["data"]["items"],
        json!([])
    );
    for what in ["connect", "read", "stop", "disconnect"] {
        let v = d.ask_as("other", ME, what, args.clone()).await;
        assert_eq!(v["status"], "failed", "{what}: {v}");
    }
    let like = json!({ "like": id, "name": "Mine" });
    assert_eq!(d.ask_as("other", ME, "add", like).await["status"], "failed");
    d.set(&id, doc! { "portals": ["finance"] }).await;
    assert_eq!(d.ask("accounts", json!({})).await["items"], json!([]));
    assert!(d.refused("connect", args).await.contains("no longer"));
    assert!(
        d.refused("dance", json!({ "connection": id }))
            .await
            .contains("no longer")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn another_mailbox_takes_the_same_app_and_goes_when_disconnected() {
    let (d, id) = Desk::new().await;
    let going = d.ask("connect", json!({ "connection": id })).await;
    d.sign_in(&going["url"]).await;
    for (args, why) in [
        (json!({ "like": id, "name": " " }), "name"),
        (json!({ "like": "gone", "name": "Sales" }), "no longer"),
    ] {
        assert!(d.refused("add", args).await.contains(why));
    }
    let more = d.ask("add", json!({ "like": id, "name": "Sales" })).await;
    let sales = more["id"].as_str().unwrap().to_owned();
    let kept = d.kept(&sales).await.unwrap();
    let config = kept.get_document("config").unwrap();
    assert_eq!(config.get_str("client_id"), Ok("cid"));
    assert!(config.get("reply_to").is_none(), "only the app comes along");
    assert_eq!(kept.get_bool("isDefault"), Ok(false));

    // Signing in to the account that is connected already would read it twice.
    let to = d.sign_in(&more["url"]).await;
    assert!(to.contains("connected+already"), "{to}");
    assert_eq!(d.one(&sales).await["state"], "disconnected");
    answer(&d.replies, WHO, who("sales@acme.example"));
    let more = d.ask("connect", json!({ "connection": sales })).await;
    d.sign_in(&more["url"]).await;
    let one = d.one(&sales).await;
    assert_eq!(
        (&one["state"], &one["added"], &one["address"]),
        (
            &json!("connected"),
            &json!(true),
            &json!("sales@acme.example")
        )
    );

    // Somebody reads it: not now.
    let soon = DateTime::from_millis(DateTime::now().timestamp_millis() + 60_000);
    d.set(&sales, doc! { "mail.busyUntil": soon }).await;
    assert!(
        d.refused("disconnect", json!({ "connection": sales }))
            .await
            .contains("being read")
    );
    d.set(&sales, doc! { "mail.busyUntil": DateTime::now() })
        .await;
    let out = d.ask("disconnect", json!({ "connection": sales })).await;
    assert_eq!(out, json!({ "removed": true, "note": "" }));
    assert!(d.kept(&sales).await.is_none());
    assert_eq!(d.revoked(), ["token=tok-r"]);

    // The one entered in Integrations stays there with its app; Google does not answer well.
    answer(&d.replies, REVOKE, (500, json!({}), vec![]));
    let out = d.ask("disconnect", json!({ "connection": id })).await;
    assert_eq!(out["removed"], false);
    assert!(out["note"].as_str().unwrap().contains("did not confirm"));
    let one = d.one(&id).await;
    assert_eq!(
        (&one["state"], &one["reads"], &one["address"]),
        (&json!("disconnected"), &json!(false), &json!(""))
    );
    let conn = store::open(&d.ext.vault, &d.kept(&id).await.unwrap()).unwrap();
    assert_eq!(conn.secret("client_secret"), "app-secret");
    assert!(conn.secret("access_token").is_empty() && conn.secret("refresh_token").is_empty());
    d.set(&id, doc! { "active": false }).await;
    assert_eq!(d.one(&id).await["state"], "off");
    assert!(
        d.refused("connect", json!({ "connection": id }))
            .await
            .contains("switched off")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn microsoft_keeps_the_permission_and_a_broken_one_says_why() {
    let (d, _) = Desk::new().await;
    let me = json!({ "mail": "desk@acme.example" });
    answer(&d.replies, "/v1.0/me", ok(me));
    let app = json!({ "tenant": "common", "client_id": "mid", "client_secret": "ms" });
    let id = add(&d.h, "microsoft365", "Desk", app).await;
    answer(
        &d.replies,
        "/common/oauth2/v2.0/token",
        ok(json!({ "access_token": "m1" })),
    );
    let going = d.ask("connect", json!({ "connection": id })).await;
    let q = query(&going["url"]);
    assert!(q["scope"].contains("Mail.Read") && q.contains_key("code_challenge"));
    d.sign_in(&going["url"]).await;
    assert_eq!(d.one(&id).await["state"], "connected");
    d.set(
        &id,
        doc! { "status": "error", "statusMessage": "400 invalid_grant" },
    )
    .await;
    let bad = d.one(&id).await;
    assert_eq!(
        (&bad["state"], &bad["problem"]),
        (&json!("error"), &json!("400 invalid_grant"))
    );
    // Another person's account on the same connection: only what comes from now on is told.
    d.set(&id, doc! { "mail": { "since": DateTime::now() } })
        .await;
    answer(
        &d.replies,
        "/v1.0/me",
        ok(json!({ "userPrincipalName": "new@acme.example" })),
    );
    let going = d.ask("connect", json!({ "connection": id })).await;
    d.sign_in(&going["url"]).await;
    let kept = d.kept(&id).await.unwrap();
    assert!(kept.get("mail").is_none());
    let out = d.ask("disconnect", json!({ "connection": id })).await;
    assert!(out["note"].as_str().unwrap().contains("Microsoft keeps"));
    assert!(d.revoked().is_empty());
    d.h.drop().await;
}
