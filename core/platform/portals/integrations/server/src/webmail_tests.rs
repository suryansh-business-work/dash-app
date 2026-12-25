//! The mail page of another portal: conversations, one of them, its files and changes, against a local Gmail and Graph.

use crate::mailbox::SORT;
use crate::mock_tests::{conn, mock_live, ok};
use crate::store::Conn;
use crate::webmail::work;
use serde_json::{Value, json};

fn mailbox(provider: &str, reads: &str) -> Conn {
    conn(
        provider,
        json!({ "client_id": "cid", "read_mail": reads }),
        json!({ "client_secret": "cs", "access_token": "at", "refresh_token": "rt" }),
    )
}

fn gmail(id: &str, from: &str, labels: &[&str]) -> Value {
    json!({ "id": id, "threadId": "t1", "labelIds": labels, "snippet": "Ten &amp; two", "internalDate": "1700000000000",
        "payload": { "mimeType": "multipart/mixed", "headers": [
            { "name": "From", "value": from }, { "name": "To", "value": "Shop <shop@acme.example>" }, { "name": "Subject", "value": "Lunch" } ],
            "parts": [
                { "mimeType": "text/plain", "filename": "", "body": { "data": "VGVuIHBsZWFzZQ" } },
                { "mimeType": "application/pdf", "filename": "menu.pdf", "body": { "attachmentId": "f1", "size": 12 } } ] } })
}

#[tokio::test]
async fn gmail_conversations_are_read_and_sorted() {
    const T: &str = "/gmail/v1/users/me/threads";
    let thread = json!({ "id": "t1", "messages": [
        gmail("m1", "Asha <asha@blue.example>", &["INBOX", "UNREAD"]),
        gmail("m2", "Shop <shop@acme.example>", &["SENT", "STARRED"]),
        gmail("m3", "Shop <shop@acme.example>", &["DRAFT"]),
    ] });
    let (ctx, seen, _) = mock_live(vec![
        ("/gmail/v1/users/me/threads/t1/modify", ok(json!({}))),
        ("/gmail/v1/users/me/threads/t1/trash", ok(json!({}))),
        ("/gmail/v1/users/me/threads/t1/untrash", ok(json!({}))),
        ("/gmail/v1/users/me/messages/m2/modify", ok(json!({}))),
        (
            "/gmail/v1/users/me/messages/m1/attachments/f1",
            ok(json!({ "size": 12, "data": "a-_b" })),
        ),
        (
            "/gmail/v1/users/me/messages/m1/attachments/f2",
            ok(json!({ "size": 9_000_000, "data": "a" })),
        ),
        ("/gmail/v1/users/me/threads/t1", ok(thread)),
        (
            T,
            ok(json!({ "threads": [{ "id": "t1" }], "nextPageToken": "n2" })),
        ),
    ])
    .await;
    let mut c = mailbox("gmail", SORT);
    let v = work(
        &ctx,
        &mut c,
        "webmail.threads",
        &json!({ "folder": "inbox", "search": "lunch", "next": "n1" }),
    )
    .await
    .unwrap();
    assert_eq!(v["next"], "n2");
    let row = &v["items"][0];
    assert_eq!(
        (&row["subject"], &row["people"], &row["snippet"]),
        (
            &json!("Lunch"),
            &json!(["Asha", "Shop"]),
            &json!("Ten & two")
        )
    );
    assert_eq!(
        (&row["unread"], &row["starred"]),
        (&json!(true), &json!(true))
    );
    let asked = seen.lock().unwrap()[0].query.clone();
    assert!(
        asked.contains("in%3Ainbox+lunch") && asked.contains("pageToken=n1"),
        "{asked}"
    );

    let v = work(&ctx, &mut c, "webmail.thread", &json!({ "id": "t1" }))
        .await
        .unwrap();
    let mails = v["messages"].as_array().unwrap();
    assert_eq!((mails.len(), &v["subject"]), (2, &json!("Lunch")));
    assert_eq!(mails[0]["text"], "Ten please");
    assert_eq!(
        mails[0]["files"],
        json!([{ "id": "f1", "name": "menu.pdf", "type": "application/pdf", "size": 12 }])
    );
    assert_eq!(mails[0]["from"]["address"], "asha@blue.example");

    let file = |f: &str| json!({ "mail": "m1", "file": f });
    let v = work(&ctx, &mut c, "webmail.file", &file("f1"))
        .await
        .unwrap();
    assert_eq!(v["data"], "a+/b");
    let e = work(&ctx, &mut c, "webmail.file", &file("f2"))
        .await
        .unwrap_err();
    assert!(e.contains("7 MB"), "{e}");

    seen.lock().unwrap().clear();
    for what in ["read", "archive", "star", "bin", "restore"] {
        work(
            &ctx,
            &mut c,
            "webmail.change",
            &json!({ "id": "t1", "what": what }),
        )
        .await
        .unwrap();
    }
    let sent: Vec<(String, Value)> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == "POST")
        .map(|s| (s.path.rsplit('/').next().unwrap().to_owned(), s.json()))
        .collect();
    assert_eq!(sent[0].1["removeLabelIds"], json!(["UNREAD"]));
    assert_eq!(sent[1].1["removeLabelIds"], json!(["INBOX"]));
    assert_eq!(sent[2].1["addLabelIds"], json!(["STARRED"]));
    assert_eq!(
        (sent[3].0.as_str(), sent[4].0.as_str()),
        ("trash", "untrash")
    );
    assert_eq!(sent[5].1["addLabelIds"], json!(["INBOX"]));

    for (kind, args) in [
        ("webmail.thread", json!({ "id": "../x" })),
        ("webmail.threads", json!({ "folder": "spam" })),
        ("webmail.change", json!({ "id": "t1", "what": "burn" })),
        ("webmail.other", json!({})),
    ] {
        assert!(work(&ctx, &mut c, kind, &args).await.is_err(), "{kind}");
    }
}

#[tokio::test]
async fn microsoft_conversations_are_read_and_sorted() {
    let person =
        |name: &str| json!({ "emailAddress": { "name": name, "address": "Asha@Blue.example" } });
    let mail = |id: &str, folder: &str, at: &str| {
        json!({ "id": id, "conversationId": "c1", "subject": "Lunch", "bodyPreview": "Ten", "from": person(if folder == "sent" { "" } else { "Asha" }),
            "toRecipients": [], "ccRecipients": [], "replyTo": [], "receivedDateTime": at, "isRead": folder == "sent", "isDraft": false,
            "flag": { "flagStatus": "notFlagged" }, "hasAttachments": folder != "sent", "parentFolderId": folder,
            "body": { "contentType": "text", "content": "Ten please" }, "internetMessageId": "<1@x>" })
    };
    let two = json!({ "value": [mail("m2", "sent", "2026-01-02T10:00:00Z"), mail("m1", "in", "2026-01-01T10:00:00Z")],
        "@odata.nextLink": "https://graph.microsoft.com/v1.0/next" });
    let (ctx, seen, _) = mock_live(vec![
        ("/v1.0/me/mailFolders/inbox/messages", ok(two.clone())),
        ("/v1.0/me/mailFolders/sentitems", ok(json!({ "id": "sent" }))),
        ("/v1.0/me/messages/m1/attachments/f1", ok(json!({ "size": 12, "contentBytes": "YQ==" }))),
        ("/v1.0/me/messages/m1/attachments", ok(json!({ "value": [{ "id": "f1", "name": "menu.pdf", "contentType": "application/pdf", "size": 12 }] }))),
        ("/v1.0/me/messages/m1/move", ok(json!({}))),
        ("/v1.0/me/messages/m2/move", ok(json!({}))),
        ("/v1.0/me/messages/m1", ok(json!({}))),
        ("/v1.0/me/messages/m2", ok(json!({}))),
        ("/v1.0/me/messages", ok(two)),
    ])
    .await;
    let mut c = mailbox("microsoft365", SORT);
    let v = work(
        &ctx,
        &mut c,
        "webmail.threads",
        &json!({ "folder": "inbox" }),
    )
    .await
    .unwrap();
    assert_eq!(v["next"], "2");
    let row = &v["items"][0];
    assert_eq!((&row["count"], &row["unread"]), (&json!(2), &json!(true)));
    assert_eq!(row["people"], json!(["Asha@Blue.example", "Asha"]));
    for (folder, search) in [("starred", ""), ("all", "lu\"nch")] {
        let ask = json!({ "folder": folder, "search": search, "next": "40" });
        work(&ctx, &mut c, "webmail.threads", &ask).await.unwrap();
    }
    let asked: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.query.clone())
        .collect();
    assert!(
        asked[1].contains("flagged") && asked[1].contains("40"),
        "{asked:?}"
    );
    assert!(
        asked[2].contains("search") && !asked[2].contains("orderby"),
        "{asked:?}"
    );

    let v = work(&ctx, &mut c, "webmail.thread", &json!({ "id": "c1" }))
        .await
        .unwrap();
    let mails = v["messages"].as_array().unwrap();
    assert_eq!(
        (&mails[0]["id"], &mails[1]["id"]),
        (&json!("m1"), &json!("m2")),
        "oldest first"
    );
    assert_eq!(mails[0]["files"][0]["name"], "menu.pdf");
    let v = work(
        &ctx,
        &mut c,
        "webmail.file",
        &json!({ "mail": "m1", "file": "f1" }),
    )
    .await
    .unwrap();
    assert_eq!(v["data"], "YQ==");

    seen.lock().unwrap().clear();
    for what in ["read", "star", "unstar", "archive", "bin"] {
        work(
            &ctx,
            &mut c,
            "webmail.change",
            &json!({ "id": "c1", "what": what }),
        )
        .await
        .unwrap();
    }
    let sent: Vec<(String, Value)> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.method != "GET")
        .map(|s| (s.path.replace("/v1.0/me/messages/", ""), s.json()))
        .collect();
    let paths: Vec<&str> = sent.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(
        paths,
        [
            "m1", "m2", "m2", "m1", "m2", "m1/move", "m1/move", "m2/move"
        ]
    );
    assert_eq!(sent[5].1["destinationId"], "archive");
    assert_eq!(sent[7].1["destinationId"], "deleteditems");
    let odd = json!({ "id": "c1", "what": "burn" });
    assert!(work(&ctx, &mut c, "webmail.change", &odd).await.is_err());
}

#[tokio::test]
async fn a_mailbox_that_is_only_read_is_not_changed() {
    let (ctx, _, _) = mock_live(vec![]).await;
    let change = json!({ "id": "t1", "what": "read" });
    let mut c = mailbox("gmail", "yes");
    let e = work(&ctx, &mut c, "webmail.change", &change)
        .await
        .unwrap_err();
    assert!(e.contains("only be read"), "{e}");
    let mut c = mailbox("gmail", "no");
    assert!(
        work(
            &ctx,
            &mut c,
            "webmail.threads",
            &json!({ "folder": "inbox" })
        )
        .await
        .is_err()
    );
    let mut c = mailbox("smtp", "yes");
    assert!(
        work(
            &ctx,
            &mut c,
            "webmail.threads",
            &json!({ "folder": "inbox" })
        )
        .await
        .is_err()
    );
}
