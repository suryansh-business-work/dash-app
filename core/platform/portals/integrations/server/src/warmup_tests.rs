//! What Communications' email warm-up asks of Integrations, from its event to the answer, against MongoDB and a local
//! stand-in for Gmail and a sending service.

use crate::asks_tests::{answered, please};
use crate::health_tests::{MEMBER, ORG, OWNER, STRANGER, by, company};
use crate::inbound_tests::harness_with;
use crate::mock_tests::{Replies, Reply, Seen, answer, mock_live, ok};
use crate::oauth_tests::come_back;
use crate::routes_tests::{LIST, add};
use crate::{Integrations, health, store, warmup};
use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use mongodb::bson::{Document, doc};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const TOKEN: &str = "/token";
const WHO: &str = "/v1/userinfo";
const REVOKE: &str = "/revoke";
const MESSAGES: &str = "/gmail/v1/users/me/messages";
const ONE: &str = "/gmail/v1/users/me/messages/g1";
const MODIFY: &str = "/gmail/v1/users/me/messages/g1/modify";
const LABELS: &str = "/gmail/v1/users/me/labels";
const SEND: &str = "/gmail/v1/users/me/messages/send";
const BREVO: &str = "/v3/smtp/email";
const ME: &str = "dev@localhost";

const SENDING: &str = "https://www.googleapis.com/auth/gmail.send";
const CHANGING: &str = "https://www.googleapis.com/auth/gmail.modify";
const READING: &str = "https://www.googleapis.com/auth/gmail.readonly";

fn granted() -> String {
    format!("openid email {SENDING} {CHANGING}")
}

fn b64(text: &str) -> String {
    URL_SAFE.encode(text)
}

/// A warm-up mail as Gmail answers for it.
fn gmail_mail(labels: &[&str]) -> Value {
    let part = |kind: &str, text: &str| json!({ "mimeType": kind, "filename": "", "body": { "data": b64(text) } });
    json!({ "id": "g1", "threadId": "t1", "labelIds": labels, "payload": { "mimeType": "multipart/alternative",
        "headers": [{ "name": "Subject", "value": "Quick question" }, { "name": "Message-Id", "value": "<m1@x.example>" },
            { "name": "References", "value": "<m0@x.example>" }],
        "parts": [part("text/plain", "Hello there"), part("text/html", "<p>Hello</p>")] } })
}

struct Desk {
    h: Harness,
    ext: Arc<Integrations>,
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Replies,
    asked: AtomicU32,
}

fn who(address: &str) -> Reply {
    ok(json!({ "sub": address, "email": address }))
}

impl Desk {
    async fn new() -> Self {
        let tokens = json!({ "access_token": "tok-a", "refresh_token": "tok-r", "expires_in": 3600, "scope": granted() });
        let (ctx, seen, replies) = mock_live(vec![
            (TOKEN, ok(tokens)),
            (WHO, who("Main@acme.example")),
            (REVOKE, ok(json!({}))),
            (MESSAGES, ok(json!({ "messages": [{ "id": "g1" }] }))),
            (ONE, ok(gmail_mail(&["SPAM"]))),
            (MODIFY, ok(json!({}))),
            (
                LABELS,
                ok(json!({ "labels": [{ "id": "Label_7", "name": "Warm-up" }] })),
            ),
            (SEND, ok(json!({ "id": "s1", "threadId": "t1" }))),
            (BREVO, ok(json!({ "messageId": "<b1@brevo>" }))),
        ])
        .await;
        let (h, ext) = harness_with(ctx).await;
        Self {
            h,
            ext,
            seen,
            replies,
            asked: AtomicU32::new(0),
        }
    }

    async fn ask_as(&self, org: &str, what: &str, args: Value) -> Value {
        let id = format!("w{}", self.asked.fetch_add(1, Ordering::Relaxed));
        let mut ev = please(&id, org, &format!("mailbox.{what}"), &args);
        ev.actor = ME.into();
        self.h.send(ev).await;
        answered(&self.h, org, &id).await
    }

    async fn ask(&self, what: &str, args: Value) -> Value {
        let v = self.ask_as("demo", what, args).await;
        assert_eq!(v["status"], "completed", "{what}: {v}");
        v["data"].clone()
    }

    async fn refused(&self, what: &str, args: Value) -> String {
        let v = self.ask_as("demo", what, args).await;
        assert_eq!(v["status"], "failed", "{what}: {v}");
        v["error"].as_str().unwrap().to_owned()
    }

    /// A Gmail mailbox as it is after the owner signed in, with the permission Google says it granted.
    async fn gmail(&self, name: &str, address: &str, warmup: &str, scope: &str) -> String {
        let app = json!({ "client_id": "cid", "client_secret": "app-secret", "warmup": warmup });
        let id = add(&self.h, "gmail", name, app).await;
        let coll = store::coll(&self.h.records.db);
        let d = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
        let mut c = store::open(&self.ext.vault, &d).unwrap();
        c.secrets
            .insert("access_token".into(), json!(format!("tok-{name}")));
        c.account.insert("name".into(), json!(address));
        c.account.insert("scope".into(), json!(scope));
        store::save_secrets(&self.h.records.db, &self.ext.vault, &c)
            .await
            .unwrap();
        self.set(&id, doc! { "status": "connected" }).await;
        id
    }

    /// A mailbox that may take part.
    async fn ready(&self, name: &str, address: &str) -> String {
        self.gmail(name, address, "yes", &granted()).await
    }

    async fn relay(&self) -> String {
        let values = json!({ "api_key": "br-secret", "from_email": "relay@acme.example" });
        add(&self.h, "brevo", "Relay", values).await
    }

    async fn set(&self, id: &str, set: Document) {
        store::coll(&self.h.records.db)
            .update_one(doc! { "_id": id }, doc! { "$set": set })
            .await
            .unwrap();
    }

    async fn kept(&self, id: &str) -> Option<Document> {
        let coll = store::coll(&self.h.records.db);
        coll.find_one(doc! { "_id": id }).await.unwrap()
    }

    fn calls(&self, path: &str) -> Vec<Seen> {
        let seen = self.seen.lock().unwrap();
        seen.iter().filter(|s| s.path == path).cloned().collect()
    }
}

fn query(url: &Value) -> HashMap<String, String> {
    let url = url::Url::parse(url.as_str().unwrap()).unwrap();
    url.query_pairs().into_owned().collect()
}

/// The mail a call carried, as a mail server reads it.
fn raw_of(s: &Seen) -> String {
    let raw = s.json()["raw"].as_str().unwrap().to_owned();
    String::from_utf8(URL_SAFE_NO_PAD.decode(raw).unwrap()).unwrap()
}

#[tokio::test]
async fn only_working_email_senders_of_the_organization_may_join() {
    let d = Desk::new().await;
    let office = json!({ "host": "smtp.acme.example", "port": "587", "security": "starttls", "username": "u", "password": "pw",
        "from_email": "Acme <Hi@Acme.example>" });
    let smtp = add(&d.h, "smtp", "Office", office).await;
    let relay = d.relay().await;
    d.ready("Main", "main@acme.example").await;
    let off = add(
        &d.h,
        "brevo",
        "Old",
        json!({ "api_key": "k", "from_email": "old@acme.example" }),
    )
    .await;
    let hidden = add(
        &d.h,
        "resend",
        "Finance only",
        json!({ "api_key": "re_secret", "from_email": "fin@acme.example" }),
    )
    .await;
    d.set(&off, doc! { "active": false }).await;
    d.set(&hidden, doc! { "portals": ["finance"] }).await;
    let names = |v: &Value| -> Vec<String> {
        let mut all: Vec<String> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect();
        all.sort();
        all
    };
    let found = d.ask("warmup-senders", json!({})).await;
    assert_eq!(names(&found), ["Office", "Relay"], "{found}");
    let office = found["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == smtp)
        .unwrap();
    assert_eq!(
        (&office["address"], &office["provider"]),
        (&json!("hi@acme.example"), &json!("SMTP"))
    );

    // One that is not working is not offered; neither are the connections of another organization.
    d.set(&relay, doc! { "status": "error" }).await;
    assert_eq!(names(&d.ask("warmup-senders", json!({})).await), ["Office"]);
    let other = d.ask_as("other", "warmup-senders", json!({})).await;
    assert_eq!(other["data"]["items"], json!([]));
    // No key is told.
    assert!(!format!("{found}").contains("br-secret"));
    d.h.drop().await;
}

#[tokio::test]
async fn the_owner_grants_the_permission_to_change_mail_and_it_is_kept() {
    let d = Desk::new().await;
    let app = json!({ "client_id": "cid", "client_secret": "app-secret", "reply_to": "boss@acme.example" });
    let id = add(&d.h, "gmail", "Main", app).await;
    let state = |items: &Value| {
        let one = items["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .cloned()
            .unwrap();
        one["warmup"].clone()
    };

    // Reading only: the permission to change mail is not asked for.
    let going = d.ask("connect", json!({ "connection": id })).await;
    let scope = &query(&going["url"])["scope"];
    assert!(
        scope.contains(READING) && !scope.contains(CHANGING),
        "{scope}"
    );

    // Asked for warm-up: Google is asked for the permission, and what it granted is kept.
    let going = d
        .ask("connect", json!({ "connection": id, "warmup": true }))
        .await;
    let scope = &query(&going["url"])["scope"];
    assert!(
        scope.contains(CHANGING) && scope.contains(READING),
        "{scope}"
    );
    assert_eq!(
        d.kept(&id)
            .await
            .unwrap()
            .get_document("config")
            .unwrap()
            .get_str("warmup"),
        Err(mongodb::bson::document::ValueAccessError::NotPresent),
        "nothing changes before they agreed"
    );
    let state_now = query(&going["url"])["state"].clone();
    let (s, _) = come_back(&d.h, &format!("state={state_now}&code=c1")).await;
    assert!(s.is_redirection());
    let accounts = d.ask("accounts", json!({})).await;
    assert_eq!(state(&accounts), "ready", "{accounts}");
    let kept = d.kept(&id).await.unwrap();
    assert_eq!(
        kept.get_document("config").unwrap().get_str("warmup"),
        Ok("yes")
    );
    assert!(
        kept.get_document("account")
            .unwrap()
            .get_str("scope")
            .unwrap()
            .contains(CHANGING)
    );
    let (_, list) = d.h.get(LIST).await;
    let view = list["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap();
    assert_eq!(view["warmup"], json!({ "on": true, "granted": true }));

    // They unticked it on Google's page: warm-up is on, the permission is not, and the mailbox says so.
    let narrower = json!({ "access_token": "tok-b", "refresh_token": "tok-r", "expires_in": 3600, "scope": format!("openid email {READING}") });
    answer(&d.replies, TOKEN, ok(narrower));
    let going = d
        .ask("connect", json!({ "connection": id, "warmup": true }))
        .await;
    let state_now = query(&going["url"])["state"].clone();
    come_back(&d.h, &format!("state={state_now}&code=c2")).await;
    assert_eq!(state(&d.ask("accounts", json!({})).await), "reauthorize");
    let said = d
        .refused("warmup-find", json!({ "connection": id, "query": "x" }))
        .await;
    assert!(said.starts_with("Press Authorize again"), "{said}");
    // Integrations tells the owner, and the Connections page too.
    let items = health::attention(&d.ext, &d.h.records, "demo")
        .await
        .unwrap();
    let reasons: Vec<&str> = items.iter().filter_map(|i| i["reason"].as_str()).collect();
    assert!(reasons.contains(&"warmup"), "{reasons:?}");
    let (_, list) = d.h.get(LIST).await;
    let view = list["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap();
    assert_eq!(view["warmup"], json!({ "on": true, "granted": false }));

    // Another mailbox through the same app, for warm-up; Microsoft has none.
    let more = d
        .ask(
            "add",
            json!({ "like": id, "name": "Sales", "warmup": true }),
        )
        .await;
    assert!(query(&more["url"])["scope"].contains(CHANGING));
    let ms = add(
        &d.h,
        "microsoft365",
        "Desk",
        json!({ "tenant": "common", "client_id": "m", "client_secret": "s" }),
    )
    .await;
    let no = d
        .refused("connect", json!({ "connection": ms, "warmup": true }))
        .await;
    assert!(no.contains("Gmail mailboxes only"), "{no}");
    let accounts = d.ask("accounts", json!({})).await;
    let one = accounts["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == ms)
        .unwrap();
    assert_eq!(one["warmup"], Value::Null);
    d.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_must_be_allowed_signed_in_and_the_organization_s_own() {
    let d = Desk::new().await;
    let args = |id: &str| json!({ "connection": id, "query": "x" });
    let off = d.gmail("Off", "off@acme.example", "no", &granted()).await;
    let new = d
        .gmail("New", "new@acme.example", "yes", "openid email")
        .await;
    let read = d
        .gmail(
            "Read",
            "read@acme.example",
            "yes",
            &format!("openid {READING}"),
        )
        .await;
    let full = d
        .gmail(
            "Full",
            "full@acme.example",
            "yes",
            "https://mail.google.com/",
        )
        .await;
    let ready = d.ready("Ready", "ready@acme.example").await;
    let lost = d.ready("Lost", "lost@acme.example").await;
    let bad = d.ready("Bad", "bad@acme.example").await;
    let stopped = d.ready("Stopped", "stopped@acme.example").await;
    let hidden = d.ready("Hidden", "hidden@acme.example").await;
    d.set(
        &lost,
        doc! { "status": "needs-authorization", "statusMessage": "Disconnected." },
    )
    .await;
    d.set(
        &bad,
        doc! { "status": "error", "statusMessage": "400 invalid_grant" },
    )
    .await;
    d.set(&stopped, doc! { "active": false }).await;
    d.set(&hidden, doc! { "portals": ["finance"] }).await;
    let relay = d.relay().await;

    for (id, says) in [
        (&off, "switched off for Off"),
        (&new, "Press Authorize again: warm-up needs the permission"),
        (&read, "Press Authorize again: warm-up needs the permission"),
        (&lost, "Press Authorize again: Lost is not signed in"),
        (&bad, "Bad is not working: 400 invalid_grant"),
        (&stopped, "Stopped is switched off in Integrations"),
        (&hidden, "no longer in Integrations"),
        (&"gone".to_owned(), "no longer in Integrations"),
        (&relay, "Gmail mailboxes only"),
        (&String::new(), "Say which mailbox"),
    ] {
        let said = d.refused("warmup-find", args(id)).await;
        assert!(said.contains(says), "{says}: {said}");
    }
    // Full access to the mailbox is enough too.
    for id in [&ready, &full] {
        assert_eq!(d.ask("warmup-find", args(id)).await["found"]["id"], "g1");
    }
    // Nobody reaches a mailbox of another organization.
    let v = d.ask_as("other", "warmup-find", args(&ready)).await;
    assert_eq!(v["status"], "failed");
    assert!(v["error"].as_str().unwrap().contains("no longer"));
    // A request nobody knows is told so.
    assert!(
        d.refused("warmup-dance", json!({}))
            .await
            .contains("does not know")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn a_warm_up_mail_is_found_wherever_the_receiver_put_it() {
    let d = Desk::new().await;
    let id = d.ready("Main", "main@acme.example").await;
    let args = json!({ "connection": id, "query": "\"[wu] ab12\"" });

    let found = d.ask("warmup-find", args.clone()).await;
    assert_eq!(
        found["found"],
        json!({ "id": "g1", "threadId": "t1", "labels": ["SPAM"], "subject": "Quick question",
            "messageId": "<m1@x.example>", "references": "<m0@x.example>" })
    );
    let asked = &d.calls(MESSAGES)[0];
    assert!(
        asked.query.contains("includeSpamTrash=true"),
        "{}",
        asked.query
    );
    assert!(asked.query.contains("ab12"), "{}", asked.query);
    assert_eq!(asked.auth, "Bearer tok-Main");

    // Not arrived, and gone between the search and the look.
    answer(&d.replies, MESSAGES, ok(json!({ "resultSizeEstimate": 0 })));
    assert_eq!(
        d.ask("warmup-find", args.clone()).await["found"],
        Value::Null
    );
    answer(
        &d.replies,
        MESSAGES,
        ok(json!({ "messages": [{ "id": "g1" }] })),
    );
    answer(
        &d.replies,
        ONE,
        (404, json!({ "error": { "message": "Not Found" } }), vec![]),
    );
    assert_eq!(
        d.ask("warmup-find", args.clone()).await["found"],
        Value::Null
    );

    // Bad input is refused before Gmail is asked.
    let before = d.seen.lock().unwrap().len();
    for query in ["", "   ", &"x".repeat(301), "a\nb"] {
        let said = d
            .refused("warmup-find", json!({ "connection": id, "query": query }))
            .await;
        assert!(said.contains("search"), "{said}");
    }
    assert_eq!(d.seen.lock().unwrap().len(), before);

    // Gmail refuses: for lack of permission the mailbox is asked to sign in again; for being busy it is not.
    answer(
        &d.replies,
        MESSAGES,
        (
            403,
            json!({ "error": { "message": "Insufficient Permission" } }),
            vec![],
        ),
    );
    let said = d.refused("warmup-find", args.clone()).await;
    assert!(said.starts_with("Press Authorize again"), "{said}");
    answer(
        &d.replies,
        MESSAGES,
        (
            403,
            json!({ "error": { "message": "User-rate limit exceeded" } }),
            vec![],
        ),
    );
    let said = d.refused("warmup-find", args.clone()).await;
    assert!(
        !said.contains("Authorize") && said.contains("rate limit"),
        "{said}"
    );
    answer(
        &d.replies,
        MESSAGES,
        (
            500,
            json!({ "error": { "message": "Backend Error" } }),
            vec![],
        ),
    );
    assert!(
        d.refused("warmup-find", args)
            .await
            .contains("Backend Error")
    );

    d.h.drop().await;
}

#[tokio::test]
async fn a_found_mail_is_opened_moved_out_of_spam_and_marked_important() {
    let d = Desk::new().await;
    let id = d.ready("Main", "main@acme.example").await;
    let args = |label: &str| json!({ "connection": id, "id": "g1", "label": label });

    let done = d.ask("warmup-rescue", args("warm-up")).await;
    assert_eq!(done["label"], "warm-up");
    let change = d.calls(MODIFY)[0].json();
    let list = |k: &str| -> Vec<String> {
        change[k]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        list("addLabelIds"),
        ["INBOX", "IMPORTANT", "Label_7"],
        "the label that was there is used"
    );
    let off = list("removeLabelIds");
    for gone in [
        "SPAM",
        "UNREAD",
        "CATEGORY_PROMOTIONS",
        "CATEGORY_SOCIAL",
        "CATEGORY_UPDATES",
        "CATEGORY_FORUMS",
    ] {
        assert!(off.iter().any(|l| l == gone), "{gone}");
    }
    assert!(
        d.calls(LABELS).iter().all(|c| c.method == "GET"),
        "no second label"
    );

    // A label that is not there is made. Without a label, nothing is filed.
    answer(
        &d.replies,
        LABELS,
        ok(json!({ "labels": [], "id": "Label_9", "name": "Fresh" })),
    );
    d.ask("warmup-rescue", args("Fresh")).await;
    let made: Vec<Seen> = d
        .calls(LABELS)
        .into_iter()
        .filter(|c| c.method == "POST")
        .collect();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].json()["name"], "Fresh");
    assert_eq!(
        d.calls(MODIFY)[1].json()["addLabelIds"],
        json!(["INBOX", "IMPORTANT", "Label_9"])
    );
    let labels_asked = d.calls(LABELS).len();
    d.ask("warmup-rescue", args("")).await;
    assert_eq!(d.calls(LABELS).len(), labels_asked);
    assert_eq!(
        d.calls(MODIFY)[2].json()["addLabelIds"],
        json!(["INBOX", "IMPORTANT"])
    );
    answer(&d.replies, LABELS, ok(json!({ "labels": [] })));
    assert!(
        d.refused("warmup-rescue", args("Nameless"))
            .await
            .contains("did not make the label")
    );

    // Bad input is refused before Gmail is asked.
    let before = d.seen.lock().unwrap().len();
    for bad in [
        json!({ "connection": id, "id": "", "label": "x" }),
        json!({ "connection": id, "id": "../../x", "label": "x" }),
        json!({ "connection": id, "id": "g1", "label": "a\nb" }),
        json!({ "connection": id, "id": "g1", "label": "x".repeat(226) }),
    ] {
        d.refused("warmup-rescue", bad).await;
    }
    assert_eq!(d.seen.lock().unwrap().len(), before);

    // Gmail refuses.
    answer(
        &d.replies,
        MODIFY,
        (
            403,
            json!({ "error": { "message": "Insufficient Permission" } }),
            vec![],
        ),
    );
    let said = d.refused("warmup-rescue", args("")).await;
    assert!(said.starts_with("Press Authorize again"), "{said}");
    d.h.drop().await;
}

#[tokio::test]
async fn a_mail_is_read_as_its_words() {
    let d = Desk::new().await;
    let id = d.ready("Main", "main@acme.example").await;
    let args = json!({ "connection": id, "id": "g1" });
    let read = d.ask("warmup-read", args.clone()).await;
    assert_eq!(
        read,
        json!({ "subject": "Quick question", "text": "Hello there" })
    );
    assert_eq!(d.calls(ONE)[0].query, "format=full");

    // A mail with only HTML gives its words; a long one is cut.
    let only_html = json!({ "id": "g1", "threadId": "t1", "labelIds": [], "payload": { "mimeType": "text/html",
        "headers": [{ "name": "Subject", "value": "Hi" }], "body": { "data": b64("<p>Hello&nbsp;<b>you</b></p>") } } });
    answer(&d.replies, ONE, ok(only_html));
    assert_eq!(
        d.ask("warmup-read", args.clone()).await["text"],
        "Hello you"
    );
    let long = json!({ "id": "g1", "payload": { "mimeType": "text/plain", "headers": [], "body": { "data": b64(&"w".repeat(25_000)) } } });
    answer(&d.replies, ONE, ok(long));
    let read = d.ask("warmup-read", args.clone()).await;
    assert_eq!(read["text"].as_str().unwrap().chars().count(), 20_000);
    assert_eq!(read["subject"], "");

    for bad in ["", "a b", "x/y"] {
        d.refused("warmup-read", json!({ "connection": id, "id": bad }))
            .await;
    }
    answer(
        &d.replies,
        ONE,
        (
            401,
            json!({ "error": { "message": "Invalid Credentials" } }),
            vec![],
        ),
    );
    assert!(
        d.refused("warmup-read", args)
            .await
            .starts_with("Press Authorize again")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn a_warm_up_mail_goes_only_between_the_organization_s_own_mailboxes() {
    let d = Desk::new().await;
    let main = d.ready("Main", "Main@acme.example").await;
    d.ready("Second", "second@acme.example").await;
    let relay = d.relay().await;
    let mail = |connection: &str, kind: &str, from: &str, to: &str| json!({ "connection": connection, "kind": kind, "from": from, "to": to, "subject": "Quick question", "text": "Hello there" });

    // Through Gmail: as the mailbox, answers to it, nothing logged as a delivery.
    let sent = d
        .ask(
            "warmup-send",
            mail(&main, "gmail", "main@acme.example", "second@acme.example"),
        )
        .await;
    assert_eq!(sent, json!({ "id": "s1" }));
    let out = &d.calls(SEND)[0];
    let raw = raw_of(out);
    for line in [
        "From: Main@acme.example",
        "To: second@acme.example",
        "Subject: Quick question",
        "Reply-To: main@acme.example",
    ] {
        assert!(raw.contains(line), "{line}: {raw}");
    }
    assert!(raw.contains("Hello there"));
    assert_eq!(out.auth, "Bearer tok-Main");
    assert!(
        !raw.contains("boss@"),
        "the connection's own reply address is not used"
    );

    // Through a sending service: it only sends.
    let sent = d
        .ask(
            "warmup-send",
            mail(&relay, "smtp", "Relay@acme.example", "second@acme.example"),
        )
        .await;
    assert_eq!(sent, json!({ "id": "<b1@brevo>" }));
    let body = d.calls(BREVO)[0].json();
    assert_eq!(body["sender"]["email"], "relay@acme.example");
    assert_eq!(body["to"], json!([{ "email": "second@acme.example" }]));
    assert_eq!(body["replyTo"]["email"], "relay@acme.example");
    assert_eq!(body["textContent"], "Hello there");
    assert_eq!(d.calls(BREVO)[0].header("api-key"), "br-secret");

    // Who may not: a stranger, a mailbox sending as another, the kinds that do not fit, text that is not mail.
    let before = d.seen.lock().unwrap().len();
    let long = "x".repeat(20_001);
    let cases = [
        (
            mail(&main, "gmail", "main@acme.example", "stranger@x.example"),
            "only between the organization's own mailboxes",
        ),
        (
            mail(&main, "gmail", "second@acme.example", "second@acme.example"),
            "sends as main@acme.example",
        ),
        (
            mail(&main, "smtp", "main@acme.example", "second@acme.example"),
            "not one of the organization's email senders",
        ),
        (
            mail(&relay, "gmail", "relay@acme.example", "second@acme.example"),
            "Gmail mailboxes only",
        ),
        (
            mail(&main, "pigeon", "main@acme.example", "second@acme.example"),
            "gmail or smtp",
        ),
        (
            mail(&main, "gmail", "nobody", "second@acme.example"),
            "not an email address",
        ),
        (
            mail(&main, "gmail", "main@acme.example", ""),
            "receiver is needed",
        ),
        (
            mail("", "gmail", "main@acme.example", "second@acme.example"),
            "Say which mailbox",
        ),
        (
            json!({ "connection": main, "kind": "gmail", "from": "main@acme.example", "to": "second@acme.example", "subject": "a\r\nBcc: x@y.example", "text": "t" }),
            "one line",
        ),
        (
            json!({ "connection": main, "kind": "gmail", "from": "main@acme.example", "to": "second@acme.example", "subject": "", "text": "t" }),
            "subject is needed",
        ),
        (
            json!({ "connection": main, "kind": "gmail", "from": "main@acme.example", "to": "second@acme.example", "subject": "s", "text": "  " }),
            "text is needed",
        ),
        (
            json!({ "connection": main, "kind": "gmail", "from": "main@acme.example", "to": "second@acme.example", "subject": "s", "text": long }),
            "text is needed",
        ),
    ];
    for (args, says) in cases {
        let said = d.refused("warmup-send", args).await;
        assert!(said.contains(says), "{says}: {said}");
    }
    assert_eq!(d.seen.lock().unwrap().len(), before, "nothing was sent");

    // Another organization cannot use the mailboxes.
    let v = d
        .ask_as(
            "other",
            "warmup-send",
            mail(&main, "gmail", "main@acme.example", "second@acme.example"),
        )
        .await;
    assert_eq!(v["status"], "failed");

    // The provider refuses.
    answer(
        &d.replies,
        SEND,
        (
            403,
            json!({ "error": { "message": "Insufficient Permission" } }),
            vec![],
        ),
    );
    let said = d
        .refused(
            "warmup-send",
            mail(&main, "gmail", "main@acme.example", "second@acme.example"),
        )
        .await;
    assert!(said.starts_with("Press Authorize again"), "{said}");
    answer(
        &d.replies,
        BREVO,
        (400, json!({ "message": "Sender not valid" }), vec![]),
    );
    let said = d
        .refused(
            "warmup-send",
            mail(&relay, "smtp", "relay@acme.example", "second@acme.example"),
        )
        .await;
    assert!(
        said.contains("Sender not valid") && !said.contains("Authorize"),
        "{said}"
    );
    d.h.drop().await;
}

#[tokio::test]
async fn an_answer_stays_in_the_thread_of_the_mail() {
    let d = Desk::new().await;
    let main = d.ready("Main", "main@acme.example").await;
    d.ready("Second", "second@acme.example").await;
    let reply = |more: Value| {
        let mut v = json!({ "connection": main, "from": "main@acme.example", "to": "second@acme.example", "subject": "Re: Quick question",
            "text": "Thanks, that helps.", "threadId": "t1", "inReplyTo": "<m1@x.example>", "references": "<m0@x.example> <m1@x.example>" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    let sent = d.ask("warmup-reply", reply(json!({}))).await;
    assert_eq!(sent, json!({ "id": "s1" }));
    let out = &d.calls(SEND)[0];
    assert_eq!(out.json()["threadId"], "t1");
    let raw = raw_of(out);
    for line in [
        "From: main@acme.example",
        "To: second@acme.example",
        "Subject: Re: Quick question",
        "In-Reply-To: <m1@x.example>",
        "References: <m0@x.example> <m1@x.example>",
    ] {
        assert!(raw.contains(line), "{line}: {raw}");
    }
    assert!(raw.contains("Thanks, that helps."));

    // The first mail of a thread has nothing to tie to.
    d.ask(
        "warmup-reply",
        reply(json!({ "inReplyTo": "", "references": "" })),
    )
    .await;
    let raw = raw_of(&d.calls(SEND)[1]);
    assert!(
        !raw.contains("In-Reply-To") && !raw.contains("References"),
        "{raw}"
    );

    let before = d.seen.lock().unwrap().len();
    for (more, says) in [
        (
            json!({ "to": "stranger@x.example" }),
            "only between the organization's own mailboxes",
        ),
        (
            json!({ "from": "second@acme.example" }),
            "sends as main@acme.example",
        ),
        (json!({ "threadId": "" }), "thread is needed"),
        (json!({ "threadId": "t 1" }), "not one Gmail knows"),
        (
            json!({ "inReplyTo": "<a>\r\nBcc: x@y.example" }),
            "one line",
        ),
        (json!({ "references": "r".repeat(4001) }), "one line"),
        (json!({ "text": "" }), "text is needed"),
        (json!({ "subject": "" }), "subject is needed"),
    ] {
        let said = d.refused("warmup-reply", reply(more)).await;
        assert!(said.contains(says), "{says}: {said}");
    }
    assert_eq!(d.seen.lock().unwrap().len(), before);
    let v = d.ask_as("other", "warmup-reply", reply(json!({}))).await;
    assert_eq!(v["status"], "failed");
    answer(
        &d.replies,
        SEND,
        (
            500,
            json!({ "error": { "message": "Backend Error" } }),
            vec![],
        ),
    );
    assert!(
        d.refused("warmup-reply", reply(json!({})))
            .await
            .contains("Backend Error")
    );
    d.h.drop().await;
}

#[tokio::test]
async fn a_renewed_token_is_kept_and_no_secret_leaves() {
    let d = Desk::new().await;
    let id = d.ready("Main", "main@acme.example").await;
    // The token ran out: it is renewed before Gmail is asked, and the new one is kept.
    let coll = store::coll(&d.h.records.db);
    let doc = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    let mut c = store::open(&d.ext.vault, &doc).unwrap();
    c.secrets.insert("expires_at".into(), json!(1));
    c.secrets.insert("refresh_token".into(), json!("tok-r"));
    store::save_secrets(&d.h.records.db, &d.ext.vault, &c)
        .await
        .unwrap();
    d.ask("warmup-find", json!({ "connection": id, "query": "x" }))
        .await;
    assert_eq!(d.calls(TOKEN).len(), 1);
    assert_eq!(d.calls(MESSAGES)[0].auth, "Bearer tok-a");
    let again = store::open(&d.ext.vault, &d.kept(&id).await.unwrap()).unwrap();
    assert_eq!(again.secret("access_token"), "tok-a");
    // What was granted is still what Google said.
    assert!(warmup::granted(&again));

    // Refused at renewal: the mailbox is asked to sign in again.
    let mut c = again;
    c.secrets.insert("expires_at".into(), json!(1));
    store::save_secrets(&d.h.records.db, &d.ext.vault, &c)
        .await
        .unwrap();
    answer(
        &d.replies,
        TOKEN,
        (
            400,
            json!({ "error": "invalid_grant", "error_description": "Token has been expired or revoked." }),
            vec![],
        ),
    );
    let said = d
        .refused("warmup-find", json!({ "connection": id, "query": "x" }))
        .await;
    assert!(
        said.contains("invalid_grant") || said.contains("revoked"),
        "{said}"
    );

    let told = crate::inbound_tests::sent(&d.h, "integrations.provider-answers.created").await;
    let all = format!("{told:?}");
    for key in ["app-secret", "tok-a", "tok-r", "tok-Main"] {
        assert!(!all.contains(key), "{key}");
    }
    d.h.drop().await;
}

#[tokio::test]
async fn disconnecting_takes_the_permission_back() {
    let d = Desk::new().await;
    let id = d.ready("Main", "main@acme.example").await;
    let out = d.ask("disconnect", json!({ "connection": id })).await;
    assert_eq!(out["removed"], false);
    assert_eq!(d.calls(REVOKE).len(), 1);
    let kept = d.kept(&id).await.unwrap();
    assert_eq!(
        kept.get_document("config").unwrap().get_str("warmup"),
        Ok("no")
    );
    let conn = store::open(&d.ext.vault, &kept).unwrap();
    assert_eq!(warmup::state(&conn), Some("off"));
    assert!(!warmup::granted(&conn));
    let said = d
        .refused("warmup-find", json!({ "connection": id, "query": "x" }))
        .await;
    assert!(
        said.contains("Press Authorize again") || said.contains("switched off"),
        "{said}"
    );
    d.h.drop().await;
}

#[tokio::test]
async fn managers_revoke_the_access_and_nobody_else() {
    let (ctx, seen, _) = mock_live(vec![(REVOKE, ok(json!({})))]).await;
    let h = company(ctx).await;
    let vault = crate::vault::Vault::from_base64(portal_engine::seal::DEV_KEY).unwrap();
    let list = "/api/o/acme/connections";
    let app = json!({ "client_id": "cid", "client_secret": "cs", "warmup": "yes" });
    let body = json!({ "provider": "gmail", "name": "Main", "values": app });
    let (_, c) = by(&h, OWNER, Method::POST, list, Some(body)).await;
    let id = c["id"].as_str().unwrap().to_owned();
    let url = format!("{list}/{id}/warmup/revoke");
    let relay = json!({ "provider": "brevo", "name": "Relay", "values": { "api_key": "k", "from_email": "r@acme.example" } });
    let (_, r) = by(&h, OWNER, Method::POST, list, Some(relay)).await;
    let relay_url = format!("{list}/{}/warmup/revoke", r["id"].as_str().unwrap());

    // Not signed in: nothing to take back. Not Gmail: no such access.
    let (s, e) = by(&h, OWNER, Method::POST, &url, Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        e["error"].as_str().unwrap().contains("nothing to revoke"),
        "{e}"
    );
    let (s, e) = by(&h, OWNER, Method::POST, &relay_url, Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("Only Gmail"), "{e}");

    let coll = store::coll(&h.records.db);
    let d = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    let mut conn = store::open(&vault, &d).unwrap();
    conn.secrets.insert("access_token".into(), json!("t"));
    conn.secrets
        .insert("refresh_token".into(), json!("r-secret"));
    conn.account.insert("scope".into(), json!(CHANGING));
    store::save_secrets(&h.records.db, &vault, &conn)
        .await
        .unwrap();
    coll.update_one(
        doc! { "_id": &id },
        doc! { "$set": { "status": "connected" } },
    )
    .await
    .unwrap();
    let (_, listed) = by(&h, OWNER, Method::GET, list, None).await;
    let view = listed["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap();
    assert_eq!(view["warmup"], json!({ "on": true, "granted": true }));

    for who in [MEMBER, STRANGER] {
        let (s, _) = by(&h, who, Method::POST, &url, Some(json!({}))).await;
        assert!(
            matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
            "{who}: {s}"
        );
    }
    assert!(
        seen.lock().unwrap().is_empty(),
        "nothing was revoked for them"
    );
    let (s, out) = by(&h, OWNER, Method::POST, &url, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["removed"], false);
    assert_eq!(seen.lock().unwrap()[0].body, "token=r-secret");
    let now = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    let after = store::open(&vault, &now).unwrap();
    assert!(after.secret("access_token").is_empty() && !warmup::granted(&after));
    assert_eq!(
        now.get_document("config").unwrap().get_str("warmup"),
        Ok("no")
    );
    let (_, listed) = by(&h, OWNER, Method::GET, list, None).await;
    let view = listed["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap();
    assert_eq!(view["warmup"], json!({ "on": false, "granted": false }));

    // The same by an AI client, once the person confirmed.
    store::save_secrets(&h.records.db, &vault, &conn)
        .await
        .unwrap();
    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    let mut ask = json!({ "org": ORG, "connection": id, "reason": "The owner asked." });
    let said = mcp
        .call("revoke_warmup_access", ask.clone())
        .await
        .unwrap_err();
    assert!(said.contains("confirm"), "{said}");
    ask["confirm"] = json!(true);
    let out = mcp.call("revoke_warmup_access", ask).await.unwrap();
    assert_eq!(out["removed"], false, "{out}");
    assert_eq!(seen.lock().unwrap().len(), 2);
    h.drop().await;
}
