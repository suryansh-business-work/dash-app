//! What Communications asks of Slack, from its event to the answer, against MongoDB and a local stand-in for Slack.

use crate::inbound_tests::{harness, sent};
use crate::mock_tests::{Replies, Seen, answer, mock_live, ok};
use crate::routes_tests::add;
use mongodb::bson::DateTime;
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ANSWERS: &str = "integrations.provider-answers.created";
const TOKEN: &str = "xoxb-secret";

struct Desk {
    h: Harness,
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Replies,
}

pub fn please(id: &str, org: &str, kind: &str, args: &Value) -> Envelope {
    let values = json!({ "status": "queued", "kind": kind, "args": args, "secret": true });
    let data = json!({ "id": id, "title": kind, "changed": [], "values": values });
    Envelope::new(
        super::asks::REQUESTS,
        "communications",
        org,
        "asha@example.com",
        0,
        data,
    )
}

/// The answer to a request, as soon as it is there.
pub async fn answered(h: &Harness, org: &str, id: &str) -> Value {
    answer_to(
        h,
        ANSWERS,
        org,
        &format!("communications.provider-requests:{id}"),
    )
    .await
}

/// The answer (an event of kind `answers`) to what the request `source` names, as soon as it is there.
pub async fn answer_to(h: &Harness, answers: &str, org: &str, source: &str) -> Value {
    let source = json!(source);
    for _ in 0..600 {
        let all = sent(h, answers).await;
        if let Some(a) = all
            .iter()
            .find(|a| a["orgId"] == org && a["data"]["source"] == source)
        {
            return a["data"]["values"].clone();
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no answer to {source}");
}

impl Desk {
    async fn new(replies: Vec<(&'static str, Value)>) -> Self {
        let replies = replies.into_iter().map(|(p, v)| (p, ok(v))).collect();
        let (ctx, seen, replies) = mock_live(replies).await;
        let h = harness(ctx).await;
        add(&h, "slack", "Team", json!({ "bot_token": TOKEN })).await;
        Self { h, seen, replies }
    }

    async fn answered(&self, org: &str, id: &str) -> Value {
        answered(&self.h, org, id).await
    }

    async fn ask(&self, id: &str, kind: &str, args: Value) -> Value {
        self.h.send(please(id, "demo", kind, &args)).await;
        self.answered("demo", id).await
    }

    fn calls(&self, path: &str) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|s| s.path == format!("/api/{path}"))
            .map(|s| s.body.clone())
            .collect()
    }
}

fn channel(more: Value) -> Value {
    let mut c =
        json!({ "id": "C01", "name": "ops", "num_members": 3, "topic": { "value": "Today" } });
    c.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    json!({ "ok": true, "channel": c })
}

#[tokio::test]
async fn asks_slack_once_and_only_for_communications() {
    let d = Desk::new(vec![("/api/conversations.create", channel(json!({})))]).await;
    let args = json!({ "name": "Ops" });
    let made = d.ask("r1", "slack.create", args.clone()).await;
    assert_eq!(
        (&made["status"], &made["secret"]),
        (&json!("completed"), &json!(true)),
        "{made}"
    );
    assert_eq!(made["data"]["channel"]["joined"], true);
    // The same event again, the same record again, another portal, one that is not waiting: nothing.
    let again = please("r1", "demo", "slack.create", &args);
    d.h.send(again.clone()).await;
    d.h.send(please("r1", "demo", "slack.create", &args)).await;
    let mut other = please("r2", "demo", "slack.create", &args);
    other.source = "marketing".into();
    d.h.send(other).await;
    let mut done = please("r3", "demo", "slack.create", &args);
    done.data["values"]["status"] = json!("completed");
    d.h.send(done).await;
    // One that waited too long, and one nobody knows.
    let mut old = please("r4", "demo", "slack.create", &args);
    let hour = DateTime::from_millis(DateTime::now().timestamp_millis() - 3_600_000);
    old.occurred_at = hour.try_to_rfc3339_string().unwrap();
    d.h.send(old).await;
    let late = d.answered("demo", "r4").await;
    assert_eq!(late["status"], "failed");
    assert!(late["error"].as_str().unwrap().contains("too long"));
    for kind in ["slack.dance", "dance"] {
        assert_eq!(d.ask(kind, kind, json!({})).await["status"], "failed");
    }
    assert_eq!(d.calls("conversations.create").len(), 1);
    assert_eq!(sent(&d.h, ANSWERS).await.len(), 4);
    let all = format!("{:?}", sent(&d.h, ANSWERS).await);
    assert!(!all.contains(TOKEN), "the key stays here");
    d.h.drop().await;
}

#[tokio::test]
async fn another_organization_uses_its_own_workspace_or_none() {
    let d = Desk::new(vec![(
        "/api/auth.test",
        json!({ "ok": true, "team": "Acme" }),
    )])
    .await;
    d.h.send(please("r1", "other", "slack.workspace", &json!({})))
        .await;
    let none = d.answered("other", "r1").await;
    assert_eq!(none["status"], "failed");
    assert!(
        none["error"].as_str().unwrap().contains("No default"),
        "{none}"
    );
    let before = d.seen.lock().unwrap().len();
    // The same record id in another organization is another request.
    let mine = d.ask("r1", "slack.workspace", json!({})).await;
    assert!(d.seen.lock().unwrap().len() > before, "{mine}");
    d.h.drop().await;
}

#[tokio::test]
async fn manages_channels() {
    let d = Desk::new(vec![
        ("/api/conversations.create", channel(json!({}))),
        (
            "/api/conversations.setTopic",
            json!({ "ok": false, "error": "restricted_action" }),
        ),
        (
            "/api/conversations.join",
            channel(json!({ "is_member": true })),
        ),
        (
            "/api/conversations.rename",
            channel(json!({ "name": "new" })),
        ),
        (
            "/api/conversations.info",
            channel(json!({ "topic": { "value": "Next" } })),
        ),
        ("/api/conversations.archive", json!({ "ok": true })),
        (
            "/api/users.lookupByEmail",
            json!({ "ok": true, "user": { "id": "U1" } }),
        ),
        (
            "/api/conversations.invite",
            json!({ "ok": false, "error": "already_in_channel" }),
        ),
    ])
    .await;
    // The channel is made even when its topic is refused, and the person hears that.
    let args = json!({ "name": "#Ops", "topic": "Today", "private": true });
    let v = d.ask("a", "slack.create", args).await;
    assert_eq!(v["data"]["channel"]["id"], "C01", "{v}");
    assert!(v["data"]["note"].as_str().unwrap().contains("settings"));
    assert_eq!(
        d.calls("conversations.create"),
        ["name=ops&is_private=true"]
    );
    answer(
        &d.replies,
        "/api/conversations.setTopic",
        ok(json!({ "ok": true })),
    );
    let v = d
        .ask(
            "b",
            "slack.create",
            json!({ "name": "ops", "topic": "Today" }),
        )
        .await;
    assert_eq!(
        (&v["data"]["channel"]["topic"], &v["data"]["note"]),
        (&json!("Today"), &Value::Null)
    );

    let v = d.ask("c", "slack.join", json!({ "channel": "C01" })).await;
    assert_eq!(v["data"]["channel"]["joined"], true);
    let v = d
        .ask(
            "d",
            "slack.rename",
            json!({ "channel": "C01", "name": "New" }),
        )
        .await;
    assert_eq!(v["data"]["channel"]["name"], "new");
    let v = d
        .ask("e", "slack.topic", json!({ "channel": "C01", "topic": "" }))
        .await;
    assert_eq!(v["data"]["channel"]["topic"], "Next", "as Slack has it now");
    let v = d
        .ask("f", "slack.archive", json!({ "channel": "C01" }))
        .await;
    assert_eq!(v["data"]["archived"], true);

    // Everyone is found first; who is in already is no failure.
    let v = d
        .ask(
            "g",
            "slack.invite",
            json!({ "channel": "C01", "emails": ["Asha@x.example", "asha@x.example", " "] }),
        )
        .await;
    assert_eq!(v["data"]["invited"], 1, "{v}");
    assert_eq!(d.calls("conversations.invite"), ["channel=C01&users=U1"]);
    for (error, word) in [
        ("users_not_found", "Nobody"),
        ("missing_scope", "users:read.email"),
    ] {
        let refusal = json!({ "ok": false, "error": error, "needed": "users:read.email" });
        answer(&d.replies, "/api/users.lookupByEmail", ok(refusal));
        let args = json!({ "channel": "C01", "emails": ["no@x.example"] });
        let v = d.ask(error, "slack.invite", args).await;
        assert!(v["error"].as_str().unwrap().contains(word), "{v}");
    }
    let v = d
        .ask(
            "h",
            "slack.invite",
            json!({ "channel": "C01", "emails": [] }),
        )
        .await;
    assert_eq!(v["status"], "failed");
    assert_eq!(d.calls("conversations.invite").len(), 1);
    d.h.drop().await;
}

#[tokio::test]
async fn reads_what_was_said_by_name() {
    let said = json!({ "ok": true, "response_metadata": { "next_cursor": "n2" }, "messages": [
        { "ts": "3.1", "user": "U1", "text": "Hi <@U1>, <https://x.example|Open>", "reply_count": 2, "edited": {}, "files": [{ "name": "a.pdf" }] },
        { "ts": "2.1", "bot_id": "B1", "username": "Alerts", "text": "Paid" },
        { "ts": "1.1", "bot_id": "B2", "bot_profile": { "name": "Other" }, "text": "x" },
        { "ts": "0.2", "subtype": "channel_join", "user": "U1", "text": "<@U1> has joined" },
        { "ts": "0.1", "text": "?" }] });
    let d = Desk::new(vec![
        ("/api/conversations.info", channel(json!({}))),
        (
            "/api/auth.test",
            json!({ "ok": true, "user_id": "UB", "bot_id": "B1" }),
        ),
        ("/api/conversations.history", said.clone()),
        ("/api/conversations.replies", said),
        (
            "/api/users.info",
            json!({ "ok": true, "user": { "profile": { "display_name": "" }, "real_name": "Asha" } }),
        ),
    ])
    .await;
    let v = d
        .ask(
            "a",
            "slack.history",
            json!({ "channel": "C01", "before": "n1" }),
        )
        .await;
    let items = &v["data"]["items"];
    assert_eq!(
        items[0],
        json!({ "ts": "3.1", "who": "Asha", "app": false, "ours": false, "text": "Hi @Asha, Open (https://x.example)",
            "replies": 2, "edited": true, "files": ["a.pdf"], "event": false }),
        "{v}"
    );
    assert_eq!(
        (&items[1]["who"], &items[1]["ours"]),
        (&json!("Alerts"), &json!(true))
    );
    assert_eq!(
        (&items[2]["who"], &items[2]["ours"]),
        (&json!("Other"), &json!(false))
    );
    assert_eq!(
        (&items[3]["event"], &items[4]["who"]),
        (&json!(true), &json!("App"))
    );
    assert_eq!(v["data"]["next"], "n2");
    assert_eq!(
        d.calls("conversations.history"),
        ["channel=C01&limit=50&cursor=n1"]
    );
    assert_eq!(d.calls("users.info").len(), 1, "each person once");

    // A thread; without the permission to see names the ids stay.
    answer(
        &d.replies,
        "/api/users.info",
        ok(json!({ "ok": false, "error": "missing_scope", "needed": "users:read" })),
    );
    let v = d
        .ask(
            "b",
            "slack.history",
            json!({ "channel": "C01", "thread": "3.1" }),
        )
        .await;
    assert_eq!(v["data"]["items"][0]["who"], "U1");
    assert!(d.calls("conversations.replies")[0].ends_with("&ts=3.1"));

    // A private channel only for those who may, a conversation between people for nobody.
    for (id, kind, private, status) in [
        ("c", "is_private", false, "failed"),
        ("d", "is_private", true, "completed"),
        ("e", "is_im", true, "failed"),
        ("f", "is_mpim", true, "failed"),
    ] {
        answer(
            &d.replies,
            "/api/conversations.info",
            ok(channel(json!({ kind: true }))),
        );
        let args = json!({ "channel": "C01", "private": private });
        let v = d.ask(id, "slack.history", args).await;
        assert_eq!(v["status"], status, "{kind} {private}");
    }
    assert_eq!(d.calls("conversations.history").len(), 2);
    d.h.drop().await;
}

#[tokio::test]
async fn changes_and_takes_back_what_the_bot_said() {
    let d = Desk::new(vec![
        ("/api/chat.update", json!({ "ok": true })),
        ("/api/chat.delete", json!({ "ok": true })),
    ])
    .await;
    let at = |text: &str| json!({ "channel": "C01", "ts": "3.1", "text": text });
    let v = d.ask("a", "slack.edit", at(" Corrected ")).await;
    assert_eq!(v["data"], json!({ "ts": "3.1", "text": "Corrected" }));
    assert!(
        d.calls("chat.update")[0].ends_with("&blocks=%5B%5D"),
        "not the old layout"
    );
    assert_eq!(d.ask("b", "slack.edit", at("")).await["status"], "failed");
    assert_eq!(
        d.ask("c", "slack.delete", at("")).await["status"],
        "completed"
    );
    answer(
        &d.replies,
        "/api/chat.delete",
        ok(json!({ "ok": false, "error": "cant_delete_message" })),
    );
    let v = d.ask("d", "slack.delete", at("")).await;
    assert!(v["error"].as_str().unwrap().contains("only its own"), "{v}");
    assert_eq!(d.calls("chat.update").len(), 1);
    d.h.drop().await;
}

#[tokio::test]
async fn tells_how_the_connections_of_the_channels_stand() {
    let d = Desk::new(vec![]).await;
    let v = d.ask("s1", "connections.status", json!({})).await;
    let items = v["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 5, "{v}");
    let of = |slot: &str| items.iter().find(|i| i["slot"] == slot).unwrap();
    assert_eq!(of("email")["state"], "none");
    assert_eq!(of("chat")["connection"], "Team");
    assert_eq!(of("email")["choices"], json!([]));
    let one = &of("chat")["choices"][0];
    assert_eq!(
        (&one["name"], &one["isDefault"]),
        (&json!("Team"), &json!(true))
    );
    assert!(one["id"].is_string());
    assert!(!v.to_string().contains(TOKEN));
    d.h.drop().await;
}
