//! What helps the team answer in time: canned replies, a drafted reply, the promise to resolve with its warnings and
//! escalations, the opening hours of live chat and who gets a new chat.

use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};

const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    /// A call of the agent that has to work.
    async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let (s, v) = self.call(&self.agent, method, path, Some(body)).await;
        assert!(s.is_success(), "{path} {s} {v}");
        v
    }
}

fn titles(list: &Value) -> Vec<&str> {
    let items = list["items"].as_array().unwrap().iter();
    items.map(|r| r["title"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn canned_replies_are_kept_by_the_team_and_offered_while_in_use() {
    let w = world_with(false).await;
    let base = "/canned-replies";
    for (bad, key) in [
        (json!({ "body": "Hi" }), "title"),
        (json!({ "title": "x".repeat(121), "body": "Hi" }), "title"),
        (json!({ "title": "Hi", "body": " " }), "body"),
        (json!({ "title": "Hi", "body": "x".repeat(5001) }), "body"),
        (
            json!({ "title": "Hi", "body": "Hi", "category": "nope" }),
            "category",
        ),
    ] {
        let (s, v) = w.post(base, bad).await;
        assert_eq!(s, WRONG);
        assert!(v["fields"][key].is_string(), "{key} {v}");
    }
    let refund = json!({ "title": "Refund sent", "category": "billing", "body": " Your money is on its way. " });
    let made = w.done(Method::POST, base, refund.clone()).await;
    assert_eq!(made["body"], "Your money is on its way.");
    assert_eq!(
        (&made["active"], &made["updatedBy"]),
        (&json!(true), &json!("agent@acme.com"))
    );
    let hello = json!({ "title": "a hello", "body": "Thanks for writing (again)." });
    let hello = w.done(Method::POST, base, hello).await;
    let (_, all) = w.get(base).await;
    assert_eq!(titles(&all), ["a hello", "Refund sent"]);
    let (_, some) = w.get("/canned-replies?q=(AGAIN)").await;
    assert_eq!(titles(&some), ["a hello"]);

    let one = format!("{base}/{}", hello["id"].as_str().unwrap());
    let off = json!({ "title": "Hello", "body": "Thanks.", "active": false });
    assert_eq!(w.done(Method::PUT, &one, off).await["title"], "Hello");
    let (_, offered) = w.get("/canned-replies?offered=true").await;
    assert_eq!(titles(&offered), ["Refund sent"]);

    // Nobody from outside reads or changes them, and another organization does not find them.
    w.closed_to_others(Method::GET, base, None).await;
    w.closed_to_others(Method::DELETE, &one, None).await;
    assert!(
        crate::canned::list(&w.h.records, "other", "", false)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        crate::canned::delete(&w.h.records, "other", hello["id"].as_str().unwrap())
            .await
            .is_err()
    );

    let (s, _) = w.call(&w.agent, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w.call(&w.agent, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.call(&w.agent, Method::PUT, &one, Some(refund)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let mut mcp = w.h.mcp().await;
    let save =
        json!({ "org": ORG, "reason": "Asked by the team", "title": "Bye", "body": "Take care." });
    let made = mcp.call("support_save_canned_reply", save).await.unwrap();
    let list = json!({ "org": ORG, "q": "care" });
    let found = mcp.call("support_canned_replies", list).await.unwrap();
    assert_eq!(titles(&found), ["Bye"]);
    let gone = json!({ "org": ORG, "reason": "Not used", "confirm": true, "reply": made["id"] });
    mcp.call("support_delete_canned_reply", gone).await.unwrap();
    let (_, all) = w.get(base).await;
    assert_eq!(titles(&all), ["Refund sent"]);
    w.h.drop().await;
}

#[tokio::test]
async fn ai_drafts_a_reply_and_sends_nothing() {
    let w = world_with(true).await;
    let id = w.ticket(json!({ "subject": "Refund not received" })).await;
    let path = format!("/tickets/{id}/draft");
    let note = json!({ "role": "note", "body": "Secret: he is a friend" });
    w.done(Method::POST, &format!("/tickets/{id}/replies"), note)
        .await;
    let faq = json!({ "question": "When do I get my refund?", "answer": "Within five days.", "category": "billing", "active": true });
    let faq = w.seed("faqs", faq).await;
    let hidden =
        json!({ "title": "Refund rules", "body": "Old", "category": "billing", "status": "draft" });
    w.seed("articles", hidden).await;
    let canned = json!({ "title": "Refund sent", "body": "Your refund is on its way." });
    let canned = w.done(Method::POST, "/canned-replies", canned).await;
    let before = (
        w.all("ticket-replies").await.len(),
        w.all("outbox").await.len(),
    );

    let said = json!({ "reply": " Hello Asha. ", "sources": [2, 1, 1, 9, 0] }).to_string();
    let ((s, v), _) = tokio::join!(w.post(&path, json!({})), w.h.ai_reply(ORG, Ok(&said), 10));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["reply"], "Hello Asha.");
    let mut used: Vec<(&str, &Value)> = v["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["module"].as_str().unwrap(), &t["id"]))
        .collect();
    used.sort_by_key(|t| t.0);
    assert_eq!(
        used,
        [("canned-replies", &canned["id"]), ("faqs", &json!(faq))]
    );
    let asked = w.h.records.db.collection::<Document>("_ai_requests");
    let asked = asked.find_one(doc! {}).await.unwrap().unwrap();
    let asked = format!("{asked:?}");
    assert!(asked.contains("charged twice") && asked.contains("Within five days"));
    assert!(!asked.contains("Secret") && !asked.contains("Refund rules"));

    // Nothing was written or sent, and an empty or a failed answer says so.
    let after = (
        w.all("ticket-replies").await.len(),
        w.all("outbox").await.len(),
    );
    assert_eq!(before, after);
    let empty = json!({ "reply": " " }).to_string();
    let ((s, _), _) = tokio::join!(w.post(&path, json!({})), w.h.ai_reply(ORG, Ok(&empty), 1));
    assert_eq!(s, WRONG);
    let ((s, _), _) = tokio::join!(
        w.post(&path, json!({})),
        w.h.ai_reply(ORG, Err("No credit"), 0)
    );
    assert!(!s.is_success());
    w.closed_to_others(Method::POST, &path, Some(json!({})))
        .await;
    assert_eq!(
        w.post("/tickets/nope/draft", json!({})).await.0,
        StatusCode::NOT_FOUND
    );

    let mut mcp = w.h.mcp().await;
    let args = json!({ "org": ORG, "ticket": id });
    let (v, _) = tokio::join!(
        mcp.call("support_draft_reply", args),
        w.h.ai_reply(ORG, Ok(&said), 10)
    );
    assert_eq!(v.unwrap()["reply"], "Hello Asha.");
    w.h.drop().await;
}
