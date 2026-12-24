//! The questions the warm-up asks Integrations, with Integrations played by the test.

use super::plan::Status;
use super::pool::{Kind, Mailbox};
use super::provider::{Answer, Outgoing, Provider, Via};
use crate::slack_tests::reply;
use crate::tests::{ORG, world};
use portal_engine::records::Actor;
use serde_json::{Value, json};

fn mailbox(kind: Kind) -> Mailbox {
    Mailbox {
        id: "m1".into(),
        email: "ravi@acme.com".into(),
        kind,
        enabled: true,
        status: Status::Warming,
        health: None,
        started_ms: None,
        resumed_ms: None,
        max_per_day: None,
        reply_rate: None,
        languages: vec![],
        connection: "conn-1".into(),
        last_error: String::new(),
        last_error_at: String::new(),
    }
}

#[tokio::test]
async fn accounts_are_the_connected_gmail_mailboxes_and_the_senders() {
    let (w, _, _) = world().await;
    let via = Via {
        records: w.h.records.clone(),
    };
    let actor = Actor::person("boss@acme.com");
    let all = json!({ "items": [
        { "id": "c1", "kind": "gmail", "state": "connected", "address": "Ravi@Acme.com", "name": "Ravi" },
        { "id": "c2", "kind": "gmail", "state": "expired", "address": "old@acme.com" },
        { "id": "c3", "kind": "outlook", "state": "connected", "address": "o@acme.com" },
        { "id": "c4", "kind": "gmail", "state": "connected", "address": "" },
    ] });
    let senders = json!({ "items": [{ "id": "s1", "name": "Newsletter", "address": "news@acme.com" }, { "id": "", "address": "x@y.z" }] });
    let (found, (first, second)) = tokio::join!(via.accounts(ORG, &actor), async {
        let first = reply(&w, ORG, Ok(all)).await;
        let second = reply(&w, ORG, Ok(senders)).await;
        (first, second)
    });
    let found = found.unwrap();
    assert_eq!(
        (first["kind"].clone(), second["kind"].clone()),
        (json!("mailbox.accounts"), json!("mailbox.warmup-senders"))
    );
    assert_eq!(found.gmail.len(), 1);
    assert_eq!(
        (found.gmail[0].id.as_str(), found.gmail[0].address.as_str()),
        ("c1", "ravi@acme.com")
    );
    assert_eq!(found.senders.len(), 1);
    assert_eq!(found.senders[0].name, "Newsletter");
    assert_eq!(found.note, "");

    // Senders that cannot be read are said, and Gmail still shows.
    let (found, _) = tokio::join!(via.accounts(ORG, &actor), async {
        reply(&w, ORG, Ok(json!({ "items": [{ "id": "c1", "kind": "gmail", "state": "connected", "address": "a@b.c" }] }))).await;
        reply(&w, ORG, Err("Not supported yet.")).await;
    });
    let found = found.unwrap();
    assert_eq!((found.gmail.len(), found.senders.len()), (1, 0));
    assert!(
        found.note.contains("could not be read") && found.note.contains("Not supported yet."),
        "{}",
        found.note
    );
    w.h.drop().await;
}

#[tokio::test]
async fn accounts_carry_what_each_gmail_mailbox_may_do_for_the_warmup() {
    let (w, _, _) = world().await;
    let via = Via {
        records: w.h.records.clone(),
    };
    let actor = Actor::person("boss@acme.com");
    let all = json!({ "items": [
        { "id": "c1", "kind": "gmail", "state": "connected", "address": "a@acme.com", "warmup": "ready" },
        { "id": "c2", "kind": "gmail", "state": "connected", "address": "b@acme.com", "warmup": "reauthorize" },
        { "id": "c3", "kind": "gmail", "state": "connected", "address": "c@acme.com", "warmup": "off" },
        { "id": "c4", "kind": "gmail", "state": "connected", "address": "d@acme.com", "warmup": null },
        { "id": "c5", "kind": "gmail", "state": "expired", "address": "e@acme.com", "warmup": "ready" },
    ] });
    let (found, _) = tokio::join!(via.accounts(ORG, &actor), async {
        reply(&w, ORG, Ok(all.clone())).await;
        reply(&w, ORG, Ok(json!({ "items": [] }))).await;
    });
    let states: Vec<Option<String>> = found.unwrap().gmail.into_iter().map(|a| a.warmup).collect();
    assert_eq!(
        states,
        vec![
            Some("ready".into()),
            Some("reauthorize".into()),
            Some("off".into()),
            None
        ]
    );
    // The states alone take one question, and a mailbox without one is left out.
    let (got, asked) = tokio::join!(via.states(ORG, &actor), reply(&w, ORG, Ok(all)));
    assert_eq!(asked["kind"], "mailbox.accounts");
    let got = got.unwrap();
    assert_eq!(got.len(), 3);
    assert_eq!(got["c2"], "reauthorize");
    w.h.drop().await;
}

#[tokio::test]
async fn the_sign_in_pages_of_the_warmup_ask_for_its_permission_at_once() {
    let (w, _, _) = world().await;
    let via = Via {
        records: w.h.records.clone(),
    };
    let actor = Actor::person("boss@acme.com");
    let going = json!({ "id": "c1", "url": "https://accounts.google.com/x" });
    let (got, asked) = tokio::join!(
        via.sign_in(ORG, "c1", &actor),
        reply(&w, ORG, Ok(going.clone()))
    );
    assert_eq!(got.unwrap(), going);
    assert_eq!(asked["kind"], "mailbox.connect");
    assert_eq!(asked["args"], json!({ "connection": "c1", "warmup": true }));
    let (got, asked) = tokio::join!(
        via.sign_in_new(ORG, "c1", "Sales", &actor),
        reply(&w, ORG, Ok(going.clone()))
    );
    assert_eq!(got.unwrap(), going);
    assert_eq!(asked["kind"], "mailbox.add");
    assert_eq!(
        asked["args"],
        json!({ "like": "c1", "name": "Sales", "warmup": true })
    );
    // What Integrations refuses is said as it is.
    let (got, _) = tokio::join!(
        via.sign_in(ORG, "c1", &actor),
        reply(&w, ORG, Err("Connect it in Integrations first."))
    );
    assert!(got.unwrap_err().message.contains("Integrations"));
    w.h.drop().await;
}

#[tokio::test]
async fn every_call_is_a_question_with_the_connection_of_the_mailbox() {
    let (w, _, _) = world().await;
    let via = Via {
        records: w.h.records.clone(),
    };
    let gmail = mailbox(Kind::Gmail);
    let out = Outgoing {
        from: "ravi@acme.com".into(),
        to: "meera@acme.com".into(),
        subject: "Hi".into(),
        text: "Body".into(),
    };
    let (sent, asked) = tokio::join!(
        via.send(ORG, &gmail, &out),
        reply(&w, ORG, Ok(json!({ "id": " g-1 " })))
    );
    assert_eq!(sent.unwrap(), "g-1");
    assert_eq!(asked["kind"], "mailbox.warmup-send");
    assert_eq!(
        asked["args"],
        json!({ "connection": "conn-1", "kind": "gmail", "from": "ravi@acme.com", "to": "meera@acme.com", "subject": "Hi", "text": "Body" })
    );
    let smtp = mailbox(Kind::Smtp);
    let (_, asked) = tokio::join!(
        via.send(ORG, &smtp, &out),
        reply(&w, ORG, Ok(json!({ "id": "x" })))
    );
    assert_eq!(asked["args"]["kind"], "smtp");

    let found = json!({ "found": { "id": "g-2", "threadId": "t-2", "labels": ["SPAM", "UNREAD"], "messageId": "<a@b>", "references": "<r@b>" } });
    let (got, asked) = tokio::join!(
        via.find(ORG, &gmail, "\"AB12CD XY34ZW\""),
        reply(&w, ORG, Ok(found))
    );
    let got = got.unwrap().unwrap();
    assert_eq!(asked["kind"], "mailbox.warmup-find");
    assert_eq!(
        asked["args"],
        json!({ "connection": "conn-1", "query": "\"AB12CD XY34ZW\"" })
    );
    assert_eq!(
        (
            got.id.as_str(),
            got.thread.as_str(),
            got.message_id.as_str(),
            got.references.as_str()
        ),
        ("g-2", "t-2", "<a@b>", "<r@b>")
    );
    assert_eq!(got.labels, vec!["SPAM".to_owned(), "UNREAD".to_owned()]);
    let (got, _) = tokio::join!(
        via.find(ORG, &gmail, "q"),
        reply(&w, ORG, Ok(json!({ "found": null })))
    );
    assert_eq!(got.unwrap(), None);

    let (done, asked) = tokio::join!(
        via.rescue(ORG, &gmail, "g-2", "Warm-up"),
        reply(&w, ORG, Ok(json!({})))
    );
    done.unwrap();
    assert_eq!(
        (asked["kind"].clone(), asked["args"].clone()),
        (
            json!("mailbox.warmup-rescue"),
            json!({ "connection": "conn-1", "id": "g-2", "label": "Warm-up" })
        )
    );

    let (read, asked) = tokio::join!(
        via.read(ORG, &gmail, "g-2"),
        reply(
            &w,
            ORG,
            Ok(json!({ "subject": "Lunch", "text": "Shall we?" }))
        )
    );
    let read = read.unwrap();
    assert_eq!(
        (read.subject.as_str(), read.text.as_str()),
        ("Lunch", "Shall we?")
    );
    assert_eq!(
        (asked["kind"].clone(), asked["args"].clone()),
        (
            json!("mailbox.warmup-read"),
            json!({ "connection": "conn-1", "id": "g-2" })
        )
    );

    let answer = Answer {
        from: "ravi@acme.com".into(),
        to: "meera@acme.com".into(),
        subject: "Re: Lunch".into(),
        text: "Yes".into(),
        thread: "t-2".into(),
        in_reply_to: "<a@b>".into(),
        references: "<r@b> <a@b>".into(),
    };
    let (sent, asked) = tokio::join!(
        via.reply(ORG, &gmail, &answer),
        reply(&w, ORG, Ok(json!({ "id": "g-3" })))
    );
    assert_eq!(sent.unwrap(), "g-3");
    assert_eq!(asked["kind"], "mailbox.warmup-reply");
    let args: &Value = &asked["args"];
    assert_eq!(
        (
            args["threadId"].clone(),
            args["inReplyTo"].clone(),
            args["references"].clone()
        ),
        (json!("t-2"), json!("<a@b>"), json!("<r@b> <a@b>"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_refusal_says_whether_the_sign_in_is_over() {
    let (w, _, _) = world().await;
    let via = Via {
        records: w.h.records.clone(),
    };
    let gmail = mailbox(Kind::Gmail);
    let (got, _) = tokio::join!(
        via.read(ORG, &gmail, "x"),
        reply(&w, ORG, Err("Please sign in again."))
    );
    let refused = got.unwrap_err();
    assert!(refused.sign_in, "{}", refused.message);
    let (got, _) = tokio::join!(
        via.rescue(ORG, &gmail, "x", "L"),
        reply(&w, ORG, Err("Daily limit reached."))
    );
    let refused = got.unwrap_err();
    assert!(!refused.sign_in);
    assert!(refused.message.contains("Daily limit"));
    w.h.drop().await;
}
