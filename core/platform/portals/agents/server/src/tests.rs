//! The bots end to end against MongoDB (`TEST_MONGODB_URI`): messages come in as Integrations tells them, the engine
//! answers beside the queue, and people steer the chats over the API.

use crate::Agents;
use crate::engine;
use crate::flow::Graph;
use crate::store;
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

mod drafts;
mod report;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";
const NUMBER: &str = "+919800000000";
const ASHA: &str = "+919876543210";
const CHAT: &str = "919800000000-919876543210";
const DAY: i64 = 24 * store::HOUR_MS;

struct World {
    h: Harness,
    owner: String,
    member: String,
    /// The owner of another organization.
    stranger: String,
}

async fn empty_world() -> World {
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Agents))).await;
    h.send(org_event(ORG, 1, "Acme Foods")).await;
    h.send(org_event("other", 1, "Other")).await;
    for (org, email, role) in [
        (ORG, "olga@acme.com", "owner"),
        (ORG, "max@acme.com", "member"),
        ("other", "sam@other.com", "owner"),
    ] {
        h.send(member_event(org, email, role, &["agents"], 1)).await;
    }
    World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
        stranger: sso("sam@other.com", false),
    }
}

async fn world() -> World {
    let w = empty_world().await;
    w.number("created", "c1", json!(NUMBER), true).await;
    w
}

fn graph(nodes: &[(&str, &str, Value)], edges: &[(&str, &str, &str)]) -> Value {
    let mut all = vec![json!({ "id": "start", "kind": "trigger", "x": 0, "y": 0, "config": {} })];
    all.extend(nodes.iter().map(
        |(id, kind, config)| json!({ "id": id, "kind": kind, "x": 0, "y": 0, "config": config }),
    ));
    let edges: Vec<Value> = edges
        .iter()
        .map(|(from, exit, to)| json!({ "from": from, "exit": exit, "to": to }))
        .collect();
    json!({ "nodes": all, "edges": edges })
}

/// A bot that says one thing.
fn says(text: &str) -> Value {
    graph(
        &[("hi", "message", json!({ "text": text }))],
        &[("start", "next", "hi")],
    )
}

/// A bot that asks the name and greets.
fn asks() -> Value {
    graph(
        &[
            (
                "ask",
                "question",
                json!({ "text": "Your name?", "answer": "text", "saveAs": "name", "timeoutHours": 2 }),
            ),
            ("hi", "message", json!({ "text": "Hi {{ name }}" })),
            ("late", "message", json!({ "text": "Still there?" })),
        ],
        &[
            ("start", "next", "ask"),
            ("ask", "next", "hi"),
            ("ask", "timeout", "late"),
        ],
    )
}

impl World {
    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call(&self.member, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    }

    /// A change by the owner that must work.
    async fn put(&self, method: Method, path: &str, body: Value) -> Value {
        let (s, v) = self.call(&self.owner, method, path, Some(body)).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    async fn number(&self, what: &str, connection: &str, number: Value, active: bool) {
        let values = json!({ "channel": "whatsapp", "number": number, "label": "Shop", "connection": connection,
            "provider": "meta", "active": active });
        self.tell(
            &format!("integrations.numbers.{what}"),
            json!({ "id": connection, "values": values }),
        )
        .await;
    }

    async fn tell(&self, kind: &str, data: Value) {
        self.h
            .send(Envelope::new(kind, "integrations", ORG, "", 0, data))
            .await;
    }

    /// A message from Asha (or `more.from`) on the number; waits until the bots are done with it.
    async fn says_with(&self, id: &str, text: &str, more: Value) {
        let mut values = json!({ "channel": "whatsapp", "connection": "c1", "number": NUMBER, "from": ASHA, "name": "Asha",
            "messageId": id, "kind": "text", "text": text, "replyId": null, "mediaUrl": null, "mediaType": null,
            "at": store::iso(store::now_ms()) });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        self.tell(
            "integrations.inbound-messages.created",
            json!({ "id": id, "title": "Asha", "values": values }),
        )
        .await;
    }

    async fn says(&self, id: &str, text: &str) {
        self.says_with(id, text, json!({})).await;
        self.settle().await;
    }

    /// Waits until no chat has anything to do.
    async fn settle(&self) {
        for _ in 0..400 {
            let busy = store::chats(&self.h.records)
                .count_documents(doc! { "lockUntil": { "$gt": store::now_ms() } })
                .await
                .unwrap();
            if busy == 0
                && engine::unfinished(&self.h.records)
                    .await
                    .unwrap()
                    .is_empty()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the bots never came to rest");
    }

    async fn sweep(&self) {
        engine::sweep(&self.h.records).await.unwrap();
        self.settle().await;
    }

    /// A bot of the owner, live on the number unless `values` say otherwise; its id.
    async fn bot(&self, name: &str, values: Value, graph: Value) -> String {
        let mut all = json!({ "name": name, "numbers": [NUMBER] });
        for (k, v) in values.as_object().unwrap() {
            all[k] = v.clone();
        }
        let bot = self
            .put(
                Method::POST,
                "/bots",
                json!({ "values": all, "graph": graph }),
            )
            .await;
        let id = bot["id"].as_str().unwrap().to_owned();
        self.put(
            Method::POST,
            &format!("/bots/{id}/status"),
            json!({ "status": "live" }),
        )
        .await;
        id
    }

    /// The values of every event of one kind, in the order they go out.
    async fn events(&self, kind: &str) -> Vec<Value> {
        let rows: Vec<Document> = self
            .h
            .records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": kind })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        rows.iter()
            .map(|d| {
                serde_json::from_str::<Value>(d.get_str("body").unwrap()).unwrap()["data"]["values"]
                    .clone()
            })
            .collect()
    }

    /// What went out to people, in order.
    async fn sent(&self) -> Vec<String> {
        self.events("agents.messages.created")
            .await
            .iter()
            .map(|v| v["body"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    async fn log(&self) -> Vec<(String, String)> {
        let mut rows: Vec<(String, String)> = self.get("/log").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["type"].as_str().unwrap().into(),
                    r["note"].as_str().unwrap().into(),
                )
            })
            .collect();
        rows.reverse();
        rows
    }

    /// Moves the times of every chat and run back, as if `ms` had gone by.
    async fn later(&self, ms: i64) {
        let db = &self.h.records.db;
        for (coll, field) in [
            (store::CHATS, "lastIn"),
            (store::CHATS, "quietUntil"),
            (store::RUNS, "dueAt"),
        ] {
            db.collection::<Document>(coll)
                .update_many(
                    doc! { field: { "$gt": 0, "$lt": store::FOREVER } },
                    doc! { "$inc": { field: -ms } },
                )
                .await
                .unwrap();
        }
    }

    async fn runs(&self, status: &str) -> Vec<Value> {
        self.get(&format!("/runs?status={status}")).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }
}

#[tokio::test]
async fn a_message_runs_the_bot_to_its_next_question_and_an_answer_goes_on() {
    let w = world().await;
    let steps = graph(
        &[
            (
                "menu",
                "buttons",
                json!({ "text": "Hello {{ contact.name }} from {{ business }}", "options": "Prices\nOpening hours" }),
            ),
            (
                "list",
                "list",
                json!({ "text": "Which?", "options": "Tea | Assam\nCoffee", "button": "See all", "saveAs": "drink" }),
            ),
            (
                "pic",
                "media",
                json!({ "mediaType": "image", "url": "https://files.test/{{ drink }}.png", "caption": "{{ drink }}" }),
            ),
            (
                "tag",
                "tag",
                json!({ "tag": "likes {{ drink }}", "action": "add" }),
            ),
        ],
        &[
            ("start", "next", "menu"),
            ("menu", "option:0", "list"),
            ("list", "option:0", "pic"),
            ("pic", "next", "tag"),
        ],
    );
    let bot = w.bot("Menu", json!({ "keywords": ["hi"] }), steps).await;
    w.says("m1", "Hi there!").await;
    // The provider told it twice.
    w.says("m1", "Hi there!").await;
    let out = w.events("agents.messages.created").await;
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0]["body"], "Hello Asha from Acme Foods");
    assert_eq!(out[0]["recipient"], ASHA);
    assert_eq!(out[0]["connection"], "c1");
    assert_eq!(
        out[0]["buttons"],
        json!([{ "id": "menu:0", "title": "Prices" }, { "id": "menu:1", "title": "Opening hours" }])
    );
    assert_eq!(w.runs("waiting-reply").await.len(), 1);

    w.says_with(
        "m2",
        "Prices",
        json!({ "kind": "button", "replyId": "menu:0" }),
    )
    .await;
    w.settle().await;
    // A provider without lists shows numbers.
    w.says("m3", "1").await;
    let out = w.events("agents.messages.created").await;
    assert_eq!(
        out[1]["list"],
        json!({ "button": "See all", "rows": [
            { "id": "list:0", "title": "Tea", "description": "Assam" }, { "id": "list:1", "title": "Coffee", "description": "" }] })
    );
    assert_eq!(out[2]["mediaUrl"], "https://files.test/Tea.png");
    assert_eq!(out[2]["mediaType"], "image");

    let runs = w.get(&format!("/runs?bot={bot}&q=asha")).await;
    assert_eq!(runs["total"], 1);
    assert_eq!(runs["counts"]["completed"], 1);
    let id = runs["items"][0]["id"].as_str().unwrap();
    let run = w.get(&format!("/runs/{id}")).await;
    assert_eq!(run["run"]["status"], "completed");
    assert_eq!(run["answers"], json!([{ "name": "drink", "value": "Tea" }]));
    let by: Vec<&str> = run["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["by"].as_str().unwrap())
        .collect();
    assert_eq!(by, ["contact", "bot", "contact", "bot", "contact", "bot"]);
    let chat = w.get(&format!("/chats/{CHAT}")).await;
    assert_eq!(chat["contact"]["tags"], json!(["likes Tea"]));
    assert_eq!(chat["contact"]["name"], "Asha");
    assert_eq!(chat["lines"][0]["seq"], 1);
    assert_eq!(chat["lines"][1]["status"], "queued");
    assert_eq!(chat["more"], false);
    let bots = w.get("/bots").await;
    assert_eq!(bots["items"][0]["stats"]["runs"], 1);
    assert_eq!(bots["items"][0]["issues"], 0);
    let log = w.log().await;
    assert_eq!(log[0], ("started".into(), "Hi there!".into()));
    assert_eq!(log[1].0, "completed");
    w.h.drop().await;
}

#[tokio::test]
async fn words_then_the_default_bot_then_a_bot_without_words() {
    let w = world().await;
    w.says("m0", "anyone?").await;
    assert_eq!(
        w.log().await[0],
        (
            "ignored".into(),
            "No live bot answers on this number.".into()
        )
    );
    let order = w
        .bot(
            "Order",
            json!({ "keywords": ["order", "order status"] }),
            says("order"),
        )
        .await;
    w.bot(
        "Exact",
        json!({ "keywords": ["status"], "match": "exact" }),
        says("exact"),
    )
    .await;
    w.says("m1", "what?").await;
    w.says("m2", "My ORDER status, please").await;
    w.says("m3", "status").await;
    w.bot("Rest", json!({}), says("rest")).await;
    w.says("m4", "what?").await;
    let n = w.get("/numbers").await["items"][0].clone();
    assert_eq!(n["bots"].as_array().unwrap().len(), 3);
    assert_eq!(n["chats"], 1);
    let all: Vec<Value> = n["bots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["id"].clone())
        .collect();
    w.put(
        Method::PUT,
        &format!("/numbers/{}", n["id"].as_str().unwrap()),
        json!({ "bots": all, "defaultBot": order }),
    )
    .await;
    w.says("m5", "what?").await;
    assert_eq!(w.sent().await, ["order", "exact", "rest", "order"]);
    assert_eq!(w.log().await[1].1, "No bot takes this message.");
    w.h.drop().await;
}

#[tokio::test]
async fn test_mode_answers_only_its_contacts() {
    let w = world().await;
    w.bot(
        "Try",
        json!({ "testMode": true, "testContacts": ["+91 90000 00001"] }),
        says("test"),
    )
    .await;
    w.says("m1", "hi").await;
    assert!(w.sent().await.is_empty());
    assert!(w.log().await[0].1.contains("test mode"));
    w.says_with("m2", "hi", json!({ "from": "+919000000001", "name": null }))
        .await;
    w.settle().await;
    assert_eq!(w.sent().await, ["test"]);
    assert_eq!(w.runs("completed").await[0]["test"], true);
    w.h.drop().await;
}

#[tokio::test]
async fn an_interrupting_bot_starts_while_another_waits_and_a_press_still_answers() {
    let w = world().await;
    w.bot("Name", json!({}), asks()).await;
    w.bot(
        "Help",
        json!({ "keywords": ["help"], "interrupts": true }),
        says("help"),
    )
    .await;
    w.says("m1", "hello").await;
    w.says("m2", "help").await;
    assert_eq!(w.sent().await, ["Your name?", "help"]);
    assert_eq!(
        w.runs("cancelled").await[0]["result"],
        "Another bot started"
    );
    w.says("m3", "hello").await;
    w.says_with("m4", "help", json!({ "replyId": "x:0" })).await;
    w.settle().await;
    assert_eq!(w.sent().await[3], "Hi help");
    w.h.drop().await;
}

#[tokio::test]
async fn stop_ends_everything_and_start_opens_it_again() {
    let w = world().await;
    let bot = w.bot("Name", json!({}), asks()).await;
    w.number("created", "c2", json!("+919800000002"), true)
        .await;
    w.says("m1", "hello").await;
    // Another chat of the same person.
    w.says_with(
        "m2",
        "STOP.",
        json!({ "number": "+919800000002", "connection": "c2" }),
    )
    .await;
    w.settle().await;
    assert_eq!(
        w.runs("cancelled").await[0]["result"],
        "The person opted out"
    );
    w.says("m3", "hello").await;
    let sent = w.sent().await;
    assert_eq!(sent.len(), 2);
    assert!(sent[1].starts_with("You will get no more messages"));
    let (_, contacts) = w
        .call(&w.member, Method::GET, "/m/contacts?f.optedOut=true", None)
        .await;
    assert_eq!(contacts["total"], 1);
    assert!(contacts["items"][0]["values"]["optedOutAt"].is_string());
    // Nobody starts a bot for them.
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/bots/{bot}/start"),
            Some(json!({ "phone": ASHA, "number": NUMBER })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "This person opted out of messages.");
    // A person may answer: they wrote again after the opt-out.
    assert_eq!(w.get(&format!("/chats/{CHAT}")).await["refused"], "");
    w.later(2 * store::HOUR_MS).await;
    let refused = w.get(&format!("/chats/{CHAT}")).await["refused"].clone();
    assert!(refused.as_str().unwrap().contains("opted out"));
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/chats/{CHAT}/reply"),
            Some(json!({ "text": "Hi" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    w.says("m4", "start").await;
    w.says("m5", "hello").await;
    let sent = w.sent().await;
    assert_eq!(sent[2], "You will get our messages again.");
    assert_eq!(sent[3], "Your name?");
    let kinds: Vec<String> = w.log().await.into_iter().map(|l| l.0).collect();
    assert!(
        ["opted-out", "ignored", "opted-in"]
            .iter()
            .all(|k| kinds.iter().any(|x| x == k))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_takes_a_chat_and_gives_it_back() {
    let w = world().await;
    w.bot("Name", json!({ "takeoverHours": 2 }), asks()).await;
    w.says("m1", "hello").await;
    let chat = w
        .call(
            &w.member,
            Method::POST,
            &format!("/chats/{CHAT}/reply"),
            Some(json!({ "text": "Max here" })),
        )
        .await
        .1;
    assert_eq!(chat["chat"]["quiet"], true);
    assert_eq!(chat["chat"]["quietBy"], "max@acme.com");
    assert_eq!(chat["runs"], json!([]));
    assert_eq!(chat["quietHours"], 2.0);
    let out = w.events("agents.messages.created").await;
    assert_eq!(out[1]["origin"], "person");
    assert_eq!(out[1]["person"], "max@acme.com");
    w.says("m2", "thanks").await;
    assert_eq!(w.sent().await.len(), 2);
    let list = w.get("/chats?view=waiting&q=asha").await;
    assert_eq!(list["total"], 1);
    assert_eq!(
        list["counts"],
        json!({ "all": 1, "waiting": 1, "quiet": 1, "bot": 0 })
    );
    assert_eq!(list["items"][0]["lastText"], "thanks");
    // The quiet time of the bot's own setting ends by itself.
    w.later(3 * store::HOUR_MS).await;
    w.says("m3", "hello").await;
    assert_eq!(w.sent().await[2], "Your name?");

    let path = |what: &str| format!("/chats/{CHAT}/{what}");
    let paused = w
        .put(Method::POST, &path("pause"), json!({ "hours": 0 }))
        .await;
    assert_eq!(paused["chat"]["quiet"], true);
    assert_eq!(paused["chat"]["quietUntil"], Value::Null);
    assert_eq!(paused["chat"]["quietWhy"], "paused");
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &path("pause"),
            Some(json!({ "hours": 400 })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.put(Method::POST, &path("pause"), json!({})).await;
    let back = w.put(Method::POST, &path("release"), json!({})).await;
    assert_eq!(back["chat"]["quiet"], false);
    // Nothing to give back the second time.
    w.put(Method::POST, &path("release"), json!({})).await;
    w.says("m4", "hello").await;
    assert_eq!(w.sent().await.len(), 4);
    w.h.drop().await;
}

#[tokio::test]
async fn a_bot_hands_the_chat_over_with_what_it_learned() {
    let w = world().await;
    let steps = graph(
        &[
            (
                "ask",
                "question",
                json!({ "text": "Order number?", "answer": "number", "saveAs": "order", "retries": 1 }),
            ),
            (
                "person",
                "handover",
                json!({ "text": "One moment.", "note": "Order {{ order }}", "hours": 0 }),
            ),
        ],
        &[("start", "next", "ask"), ("ask", "next", "person")],
    );
    w.bot("Orders", json!({}), steps).await;
    w.says("m1", "hello").await;
    w.says("m2", "what number?").await;
    w.says("m3", "1,204").await;
    assert_eq!(
        w.sent().await,
        [
            "Order number?",
            "Please answer with a number.",
            "One moment."
        ]
    );
    let (_, page) = w.call(&w.member, Method::GET, "/m/handovers", None).await;
    let v = &page["items"][0]["values"];
    assert_eq!(
        (&v["note"], &v["answers"], &v["status"]),
        (
            &json!("Order 1204"),
            &json!("order: 1204"),
            &json!("waiting")
        )
    );
    assert_eq!(w.events("agents.handovers.created").await.len(), 1);
    w.call(
        &w.member,
        Method::POST,
        &format!("/chats/{CHAT}/reply"),
        Some(json!({ "text": "On it" })),
    )
    .await;
    let status = async || {
        let (_, p) = w.call(&w.member, Method::GET, "/m/handovers", None).await;
        (
            p["items"][0]["values"]["status"].clone(),
            p["items"][0]["values"]["takenBy"].clone(),
        )
    };
    assert_eq!(status().await, (json!("taken"), json!("max@acme.com")));
    w.put(Method::POST, &format!("/chats/{CHAT}/release"), json!({}))
        .await;
    assert_eq!(status().await, (json!("done"), json!("max@acme.com")));
    w.h.drop().await;
}

#[tokio::test]
async fn who_waits_for_a_person_stands_in_a_queue_and_rings() {
    let w = world().await;
    let gives = graph(
        &[(
            "person",
            "handover",
            json!({ "text": "", "note": "Wants a refund", "hours": 1 }),
        )],
        &[("start", "next", "person")],
    );
    let menu = graph(
        &[(
            "menu",
            "buttons",
            json!({ "text": "Which?", "options": "Tea\nCoffee", "retries": 0 }),
        )],
        &[("start", "next", "menu")],
    );
    let late = graph(
        &[(
            "pic",
            "media",
            json!({ "mediaType": "image", "url": "{{ message }}" }),
        )],
        &[("start", "next", "pic")],
    );
    w.bot("Gives", json!({ "keywords": ["refund"] }), gives)
        .await;
    w.bot("Menu", json!({ "keywords": ["menu"] }), menu).await;
    w.bot("Late", json!({ "keywords": ["picture"] }), late)
        .await;
    let mut live = w.h.records.live().subscribe();
    let mut rings = async || loop {
        let said = tokio::time::timeout(Duration::from_secs(5), live.recv())
            .await
            .unwrap()
            .unwrap();
        if said.data["chat"] == CHAT {
            break said.data["rings"].clone();
        }
    };
    let queue = async || {
        let v = w.get("/waiting-chats").await;
        let c = &v["items"][0];
        (
            v["total"].clone(),
            v["new"].clone(),
            c["why"].clone(),
            c["note"].clone(),
        )
    };

    // The bot cannot go on: a fault, or answers it does not understand.
    w.says("m1", "picture").await;
    assert_eq!(rings().await, true);
    assert_eq!(
        queue().await,
        (json!(1), json!(1), json!("failed"), json!("picture"))
    );
    // The next bot goes on, so nobody waits.
    w.says("m2", "menu").await;
    assert_eq!(rings().await, false);
    assert_eq!(queue().await.0, 0);
    w.says("m3", "something else").await;
    assert_eq!(queue().await.2, "lost");
    assert_eq!(rings().await, true);

    // It gives the chat away. The bell counts what this person has not seen.
    w.says("m4", "refund").await;
    assert_eq!(rings().await, true);
    let v = w.get("/waiting-chats").await;
    assert_eq!(
        (&v["items"][0]["why"], &v["items"][0]["note"]),
        (&json!("handover"), &json!("Wants a refund"))
    );
    let see = async |at: Value| {
        w.call(
            &w.member,
            Method::PUT,
            "/waiting-chats",
            Some(json!({ "seenAt": at })),
        )
        .await
    };
    let (s, v) = see(v["items"][0]["since"].clone()).await;
    assert_eq!(
        (s, &v["new"], &v["items"][0]["new"]),
        (StatusCode::OK, &json!(0), &json!(false))
    );
    assert_eq!(see(json!("soon")).await.0, StatusCode::BAD_REQUEST);
    let theirs = w
        .call(&w.owner, Method::GET, "/waiting-chats", None)
        .await
        .1;
    assert_eq!(theirs["new"], 1, "each person has their own");
    assert_eq!(
        w.call(&w.stranger, Method::GET, "/waiting-chats", None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // One more message keeps the place; who waits longest is first.
    w.says("m5", "hello?").await;
    assert_eq!(rings().await, false);
    let other = json!({ "from": "+919811111111" });
    w.says_with("m6", "refund", other).await;
    w.settle().await;
    let list = w.get("/chats?view=waiting").await;
    assert_eq!(
        (&list["items"][0]["id"], &list["items"][0]["waitingWhy"]),
        (&json!(CHAT), &json!("message"))
    );
    assert_eq!(list["total"], 2);

    let reply = json!({ "text": "Max here" });
    w.call(
        &w.member,
        Method::POST,
        &format!("/chats/{CHAT}/reply"),
        Some(reply),
    )
    .await;
    let v = w.get("/waiting-chats").await;
    assert_eq!(
        (&v["total"], &v["items"][0]["phone"]),
        (&json!(1), &json!("+919811111111"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_delay_waits_for_its_time_and_for_the_person_who_has_the_chat() {
    let w = world().await;
    let steps = graph(
        &[
            ("wait", "delay", json!({ "amount": 30, "unit": "minutes" })),
            ("hi", "message", json!({ "text": "Later" })),
        ],
        &[("start", "next", "wait"), ("wait", "next", "hi")],
    );
    w.bot("Later", json!({ "keywords": ["go"] }), steps).await;
    w.says("m1", "go").await;
    w.sweep().await;
    assert!(w.sent().await.is_empty());
    assert_eq!(w.runs("active").await.len(), 1);
    w.put(
        Method::POST,
        &format!("/chats/{CHAT}/pause"),
        json!({ "hours": 5 }),
    )
    .await;
    w.later(store::HOUR_MS).await;
    w.sweep().await;
    assert!(w.sent().await.is_empty(), "held while a person has it");
    w.put(Method::POST, &format!("/chats/{CHAT}/release"), json!({}))
        .await;
    w.settle().await;
    assert_eq!(w.sent().await, ["Later"]);
    w.h.drop().await;
}

#[tokio::test]
async fn no_answer_leaves_by_the_timeout() {
    let w = world().await;
    w.bot("Name", json!({}), asks()).await;
    w.says("m1", "hello").await;
    w.later(3 * store::HOUR_MS).await;
    // The portal's own schedule finds it.
    portal_engine::schedule::due_now(&w.h.records, "agents.timers")
        .await
        .unwrap();
    assert_eq!(w.h.run_schedules().await, ["agents.timers"]);
    w.settle().await;
    assert_eq!(w.sent().await, ["Your name?", "Still there?"]);
    assert_eq!(w.runs("completed").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn only_a_template_goes_out_a_day_after_the_last_message() {
    let w = world().await;
    let free = w.bot("Free", json!({ "keywords": ["go"] }), asks()).await;
    let steps = graph(
        &[(
            "t",
            "template",
            json!({ "template": "welcome_back", "params": "{{ contact.name }}\n{{ message }}" }),
        )],
        &[("start", "next", "t")],
    );
    let opener = w
        .bot("Opener", json!({ "keywords": ["again"] }), steps)
        .await;
    w.says("m1", "hello").await;
    w.later(DAY + 1000).await;
    let reply = format!("/chats/{CHAT}/reply");
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &reply,
            Some(json!({ "text": "Hi" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], engine::OUTSIDE);
    let chat = w
        .put(
            Method::POST,
            &reply,
            json!({ "template": "reminder", "text": "Asha\n\nMonday" }),
        )
        .await;
    assert_eq!(chat["chat"]["freeTextUntil"], Value::Null);
    let out = w.events("agents.messages.created").await;
    assert_eq!(out[0]["template"], "reminder");
    assert_eq!(out[0]["body"], "Asha\n-\nMonday");
    w.put(Method::POST, &format!("/chats/{CHAT}/release"), json!({}))
        .await;

    let start = |phone: &str| json!({ "phone": phone, "number": NUMBER, "name": "Ravi" });
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/bots/{free}/start"),
            Some(start("+91 98765 00000")),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        e["error"]
            .as_str()
            .unwrap()
            .contains("does not start with one")
    );
    let (s, b) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/bots/{opener}/start"),
            Some(start("+91 98765 00000")),
        )
        .await;
    assert_eq!(
        (s, &b["chat"]),
        (StatusCode::ACCEPTED, &json!("919800000000-919876500000"))
    );
    w.settle().await;
    let out = w.events("agents.messages.created").await;
    assert_eq!(out[1]["body"], "Ravi\n-");
    assert_eq!(out[1]["recipient"], "+919876500000");
    let run = &w.runs("completed").await[0];
    assert_eq!(
        (&run["startedBy"], &run["starter"]),
        (&json!("person"), &json!("max@acme.com"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_bot_is_not_started_where_it_may_not_write() {
    let w = world().await;
    let bot = w
        .bot(
            "Try",
            json!({ "testMode": true, "testContacts": [ASHA] }),
            says("hi"),
        )
        .await;
    let path = format!("/bots/{bot}/start");
    for (body, why) in [
        (
            json!({ "phone": "98765 43210", "number": NUMBER }),
            "country code",
        ),
        (
            json!({ "phone": "+91 98765 00000", "number": NUMBER }),
            "test contact",
        ),
        (
            json!({ "phone": ASHA, "number": "+911111111111" }),
            "one of the bot's numbers",
        ),
        (json!({ "phone": ASHA, "number": NUMBER }), "24 hours"),
    ] {
        let (s, e) = w.call(&w.member, Method::POST, &path, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(e["error"].as_str().unwrap().contains(why), "{e}");
    }
    w.says("m1", "hi").await;
    w.put(
        Method::POST,
        &format!("/chats/{CHAT}/pause"),
        json!({ "hours": 1 }),
    )
    .await;
    let mine = json!({ "phone": ASHA, "number": NUMBER });
    let (_, e) = w
        .call(&w.member, Method::POST, &path, Some(mine.clone()))
        .await;
    assert!(e["error"].as_str().unwrap().contains("Give it back"));
    w.put(Method::POST, &format!("/chats/{CHAT}/release"), json!({}))
        .await;
    w.put(Method::POST, &path, mine.clone()).await;
    w.settle().await;
    assert_eq!(w.sent().await.len(), 2);
    w.number("updated", "c1", json!(NUMBER), false).await;
    let (_, e) = w
        .call(&w.member, Method::POST, &path, Some(mine.clone()))
        .await;
    assert!(e["error"].as_str().unwrap().contains("not connected"));
    w.put(
        Method::POST,
        &format!("/bots/{bot}/status"),
        json!({ "status": "paused" }),
    )
    .await;
    let (_, e) = w.call(&w.member, Method::POST, &path, Some(mine)).await;
    assert!(e["error"].as_str().unwrap().contains("not live"));
    w.h.drop().await;
}

#[tokio::test]
async fn the_model_answers_sorts_and_may_fail() {
    let w = world().await;
    let steps = graph(
        &[
            (
                "sort",
                "ai_sort",
                json!({ "labels": "Sales\nSupport", "saveAs": "about" }),
            ),
            (
                "answer",
                "ai_answer",
                json!({ "instruction": "Help with {{ about }}", "send": true }),
            ),
            ("sorry", "message", json!({ "text": "Sorry" })),
        ],
        &[
            ("start", "next", "sort"),
            ("sort", "label:0", "answer"),
            ("sort", "other", "sorry"),
            ("answer", "failed", "sorry"),
        ],
    );
    let bot = w.bot("Ai", json!({}), steps).await;
    w.says_with("m1", "how much is it?", json!({})).await;
    w.h.ai_reply(ORG, Ok("sales"), 10).await;
    w.h.ai_reply(ORG, Ok("It is 500 rupees."), 10).await;
    w.settle().await;
    assert_eq!(w.sent().await, ["It is 500 rupees."]);
    // The exit of a failed answer, and "other" of a failed sorting.
    w.says_with("m2", "and that?", json!({})).await;
    w.h.ai_reply(ORG, Ok("Sales"), 10).await;
    w.h.ai_reply(ORG, Err("too busy"), 0).await;
    w.settle().await;
    w.says_with("m3", "hm", json!({})).await;
    w.h.ai_reply(ORG, Err("too busy"), 0).await;
    w.settle().await;
    assert_eq!(w.sent().await, ["It is 500 rupees.", "Sorry", "Sorry"]);

    // Without an exit for it the run fails, and a person who takes the chat meanwhile wins.
    let one = graph(
        &[("a", "ai_answer", json!({ "instruction": "Help" }))],
        &[("start", "next", "a")],
    );
    let v = w.get(&format!("/bots/{bot}")).await["bot"]["version"].clone();
    let saved = w
        .put(
            Method::PUT,
            &format!("/bots/{bot}"),
            json!({ "version": v, "graph": one }),
        )
        .await;
    let seen = json!({ "version": saved["bot"]["version"] });
    w.put(Method::POST, &format!("/bots/{bot}/publish"), seen)
        .await;
    w.says_with("m4", "again", json!({})).await;
    w.h.ai_reply(ORG, Err("too busy"), 0).await;
    w.settle().await;
    assert_eq!(w.runs("failed").await.len(), 1);
    w.says_with("m5", "again", json!({})).await;
    // The request is out when the person answers.
    for _ in 0..100 {
        if !w.runs("running").await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    w.put(
        Method::POST,
        &format!("/chats/{CHAT}/reply"),
        json!({ "text": "Me" }),
    )
    .await;
    w.h.ai_reply(ORG, Ok("Too late"), 10).await;
    w.settle().await;
    assert_eq!(w.sent().await.last().unwrap(), "Me");
    w.h.drop().await;
}

#[tokio::test]
async fn nothing_goes_out_to_who_opted_out_while_the_model_wrote() {
    let w = world().await;
    let one = graph(
        &[(
            "a",
            "ai_answer",
            json!({ "instruction": "Help", "send": true }),
        )],
        &[("start", "next", "a")],
    );
    w.bot("Ai", json!({}), one).await;
    w.says_with("m1", "how much?", json!({})).await;
    for _ in 0..100 {
        if !w.runs("running").await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    w.h.records
        .coll("contacts")
        .update_one(
            doc! { "orgId": ORG, "values.phone": ASHA },
            doc! { "$set": { "values.optedOut": true } },
        )
        .await
        .unwrap();
    w.h.ai_reply(ORG, Ok("It is 500 rupees."), 10).await;
    w.settle().await;
    assert!(w.sent().await.is_empty());
    let run = &w.runs("failed").await[0];
    assert_eq!(run["error"], "The person opted out of messages.");
    w.h.drop().await;
}

#[tokio::test]
async fn templates_are_known_and_a_refused_one_keeps_a_bot_from_going_live() {
    let w = world().await;
    let tell = async |what: &str, id: &str, more: Value| {
        let mut values = json!({ "name": "welcome_back", "language": "en", "category": "utility", "status": "approved",
            "header": "image", "body": "Hello {{1}}", "variables": 1.0, "variableNames": "name, city", "connection": "c1" });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        w.tell(
            &format!("integrations.templates.{what}"),
            json!({ "id": id, "values": values }),
        )
        .await;
    };
    tell("created", "t1", json!({})).await;
    tell(
        "created",
        "t2",
        json!({ "name": "a_promo", "status": "rejected", "reason": "Promises", "body": "Win!" }),
    )
    .await;
    tell("created", "t3", json!({ "name": "old" })).await;
    tell("deleted", "t3", json!({ "name": "old" })).await;
    tell("created", "", json!({})).await;
    let all = w.get("/templates").await;
    let names = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    };
    // Those that may be sent come first.
    assert_eq!(names(&all), ["welcome_back", "a_promo"]);
    let first = &all["items"][0];
    assert_eq!(
        (&first["id"], &first["variables"]),
        (&json!("t1"), &json!(1))
    );
    assert_eq!(
        (&first["file"], &first["sendable"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(first["variableNames"], json!(["name", "city"]));
    assert_eq!(all["items"][1]["sendable"], false);
    assert_eq!(names(&w.get("/templates?q=win").await), ["a_promo"]);
    let (s, _) = w.call(&w.stranger, Method::GET, "/templates", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let step = |config: Value| graph(&[("t", "template", config)], &[("start", "next", "t")]);
    let good = json!({ "template": "welcome_back", "params": "{{ contact.name }}", "url": "https://x.test/a.png" });
    let bot = w.bot("Opener", json!({}), step(good.clone())).await;
    w.says("m1", "hello").await;
    let out = w.events("agents.messages.created").await;
    assert_eq!(out[0]["mediaUrl"], "https://x.test/a.png");
    assert_eq!(out[0]["kind"], "template");
    // WhatsApp refuses it from now on: no change is published with it, and a paused bot stays off.
    tell("updated", "t1", json!({ "status": "disabled" })).await;
    assert_eq!(w.get("/bots").await["items"][0]["issues"], 1);
    let read = w.get(&format!("/bots/{bot}")).await;
    assert_eq!(
        read["issues"],
        json!([{ "node": "t", "message": "WhatsApp does not send the template \"welcome_back\": it is disabled" }])
    );
    let saved = w
        .put(
            Method::PUT,
            &format!("/bots/{bot}"),
            json!({ "version": read["bot"]["version"], "graph": step(good.clone()) }),
        )
        .await;
    let publish = format!("/bots/{bot}/publish");
    let seen = json!({ "version": saved["bot"]["version"] });
    let (s, e) = w.call(&w.owner, Method::POST, &publish, Some(seen)).await;
    assert_eq!(
        (s, e["issues"].as_array().unwrap().len()),
        (StatusCode::UNPROCESSABLE_ENTITY, 1)
    );
    let off = json!({ "status": "paused" });
    w.put(Method::POST, &format!("/bots/{bot}/status"), off)
        .await;
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/bots/{bot}/status"),
            Some(json!({ "status": "live" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let check = w
        .put(
            Method::POST,
            "/bots/check",
            json!({ "values": { "numbers": [NUMBER] }, "graph": step(good) }),
        )
        .await;
    assert_eq!(check["issues"].as_array().unwrap().len(), 1);
    // A template's file must be an address.
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/chats/{CHAT}/reply"),
            Some(json!({ "template": "x", "mediaUrl": "ftp://x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/chats/{CHAT}/reply"),
            Some(json!({ "template": "a_promo" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        e["error"]
            .as_str()
            .unwrap()
            .contains("rejected (Promises)."),
        "{e}"
    );
    let mut mcp = w.h.mcp().await;
    let found = mcp
        .call(
            "list_whatsapp_templates",
            json!({ "org": ORG, "q": "PROMO" }),
        )
        .await
        .unwrap();
    assert_eq!(names(&found), ["a_promo"]);
    w.h.drop().await;
}

#[tokio::test]
async fn messages_that_come_together_are_taken_one_by_one() {
    let w = world().await;
    let steps = graph(
        &[
            (
                "a",
                "question",
                json!({ "text": "A?", "answer": "text", "saveAs": "a" }),
            ),
            (
                "b",
                "question",
                json!({ "text": "B?", "answer": "text", "saveAs": "b" }),
            ),
            ("end", "message", json!({ "text": "{{ a }} {{ b }}" })),
        ],
        &[
            ("start", "next", "a"),
            ("a", "next", "b"),
            ("b", "next", "end"),
        ],
    );
    w.bot("Two", json!({}), steps).await;
    for (id, text) in [("m1", "hi"), ("m2", "one"), ("m3", "two")] {
        w.says_with(id, text, json!({})).await;
    }
    w.settle().await;
    assert_eq!(w.sent().await, ["A?", "B?", "one two"]);
    let run = w.runs("completed").await;
    assert_eq!(run.len(), 1);
    let chat = w.get(&format!("/chats/{CHAT}")).await;
    let seq: Vec<i64> = chat["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(seq, (1..=6).collect::<Vec<_>>());
    let older = w.get(&format!("/chats/{CHAT}?before=3")).await;
    assert_eq!(older["lines"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn what_a_stopped_portal_left_is_picked_up_and_a_broken_message_put_aside() {
    let w = world().await;
    w.bot("Hi", json!({}), says("hi")).await;
    let records = &w.h.records;
    let chat = engine::open_chat(records, ORG, NUMBER, ASHA).await.unwrap();
    let item = |id: &str, tries: i64, order: i64| store::Item {
        key: format!("{ORG}|{id}"),
        org_id: ORG.into(),
        chat: chat.key.clone(),
        kind: "message".into(),
        state: "new".into(),
        message_kind: "text".into(),
        text: id.into(),
        at: store::now_ms(),
        order,
        tries,
        ..store::Item::default()
    };
    store::inbox(records)
        .insert_many([item("bad", 5, 1), item("good", 1, 2)])
        .await
        .unwrap();
    w.sweep().await;
    assert_eq!(w.sent().await, ["hi"]);
    assert!(
        w.log()
            .await
            .iter()
            .any(|(k, n)| k == "failed" && n.contains("bad"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn two_bots_talking_to_each_other_are_stopped() {
    let w = world().await;
    w.bot("Hi", json!({}), says("hi")).await;
    w.says("m1", "hello").await;
    let chat = format!("{ORG}|{CHAT}");
    let lines: Vec<store::Line> = (0..40)
        .map(|i| store::Line {
            key: format!("{chat}|x{i}"),
            org_id: ORG.into(),
            chat: chat.clone(),
            at: store::now_ms(),
            by: "bot".into(),
            ..store::Line::default()
        })
        .collect();
    store::lines(&w.h.records).insert_many(lines).await.unwrap();
    w.says("m2", "hello").await;
    assert_eq!(w.sent().await.len(), 1);
    let failed = &w.runs("failed").await[0];
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("40 bot messages")
    );
    let chat = w.get(&format!("/chats/{CHAT}")).await;
    assert_eq!(
        (&chat["chat"]["quietWhy"], &chat["chat"]["waiting"]),
        (&json!("limit"), &json!(true))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn files_and_numbers_the_provider_does_not_tell() {
    let w = empty_world().await;
    w.number("updated", "c9", Value::Null, true).await;
    // Other channels and other events are not ours.
    w.tell(
        "integrations.numbers.created",
        json!({ "id": "s", "values": { "channel": "sms", "number": "+911", "active": true } }),
    )
    .await;
    let steps = graph(
        &[
            (
                "f",
                "question",
                json!({ "text": "Photo?", "answer": "file", "saveAs": "photo" }),
            ),
            ("e", "message", json!({ "text": "{{ photo }}" })),
        ],
        &[("start", "next", "f"), ("f", "next", "e")],
    );
    w.bot("Photo", json!({ "numbers": ["c9"] }), steps).await;
    let from = |more: Value| {
        let mut v = json!({ "number": null, "connection": "c9" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    w.says_with("m1", "hi", from(json!({}))).await;
    w.settle().await;
    w.says_with(
        "m2",
        "",
        from(json!({ "kind": "media", "mediaType": "image" })),
    )
    .await;
    w.settle().await;
    w.says_with("m3", "hi", from(json!({}))).await;
    w.settle().await;
    w.says_with(
        "m4",
        "",
        from(json!({ "kind": "media", "mediaUrl": "https://x.test/a.png" })),
    )
    .await;
    w.settle().await;
    assert_eq!(
        w.sent().await,
        ["Photo?", "File (image)", "Photo?", "https://x.test/a.png"]
    );
    // A message without a sender is dropped.
    w.says_with("m5", "hi", from(json!({ "from": "" }))).await;
    w.settle().await;
    assert_eq!(w.get("/chats").await["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn numbers_follow_their_connections() {
    let w = empty_world().await;
    // A message on a number nobody told of yet adds it.
    w.says("m1", "hi").await;
    let first = |v: &Value| v["items"][0]["values"].clone();
    assert_eq!(first(&w.get("/numbers").await)["number"], NUMBER);
    w.number("created", "c1", json!(NUMBER), true).await;
    assert_eq!(first(&w.get("/numbers").await)["label"], "Shop");
    // Another connection with the same number that is off does not switch it off.
    w.number("updated", "c2", json!(NUMBER), false).await;
    assert_eq!(first(&w.get("/numbers").await)["active"], true);
    // The connection moves to another number.
    w.number("updated", "c1", json!("+919800000009"), true)
        .await;
    let all = w.get("/numbers").await;
    let on: Vec<(&str, bool)> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (
                n["values"]["number"].as_str().unwrap(),
                n["values"]["active"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(on.contains(&(NUMBER, false)) && on.contains(&("+919800000009", true)));
    w.number("deleted", "c1", json!("+919800000009"), true)
        .await;
    assert!(
        w.get("/numbers").await["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["values"]["active"] == false)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn bots_of_a_number_are_linked() {
    let w = world().await;
    let id = w.get("/numbers").await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/numbers/{id}");
    let live = w.bot("Live", json!({}), says("hi")).await;
    let draft = w
        .put(
            Method::POST,
            "/bots",
            json!({ "values": { "name": "Draft" } }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let n = w
        .put(
            Method::PUT,
            &path,
            json!({ "bots": [live, draft], "defaultBot": draft }),
        )
        .await;
    assert_eq!(n["bots"].as_array().unwrap().len(), 2);
    assert_eq!(n["values"]["defaultBot"], json!(draft));
    for (body, field) in [
        (json!({ "bots": [draft] }), "bots"),
        (json!({ "bots": [live, "nope"] }), "bots"),
        (json!({ "bots": [live], "defaultBot": draft }), "defaultBot"),
    ] {
        let (s, e) = w.call(&w.owner, Method::PUT, &path, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(e["fields"][field].is_string(), "{e}");
    }
    let body = Some(json!({ "bots": [live] }));
    let (s, _) = w.call(&w.member, Method::PUT, &path, body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.call(&w.owner, Method::PUT, "/numbers/nope", body).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // A deleted bot leaves the number.
    let (s, _) = w
        .call(&w.owner, Method::DELETE, &format!("/bots/{draft}"), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let n = w.get("/numbers").await["items"][0].clone();
    assert_eq!(n["values"]["defaultBot"], Value::Null);
    let n = w.put(Method::PUT, &path, json!({ "bots": [live] })).await;
    assert_eq!(n["bots"].as_array().unwrap().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn bots_are_checked_saved_copied_and_deleted() {
    let w = world().await;
    let bot = w
        .put(
            Method::POST,
            "/bots",
            json!({ "values": { "name": "Desk" } }),
        )
        .await;
    let id = bot["id"].as_str().unwrap().to_owned();
    let path = format!("/bots/{id}");
    assert_eq!(bot["values"]["status"], "draft");
    let read = w.get(&path).await;
    assert_eq!(
        read["issues"],
        json!([{ "node": null, "message": "Choose at least one number it answers on" }])
    );
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("{path}/status"),
            Some(json!({ "status": "live" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["issues"].as_array().unwrap().len(), 1);
    // What a person may not save.
    for (values, field) in [
        (json!({ "numbers": ["+911111111111"] }), "numbers"),
        (json!({ "testContacts": ["98765"] }), "testContacts"),
        (json!({ "takeoverHours": 500 }), "takeoverHours"),
        (json!({ "status": "live" }), "status"),
        (
            json!({ "testContacts": (0..21).map(|i| format!("+9198765432{i:02}")).collect::<Vec<_>>() }),
            "testContacts",
        ),
    ] {
        let (s, e) = w
            .call(
                &w.owner,
                Method::PUT,
                &path,
                Some(json!({ "version": 1, "values": values })),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
        assert!(e["fields"][field].is_string(), "{e}");
    }
    let many: Vec<Value> = (0..101)
        .map(|i| json!({ "id": format!("n{i}"), "kind": "end" }))
        .collect();
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &path,
            Some(json!({ "version": 1, "graph": { "nodes": many, "edges": [] } })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let saved = w
        .put(
            Method::PUT,
            &path,
            json!({ "version": 1, "values": { "numbers": [NUMBER], "testContacts": ["+91 98765-43210", ASHA] },
                "graph": asks() }),
        )
        .await;
    assert_eq!(saved["issues"], json!([]));
    assert_eq!(saved["bot"]["values"]["testContacts"], json!([ASHA]));
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &path,
            Some(json!({ "version": 1, "values": { "name": "Old" } })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let status = format!("{path}/status");
    let live = json!({ "status": "live" });
    w.put(Method::POST, &status, live.clone()).await;
    w.put(Method::POST, &status, live).await;
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &status,
            Some(json!({ "status": "on" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.says("m1", "hello").await;
    w.put(Method::POST, &status, json!({ "status": "paused" }))
        .await;
    assert_eq!(w.runs("cancelled").await[0]["result"], "The bot was paused");

    let copy = w
        .put(Method::POST, &format!("{path}/duplicate"), json!({}))
        .await;
    assert_eq!(copy["values"]["name"], "Desk (copy)");
    assert_eq!(copy["values"]["numbers"], Value::Null);
    let again = w
        .put(Method::POST, &format!("{path}/duplicate"), json!({}))
        .await;
    assert_eq!(again["values"]["name"], "Desk (copy 2)");
    let steps = w
        .get(&format!("/bots/{}", copy["id"].as_str().unwrap()))
        .await["graph"]
        .clone();
    assert_eq!(steps["nodes"].as_array().unwrap().len(), 4);
    let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w.call(&w.owner, Method::GET, &path, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(w.get("/bots").await["items"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn unsaved_steps_are_checked_and_tried() {
    let w = world().await;
    let id = w
        .bot("Desk", json!({}), says("Hi from {{ business }}"))
        .await;
    let check = w
        .call(
            &w.member,
            Method::POST,
            "/bots/check",
            Some(json!({ "values": { "numbers": [NUMBER], "testMode": true }, "graph": { "nodes": [], "edges": [] } })),
        )
        .await
        .1;
    assert_eq!(check["issues"].as_array().unwrap().len(), 2);
    let path = format!("/bots/{id}/test");
    let run = w
        .put(Method::POST, &path, json!({ "input": { "text": "hello" } }))
        .await;
    assert_eq!(run["status"], "completed");
    assert_eq!(
        run["steps"][1]["notes"],
        json!(["Sends: Hi from Acme Foods"])
    );
    let run = w
        .put(
            Method::POST,
            &path,
            json!({ "graph": asks(), "input": { "text": "hello", "replies": ["Asha"] } }),
        )
        .await;
    assert_eq!(run["vars"]["name"], "Asha");
    assert!(w.sent().await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn members_answer_and_admins_build() {
    let w = world().await;
    let id = w.bot("Desk", json!({}), asks()).await;
    w.says("m1", "hello").await;
    let run = w.runs("active").await[0]["id"].as_str().unwrap().to_owned();
    for (method, path, body) in [
        (
            Method::POST,
            "/bots".to_owned(),
            Some(json!({ "values": { "name": "X" } })),
        ),
        (
            Method::PUT,
            format!("/bots/{id}"),
            Some(json!({ "version": 1 })),
        ),
        (Method::DELETE, format!("/bots/{id}"), None),
        (
            Method::POST,
            format!("/bots/{id}/status"),
            Some(json!({ "status": "paused" })),
        ),
        (
            Method::POST,
            format!("/bots/{id}/duplicate"),
            Some(json!({})),
        ),
        (Method::PUT, "/bot-settings".into(), Some(json!({}))),
        (Method::GET, "/tool-log".into(), None),
    ] {
        let (s, e) = w.call(&w.member, method, &path, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path} {e}");
    }
    // The generic API cannot change what the engine keeps.
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/m/bots",
            Some(json!({ "values": { "name": "X" } })),
        )
        .await;
    assert!(s.is_client_error());
    // Another organization sees and does nothing here, and has nothing of this one.
    let reads = [
        "/bots",
        "/numbers",
        "/chats",
        "/runs",
        "/log",
        "/bot-settings",
    ];
    for path in reads {
        let (s, _) = w.call(&w.stranger, Method::GET, path, None).await;
        assert!(s.is_client_error(), "{path}");
    }
    for path in [
        format!("/bots/{id}"),
        format!("/chats/{CHAT}"),
        format!("/runs/{run}"),
    ] {
        let (s, _) =
            w.h.call(
                Method::GET,
                &format!("/api/o/other{path}"),
                None,
                Some(&w.stranger),
            )
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    for path in ["bots", "chats", "runs", "log", "numbers", "tool-log"] {
        let (_, v) =
            w.h.call(
                Method::GET,
                &format!("/api/o/other/{path}"),
                None,
                Some(&w.stranger),
            )
            .await;
        assert_eq!(v["items"], json!([]), "{path}");
    }

    let cancel = format!("/runs/{run}/cancel");
    let (s, done) = w
        .call(&w.member, Method::POST, &cancel, Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(done["run"]["status"], "cancelled");
    let (s, _) = w
        .call(&w.member, Method::POST, &cancel, Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let log = w.get("/log?type=cancelled&q=stopped+by").await;
    assert_eq!(log["items"][0]["by"], "max@acme.com");
    w.h.drop().await;
}

#[tokio::test]
async fn a_persons_message_is_checked() {
    let w = world().await;
    w.says("m1", "hi").await;
    let path = format!("/chats/{CHAT}/reply");
    let long = "x".repeat(4097);
    for body in [
        json!({}),
        json!({ "text": long }),
        json!({ "mediaUrl": "http://x.test/a.png", "mediaType": "image" }),
        json!({ "mediaUrl": "https://x.test/a.png", "mediaType": "gif" }),
        json!({ "mediaUrl": "https://x.test/a.png", "mediaType": "image", "text": "x".repeat(1025) }),
        json!({ "text": "Hi", "hours": -1 }),
    ] {
        let (s, e) = w.call(&w.member, Method::POST, &path, Some(body)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    }
    let chat = w
        .put(
            Method::POST,
            &path,
            json!({ "mediaUrl": "https://x.test/a.pdf", "mediaType": "document", "text": "Menu", "hours": 0 }),
        )
        .await;
    let line = chat["lines"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (&line["kind"], &line["mediaType"], &line["who"]),
        (&json!("media"), &json!("document"), &json!("olga@acme.com"))
    );
    assert_eq!(chat["chat"]["quietUntil"], Value::Null);
    // A shorter pause by default does not end a longer one.
    w.put(Method::POST, &path, json!({ "text": "More" })).await;
    let chat = w.get(&format!("/chats/{CHAT}")).await;
    assert_eq!(chat["chat"]["quietUntil"], Value::Null);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/chats/nope/reply",
            Some(json!({ "text": "Hi" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for path in ["/runs?page=x", "/chats?pageSize=500"] {
        let (s, _) = w.call(&w.member, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn deliveries_move_a_message_on_but_never_back() {
    let w = world().await;
    w.bot("Hi", json!({}), says("hi")).await;
    w.says("m1", "hello").await;
    let (_, page) = w.call(&w.member, Method::GET, "/m/messages", None).await;
    let id = page["items"][0]["id"].as_str().unwrap().to_owned();
    for (what, status) in [
        ("created", "sent"),
        ("updated", "read"),
        ("updated", "delivered"),
    ] {
        w.tell(
            &format!("integrations.deliveries.{what}"),
            json!({ "id": "d1", "title": "x", "source": format!("agents.messages:{id}"),
                "values": { "status": status, "provider": "meta", "reference": "wamid.1" } }),
        )
        .await;
    }
    let chat = w.get(&format!("/chats/{CHAT}")).await;
    assert_eq!(chat["lines"][1]["status"], "read");
    let (_, page) = w.call(&w.member, Method::GET, "/m/messages", None).await;
    assert_eq!(page["items"][0]["values"]["reference"], "wamid.1");
    w.h.drop().await;
}

#[tokio::test]
async fn contacts_keep_one_way_of_writing_a_phone() {
    let w = world().await;
    let make = |phone: &str, out: bool| json!({ "values": { "phone": phone, "name": "Ravi", "optedOut": out } });
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            "/m/contacts",
            Some(make("98765 43210", false)),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let c = w
        .put(Method::POST, "/m/contacts", make("+91 98765 43210", true))
        .await;
    assert_eq!(c["values"]["phone"], ASHA);
    let at = c["values"]["optedOutAt"].clone();
    assert!(at.is_string());
    let path = format!("/m/contacts/{}", c["id"].as_str().unwrap());
    let mut body = make(ASHA, true);
    body["version"] = json!(1);
    let c = w.put(Method::PUT, &path, body.clone()).await;
    assert_eq!(c["values"]["optedOutAt"], at);
    body["values"]["optedOut"] = json!(false);
    body["version"] = json!(2);
    let c = w.put(Method::PUT, &path, body).await;
    assert_eq!(c["values"]["optedOutAt"], Value::Null);
    // A message finds the contact and keeps the name people gave it.
    w.says("m1", "hi").await;
    assert_eq!(w.get("/chats").await["items"][0]["name"], "Ravi");
    w.h.drop().await;
}

#[tokio::test]
async fn settings_hold_the_words_and_the_hours() {
    let w = world().await;
    let mut s = w.get("/bot-settings").await;
    assert_eq!(s["takeoverHours"], 4.0);
    s["stopWords"] = json!(["Stop", "BAND KARO!", "stop"]);
    s["stopText"] = json!("");
    let saved = w.put(Method::PUT, "/bot-settings", s.clone()).await;
    assert_eq!(saved["stopWords"], json!(["stop", "band karo"]));
    assert_eq!(saved["version"], 1);
    let (code, _) = w
        .call(&w.owner, Method::PUT, "/bot-settings", Some(s))
        .await;
    assert_eq!(code, StatusCode::CONFLICT);
    let mut next = saved.clone();
    next["takeoverHours"] = json!(1);
    let saved = w.put(Method::PUT, "/bot-settings", next).await;
    assert_eq!(saved["version"], 2);
    for (key, value) in [
        ("stopWords", json!([])),
        ("stopWords", json!(["x".repeat(41)])),
        ("startWords", json!(["stop"])),
        ("stopText", json!("x".repeat(1001))),
        ("takeoverHours", json!(900)),
    ] {
        let mut bad = saved.clone();
        bad[key] = value;
        let (code, e) = w
            .call(&w.owner, Method::PUT, "/bot-settings", Some(bad))
            .await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(e["fields"][key].is_string(), "{key}: {e}");
    }
    w.bot("Hi", json!({}), says("hi")).await;
    w.says("m1", "band karo").await;
    assert!(w.sent().await.is_empty(), "its answer is empty");
    assert_eq!(w.log().await[0].0, "opted-out");
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_do_the_same_through_tools() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for t in crate::mcp::tools() {
        assert!(names.contains(&t.name), "{}", t.name);
    }
    let args = |more: Value| {
        let mut a = json!({ "org": ORG, "reason": "The owner asked" });
        a.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        a
    };
    let read = |more: Value| {
        let mut a = json!({ "org": ORG });
        a.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        a
    };
    let made = mcp
        .call(
            "create_bot",
            args(json!({ "name": "Desk", "values": { "numbers": [NUMBER] }, "graph": says("Hi") })),
        )
        .await
        .unwrap();
    let bot = made["bot"]["id"].clone();
    let saved = mcp
        .call("save_bot", args(json!({ "bot": bot, "version": 1, "values": { "description": "Front desk" }, "graph": asks() })))
        .await
        .unwrap();
    assert_eq!(saved["bot"]["values"]["description"], "Front desk");
    let tried = mcp
        .call(
            "test_bot",
            read(json!({ "bot": bot, "text": "hi", "replies": ["Asha"] })),
        )
        .await
        .unwrap();
    assert_eq!(tried["status"], "completed");
    let live = json!({ "bot": bot, "status": "live" });
    assert!(
        mcp.call("set_bot_status", args(live.clone()))
            .await
            .unwrap_err()
            .contains("confirm")
    );
    let mut sure = args(live);
    sure["confirm"] = json!(true);
    mcp.call("set_bot_status", sure).await.unwrap();
    assert_eq!(
        mcp.call("list_bots", read(json!({}))).await.unwrap()["items"][0]["values"]["status"],
        "live"
    );
    assert_eq!(
        mcp.call("get_bot", read(json!({ "bot": bot })))
            .await
            .unwrap()["issues"],
        json!([])
    );
    let copy = mcp
        .call("duplicate_bot", args(json!({ "bot": bot })))
        .await
        .unwrap();
    let mut gone = args(json!({ "bot": copy["id"] }));
    gone["confirm"] = json!(true);
    mcp.call("delete_bot", gone).await.unwrap();

    let number =
        mcp.call("list_bot_numbers", read(json!({}))).await.unwrap()["items"][0]["id"].clone();
    let linked = mcp
        .call(
            "link_number_bots",
            args(json!({ "number": number, "bots": [bot], "defaultBot": bot })),
        )
        .await
        .unwrap();
    assert_eq!(linked["values"]["defaultBot"], bot);

    w.says("m1", "hello").await;
    let chats = mcp
        .call("list_chats", read(json!({ "view": "bot", "pageSize": 5 })))
        .await
        .unwrap();
    assert_eq!(chats["items"][0]["id"], CHAT);
    let run = mcp
        .call("list_bot_runs", read(json!({ "status": "active" })))
        .await
        .unwrap()["items"][0]["id"]
        .clone();
    mcp.call("cancel_bot_run", args(json!({ "run": run })))
        .await
        .unwrap();
    let got = mcp
        .call("get_bot_run", read(json!({ "run": run })))
        .await
        .unwrap();
    assert_eq!(got["run"]["status"], "cancelled");
    let mut reply = args(json!({ "chat": CHAT, "text": "Hello from us" }));
    reply["confirm"] = json!(true);
    mcp.call("reply_in_chat", reply).await.unwrap();
    mcp.call(
        "pause_bots_in_chat",
        args(json!({ "chat": CHAT, "hours": 3 })),
    )
    .await
    .unwrap();
    let chat = mcp
        .call("get_chat", read(json!({ "chat": CHAT })))
        .await
        .unwrap();
    assert_eq!(chat["chat"]["quiet"], true);
    mcp.call("release_chat", args(json!({ "chat": CHAT })))
        .await
        .unwrap();
    let mut start = args(json!({ "bot": bot, "phone": ASHA, "number": NUMBER }));
    start["confirm"] = json!(true);
    mcp.call("start_bot_for_contact", start).await.unwrap();
    w.settle().await;
    assert_eq!(w.sent().await.last().unwrap(), "Your name?");
    let log = mcp
        .call("list_bot_events", read(json!({ "type": "person" })))
        .await
        .unwrap();
    assert_eq!(log["total"], 1);
    let mut s = mcp.call("get_bot_settings", read(json!({}))).await.unwrap();
    s["takeoverHours"] = json!(8);
    let saved = mcp.call("save_bot_settings", args(s)).await.unwrap();
    assert_eq!(saved["takeoverHours"], 8.0);
    assert!(
        mcp.call("get_bot", read(json!({ "bot": "nope" })))
            .await
            .is_err()
    );

    // Everything is in the tools' log, for admins.
    let log = async |q: &str| {
        w.call(&w.owner, Method::GET, &format!("/tool-log{q}"), None)
            .await
            .1
    };
    let failed = log("?outcome=failed").await;
    assert!(failed["total"].as_u64().unwrap() >= 1, "{failed}");
    let one = log("?q=reply_in_chat&outcome=ok").await;
    assert_eq!(one["items"][0]["reason"], "The owner asked");
    assert_eq!(one["items"][0]["args"], json!({}));
    w.h.drop().await;
}

#[tokio::test]
async fn a_starter_bot_and_its_steps_are_kept_apart_from_the_record() {
    let w = world().await;
    let id = w
        .put(
            Method::POST,
            "/bots",
            json!({ "values": { "name": "New" } }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row =
        w.h.records
            .db
            .collection::<Document>(store::FLOWS)
            .find_one(doc! { "_id": format!("{ORG}|{id}") })
            .await
            .unwrap()
            .unwrap();
    assert_eq!(row.get("orgId"), Some(&Bson::String(ORG.into())));
    assert!(
        Graph::parse(row.get_str("graph").unwrap())
            .trigger()
            .is_some()
    );
    w.h.drop().await;
}
