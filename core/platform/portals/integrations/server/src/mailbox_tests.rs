//! Reading an inbox, against MongoDB and a local mock of Gmail and Microsoft Graph.

use crate::health_tests::{MEMBER, ORG, OWNER, STRANGER, by, company};
use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Replies, Reply, Seen, answer, conn, mock_live, ok};
use crate::routes_tests::LIST;
use crate::{Integrations, mailbox, oauth, store};
use axum::http::{Method, StatusCode};
use base64::Engine;
use mongodb::bson::{DateTime, doc};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::Arc;

const MAIL: &str = "integrations.inbound-emails.created";
const LISTED: &str = "/gmail/v1/users/me/messages";
const INBOX: &str = "/v1.0/me/mailFolders/inbox/messages";

fn b64(text: &str) -> String {
    base64::engine::general_purpose::URL_SAFE.encode(text)
}

fn ids(all: &[&str]) -> Reply {
    ok(json!({ "messages": all.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() }))
}

fn mail(from: &str, labels: &[&str], more: &[(&str, &str)]) -> Value {
    let mut headers = vec![
        json!({ "name": "From", "value": from }),
        json!({ "name": "To", "value": "Shop <shop@acme.example>" }),
        json!({ "name": "Subject", "value": "Where is my order?" }),
        json!({ "name": "Message-Id", "value": "<m1@x.example>" }),
    ];
    headers.extend(more.iter().map(|(n, v)| json!({ "name": n, "value": v })));
    json!({ "threadId": "t1", "labelIds": labels, "internalDate": "1797600000000", "payload": { "mimeType": "multipart/mixed",
        "headers": headers, "parts": [
            { "mimeType": "multipart/alternative", "parts": [
                { "mimeType": "text/plain", "filename": "", "body": { "data": b64("Order A-1?\n> quoted") } },
                { "mimeType": "text/html", "filename": "", "body": { "data": b64("<p>Order A-1?</p>") } }] },
            { "mimeType": "image/png", "filename": "photo.png", "body": { "attachmentId": "a", "size": 1200 } }] } })
}

/// A connected mailbox, as after signing in.
async fn mailbox_of(h: &Harness, ext: &Integrations, provider: &str, read: &str) -> String {
    let values = json!({ "client_id": "cid", "client_secret": "cs", "read_mail": read });
    let id = crate::routes_tests::add(h, provider, "Shop mail", values).await;
    signed_in(h, ext, &id).await;
    id
}

async fn signed_in(h: &Harness, ext: &Integrations, id: &str) {
    let coll = store::coll(&h.records.db);
    let d = coll.find_one(doc! { "_id": id }).await.unwrap().unwrap();
    let mut c = store::open(&ext.vault, &d).unwrap();
    c.secrets.insert("access_token".into(), json!("tok-secret"));
    c.account.insert("name".into(), json!("Shop@acme.example"));
    store::save_secrets(&h.records.db, &ext.vault, &c)
        .await
        .unwrap();
    let set = doc! { "$set": { "status": "connected" } };
    coll.update_one(doc! { "_id": id }, set).await.unwrap();
}

/// Makes every mailbox due and runs the schedule.
async fn run(h: &Harness, ext: &Integrations) {
    let now = doc! { "$set": { "mail.nextAt": DateTime::now() } };
    let had = doc! { "mail.nextAt": { "$exists": true } };
    store::coll(&h.records.db)
        .update_many(had, now)
        .await
        .unwrap();
    mailbox::sweep(ext, &h.records).await.unwrap();
}

async fn world(
    replies: Vec<(&'static str, Reply)>,
) -> (
    Harness,
    Arc<Integrations>,
    Arc<std::sync::Mutex<Vec<Seen>>>,
    Replies,
) {
    let (ctx, seen, replies) = mock_live(replies).await;
    let (h, ext) = harness_with(ctx).await;
    (h, ext, seen, replies)
}

#[tokio::test]
async fn each_new_mail_is_told_once() {
    let (h, ext, seen, replies) = world(vec![
        (LISTED, ids(&["m1"])),
        (
            "/gmail/v1/users/me/messages/m1",
            ok(mail(
                "\"Rao, Asha\" <Asha@x.example>",
                &["INBOX"],
                &[("In-Reply-To", "<m0@acme.example>")],
            )),
        ),
        (
            "/gmail/v1/users/me/messages/m2",
            ok(mail("no-reply@x.example", &["INBOX"], &[])),
        ),
        (
            "/gmail/v1/users/me/messages/m3",
            ok(mail("shop@acme.example", &["INBOX"], &[])),
        ),
        (
            "/gmail/v1/users/me/messages/m4",
            ok(mail("a@x.example", &["SENT"], &[])),
        ),
    ])
    .await;
    let id = mailbox_of(&h, &ext, "gmail", "yes").await;
    mailbox_of(&h, &ext, "microsoft365", "no").await;

    // The first run only says from when on.
    run(&h, &ext).await;
    assert!(seen.lock().unwrap().is_empty());
    run(&h, &ext).await;
    let told = sent(&h, MAIL).await;
    assert_eq!(told.len(), 1);
    let v = &told[0]["data"]["values"];
    assert_eq!(
        json!([
            v["from"],
            v["name"],
            v["to"],
            v["subject"],
            v["text"],
            v["inReplyTo"],
            v["messageId"],
            v["threadId"],
            v["automated"],
            v["cut"]
        ]),
        json!([
            "asha@x.example",
            "Rao, Asha",
            ["shop@acme.example"],
            "Where is my order?",
            "Order A-1?\n> quoted",
            "<m0@acme.example>",
            "<m1@x.example>",
            "t1",
            false,
            false
        ])
    );
    assert_eq!(
        v["attachments"],
        json!([{ "name": "photo.png", "type": "image/png", "size": 1200 }])
    );
    assert_eq!(
        (&v["connection"], &v["mailbox"]),
        (&json!(id), &json!("shop@acme.example"))
    );
    assert!(v["at"].as_str().unwrap().starts_with("2026-12-18"));
    assert!(!told[0].to_string().contains("tok-secret"));
    let asked = seen.lock().unwrap()[0].clone();
    assert_eq!(asked.auth, "Bearer tok-secret");
    assert!(asked.query.contains("in%3Ainbox"), "{}", asked.query);

    // Newest first from Gmail, told oldest first; its own mail, a sent one and one that is gone are not told.
    answer(&replies, LISTED, ids(&["gone", "m4", "m3", "m2", "m1"]));
    run(&h, &ext).await;
    run(&h, &ext).await;
    let told = sent(&h, MAIL).await;
    assert_eq!(told.len(), 2);
    assert_eq!(told[1]["data"]["values"]["automated"], true);
    let reads = |id: &str| {
        let path = format!("{LISTED}/{id}");
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path == path)
            .count()
    };
    assert_eq!((reads("m1"), reads("m3"), reads("gone")), (1, 1, 1));

    let (_, l) = h.get(LIST).await;
    let c = &l["connections"][0];
    assert_eq!(
        (&c["mail"]["error"], &c["mail"]["told"]),
        (&json!(""), &json!(0))
    );
    assert!(c["mail"]["at"].is_number());
    h.drop().await;
}

#[tokio::test]
async fn many_mails_come_in_turns() {
    let names: Vec<String> = (0..60).map(|n| format!("x{n}")).collect();
    let all: Vec<&str> = names.iter().map(String::as_str).collect();
    let (first, second) = all.split_at(30);
    let mut page = ids(first).1;
    page["nextPageToken"] = json!("p2");
    let (h, ext, seen, replies) = world(vec![(LISTED, ok(page))]).await;
    mailbox_of(&h, &ext, "gmail", "yes").await;
    run(&h, &ext).await;
    // The same page again and again: it stops after some pages, and every mail is gone already.
    run(&h, &ext).await;
    let pages = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.path == LISTED)
        .count();
    assert_eq!(pages, 20);
    answer(&replies, LISTED, ids(second));
    run(&h, &ext).await;
    let got = |seen: &std::sync::Mutex<Vec<Seen>>| {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path != LISTED)
            .count()
    };
    assert_eq!(got(&seen), 60);
    answer(
        &replies,
        LISTED,
        ids(&(0..60)
            .map(|n| &*format!("y{n}").leak())
            .collect::<Vec<_>>()),
    );
    run(&h, &ext).await;
    assert_eq!(got(&seen), 110);
    // More wait, so it is due at once.
    mailbox::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(got(&seen), 120);
    h.drop().await;
}

#[tokio::test]
async fn graph_mails_have_the_same_shape() {
    let letter = |more: Value| {
        let mut v = json!({ "internetMessageId": "<g1@x.example>", "conversationId": "c9", "subject": "Hello", "isDraft": false,
            "from": { "emailAddress": { "name": "Asha", "address": "Asha@x.example" } }, "hasAttachments": true,
            "toRecipients": [{ "emailAddress": { "address": "shop@acme.example" } }],
            "replyTo": [{ "emailAddress": { "address": "desk@x.example" } }], "receivedDateTime": "2026-12-19T08:00:00Z",
            "body": { "contentType": "text", "content": "Hi there" },
            "internetMessageHeaders": [{ "name": "Auto-Submitted", "value": "auto-replied" }] });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        ok(v)
    };
    let (h, ext, seen, replies) = world(vec![
        (INBOX, ok(json!({ "value": [{ "id": "g1" }, { "id": "g2" }, { "id": "g3" }], "@odata.nextLink": "https://elsewhere.example/more" }))),
        ("/v1.0/me/messages/g1", letter(json!({}))),
        ("/v1.0/me/messages/g1/attachments", ok(json!({ "value": [{ "name": "bill.pdf", "contentType": "application/pdf", "size": 9 }] }))),
        ("/v1.0/me/messages/g2", letter(json!({ "isDraft": true }))),
        ("/v1.0/me/messages/g3", letter(json!({ "from": null }))),
    ])
    .await;
    mailbox_of(&h, &ext, "microsoft365", "yes").await;
    run(&h, &ext).await;
    run(&h, &ext).await;
    let told = sent(&h, MAIL).await;
    assert_eq!(told.len(), 1);
    let v = &told[0]["data"]["values"];
    assert_eq!(
        json!([
            v["from"],
            v["text"],
            v["replyTo"],
            v["automated"],
            v["threadId"],
            v["attachments"][0]["name"],
            v["at"]
        ]),
        json!([
            "asha@x.example",
            "Hi there",
            "desk@x.example",
            true,
            "c9",
            "bill.pdf",
            "2026-12-19T08:00:00Z"
        ])
    );
    assert!(
        !seen.lock().unwrap().iter().any(|s| s.path == "/more"),
        "the key goes only to Microsoft"
    );
    let first = seen.lock().unwrap()[0].clone();
    assert!(first.query.contains("receivedDateTime"), "{}", first.query);

    answer(
        &replies,
        INBOX,
        ok(json!({ "value": [], "@odata.nextLink": "https://graph.microsoft.com/v1.0/next" })),
    );
    answer(
        &replies,
        "/v1.0/next",
        ok(json!({ "value": [{ "id": "g4" }] })),
    );
    let html = json!({ "hasAttachments": false, "body": { "contentType": "html", "content": "<p>Hi</p>" }, "internetMessageHeaders": null });
    answer(&replies, "/v1.0/me/messages/g4", letter(html));
    run(&h, &ext).await;
    let told = sent(&h, MAIL).await;
    assert_eq!(told[1]["data"]["values"]["text"], "Hi");
    h.drop().await;
}

#[tokio::test]
async fn a_problem_is_shown_and_tried_later() {
    let no = (
        403,
        json!({ "error": { "message": "Request had insufficient authentication scopes." } }),
        vec![],
    );
    let (h, ext, seen, replies) = world(vec![(LISTED, no)]).await;
    let id = mailbox_of(&h, &ext, "gmail", "yes").await;
    run(&h, &ext).await;
    run(&h, &ext).await;
    let (_, v) = h.get("/api/o/demo/attention").await;
    let item = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["reason"] == "mail")
        .unwrap();
    assert_eq!(item["action"], "authorize");
    assert!(
        item["text"]
            .as_str()
            .unwrap()
            .contains("its own permission"),
        "{item}"
    );
    let before = seen.lock().unwrap().len();
    mailbox::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), before, "not at once");

    // A mail that breaks off half way is told in the next run.
    answer(&replies, LISTED, ids(&["m2", "m1"]));
    answer(
        &replies,
        "/gmail/v1/users/me/messages/m1",
        ok(mail("a@x.example", &[], &[])),
    );
    answer(
        &replies,
        "/gmail/v1/users/me/messages/m2",
        (500, json!({ "message": "down" }), vec![]),
    );
    run(&h, &ext).await;
    assert_eq!(sent(&h, MAIL).await.len(), 1);
    let (_, v) = h.get("/api/o/demo/attention").await;
    assert!(
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["reason"] == "mail" && i["action"] == "diagnostics")
    );
    answer(
        &replies,
        "/gmail/v1/users/me/messages/m2",
        ok(mail("b@x.example", &[], &[])),
    );
    run(&h, &ext).await;
    assert_eq!(sent(&h, MAIL).await.len(), 2);

    // Switched off, it forgets where it was: what comes meanwhile is never told.
    let (_, l) = h.get(LIST).await;
    let edit = json!({ "name": "Shop mail", "version": l["connections"][0]["version"], "values": { "client_id": "cid", "read_mail": "no" } });
    let (s, c) = h.put(&format!("{LIST}/{id}"), edit).await;
    assert_eq!(
        (s, &c["mail"], &c["status"]),
        (StatusCode::OK, &Value::Null, &json!("connected")),
        "{c}"
    );
    let (s, e) = h.post(&format!("{LIST}/{id}/mail"), json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("Reading is off"));
    h.drop().await;
}

#[test]
fn only_a_mailbox_that_is_read_asks_to_be_read() {
    let url = |provider: &str, read: &str| {
        let c = conn(
            provider,
            json!({ "client_id": "c", "read_mail": read }),
            json!({}),
        );
        oauth::authorize_url(&c, "https://x.example/cb", "s", None).unwrap()
    };
    assert!(url("gmail", "yes").contains("gmail.readonly"));
    assert!(!url("gmail", "no").contains("gmail.readonly"));
    assert!(url("microsoft365", "yes").contains("Mail.Read"));
    assert!(!url("microsoft365", "").contains("Mail.Read"));
    assert!(url("gmail", mailbox::SORT).contains("gmail.modify"));
    assert!(url("microsoft365", mailbox::SORT).contains("Mail.ReadWrite"));
}

#[tokio::test]
async fn managers_read_a_mailbox_at_once() {
    let (ctx, _, _) = mock_live(vec![(LISTED, ids(&[]))]).await;
    let h = company(ctx).await;
    let values = json!({ "client_id": "cid", "client_secret": "cs", "read_mail": "yes" });
    let body = json!({ "provider": "gmail", "name": "Shop mail", "values": values });
    let list = "/api/o/acme/connections";
    let (_, c) = by(&h, OWNER, Method::POST, list, Some(body)).await;
    let id = c["id"].as_str().unwrap().to_owned();
    let url = format!("{list}/{id}/mail");
    for who in [MEMBER, STRANGER] {
        let (s, _) = by(&h, who, Method::POST, &url, Some(json!({}))).await;
        assert!(
            matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
            "{who}: {s}"
        );
    }
    let (s, e) = by(&h, OWNER, Method::POST, &url, Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("not working"), "{e}");
    let vault = crate::vault::Vault::from_base64(portal_engine::seal::DEV_KEY).unwrap();
    let coll = store::coll(&h.records.db);
    let d = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    let mut conn = store::open(&vault, &d).unwrap();
    conn.secrets.insert("access_token".into(), json!("t"));
    store::save_secrets(&h.records.db, &vault, &conn)
        .await
        .unwrap();
    coll.update_one(
        doc! { "_id": &id },
        doc! { "$set": { "status": "connected" } },
    )
    .await
    .unwrap();
    let (s, r) = by(&h, OWNER, Method::POST, &url, Some(json!({}))).await;
    assert_eq!(
        (s, r),
        (
            StatusCode::OK,
            json!({ "told": 0, "busy": false, "started": true })
        )
    );
    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    let ask = json!({ "org": ORG, "connection": id, "reason": "The owner asked." });
    let v = mcp.call("read_mailbox", ask.clone()).await.unwrap();
    assert_eq!(v, json!({ "told": 0, "busy": false, "started": false }));
    let busy = doc! { "$set": { "mail.busyUntil": DateTime::from_millis(DateTime::now().timestamp_millis() + 60_000) } };
    coll.update_one(doc! { "_id": &id }, busy).await.unwrap();
    assert_eq!(mcp.call("read_mailbox", ask).await.unwrap()["busy"], true);
    h.drop().await;
}
