//! Members' answers that wait for an owner or admin.

use super::{BAD, BUSY, NO, REQUEST};
use crate::tests::{ORG, World, world_of};
use crate::util::now_ms;
use axum::http::Method;
use serde_json::{Value, json};

const RULES: &str = "/approvals/rules";

impl World {
    async fn pending(&self) -> Vec<Value> {
        let f = serde_json::Map::from_iter([("status".to_owned(), json!("pending"))]);
        let all = self.h.records.all(ORG, "approvals", &f).await.unwrap();
        all.iter().map(|a| a.json()).collect()
    }

    /// The id of the only request that waits.
    async fn asked(&self) -> String {
        let all = self.pending().await;
        assert_eq!(all.len(), 1, "{all:?}");
        all[0]["id"].as_str().unwrap().to_owned()
    }

    async fn settle(&self, id: &str, decision: &str, note: &str) -> Value {
        let path = format!("/approvals/{id}/decide");
        let body = json!({ "decision": decision, "note": note });
        self.ok(&self.owner, Method::POST, &path, Some(body)).await
    }
}

async fn asking() -> World {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    let on = Some(json!({ "replies": true }));
    w.refused(&w.member, Method::PUT, RULES, on.clone(), NO)
        .await;
    assert_eq!(w.see(RULES).await["replies"], false);
    w.ok(&w.owner, Method::PUT, RULES, on).await;
    assert_eq!(w.see(RULES).await["replies"], true);
    w
}

#[tokio::test]
async fn members_answers_to_comments_wait_for_a_yes() {
    let w = asking().await;
    w.comment("m1", "asha", "Open on Sunday?", now_ms()).await;
    let item = w.item("m1").await["id"].as_str().unwrap().to_owned();
    let reply = format!("/inbox/{item}/reply");

    let r = w.act(&reply, json!({ "text": "Yes, until 6." })).await;
    let v = &r["item"]["values"];
    assert_eq!(
        (&v["status"], &v["delivery"]),
        (&json!("open"), &json!("asking"))
    );
    assert!(w.h.told(REQUEST).await.is_empty());
    w.bar(&reply, json!({ "text": "Twice" }), BUSY).await;
    let a = w.pending().await.remove(0);
    let v = &a["values"];
    assert_eq!(
        (&v["kind"], &v["inbox"], &v["requestedBy"]),
        (&json!("reply"), &json!(item), &json!("sam@acme.com"))
    );
    let says = v["details"].as_str().unwrap();
    assert!(
        says.contains("Yes, until 6.") && says.contains("Open on Sunday?"),
        "{says}"
    );

    // No: it is open again, and the writer reads why.
    let id = w.asked().await;
    let body = json!({ "decision": "approved" });
    w.bar(&format!("/approvals/{id}/decide"), body, NO).await;
    w.settle(&id, "rejected", "We close at 5").await;
    assert!(w.values("inbox", &item).await["delivery"].is_null());
    let d = w.see(&format!("/inbox/{item}/social")).await;
    assert_eq!(
        (&d["actions"][0]["state"], &d["actions"][0]["error"]),
        (&json!("rejected"), &json!("Not approved: We close at 5"))
    );

    // Taken back by who asked.
    w.act(&reply, json!({ "text": "Until 5." })).await;
    let id = w.asked().await;
    w.act(&format!("/approvals/{id}/withdraw"), json!({})).await;
    assert!(w.pending().await.is_empty());
    w.bar(&format!("/approvals/{id}/withdraw"), json!({}), BAD)
        .await;

    // Yes: it goes out once, in the name of who wrote it.
    w.act(&reply, json!({ "text": "Until 5!" })).await;
    let id = w.asked().await;
    w.settle(&id, "approved", "").await;
    let told = w.h.told(REQUEST).await;
    assert_eq!((told.len(), &told[0]["text"]), (1, &json!("Until 5!")));
    let v = w.values("inbox", &item).await;
    assert_eq!(
        (&v["status"], &v["repliedBy"]),
        (&json!("replied"), &json!("sam@acme.com"))
    );
    w.answer(true, Value::Null).await;
    assert_eq!(w.values("inbox", &item).await["delivery"], "sent");

    // Somebody else took care of the comment meanwhile: the request stays open and says so.
    w.comment("m2", "ben", "And on Monday?", now_ms()).await;
    let item = w.item("m2").await["id"].as_str().unwrap().to_owned();
    let reply = format!("/inbox/{item}/reply");
    w.act(&reply, json!({ "text": "Closed." })).await;
    let id = w.asked().await;
    let spam = json!({ "ids": [item], "status": "spam" });
    w.ok(&w.owner, Method::POST, "/inbox/bulk", Some(spam))
        .await;
    let body = Some(json!({ "decision": "approved" }));
    let path = format!("/approvals/{id}/decide");
    w.refused(&w.owner, Method::POST, &path, body, BUSY).await;
    assert_eq!(w.asked().await, id);

    let path = format!("/approvals/{id}/withdraw");
    w.foreign(Method::POST, &path, json!({})).await;
    let path = "/api/o/other/approvals/rules";
    let eve = w.eve().await;
    let (_, v) = w.h.call(Method::GET, path, None, Some(&eve)).await;
    assert_eq!(v["replies"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn direct_messages_wait_too_and_owners_go_ahead() {
    let w = asking().await;
    w.message("d1", "u1", "Is there a table?", false, now_ms())
        .await;
    let chat = w.see("/chats").await["chats"][0]["id"].clone();
    let path = format!("/chats/{}", chat.as_str().unwrap());
    let say = format!("{path}/send");
    w.act(&say, json!({ "text": "At 8?" })).await;
    let seen = w.see(&path).await;
    assert_eq!(seen["pending"][0]["state"], "asking", "{seen}");
    w.bar(&say, json!({ "text": "Again" }), BUSY).await;
    let a = w.pending().await.remove(0);
    assert_eq!(a["values"]["work"], chat);
    w.settle(a["id"].as_str().unwrap(), "approved", "").await;
    assert_eq!(w.h.told(REQUEST).await[0]["text"], "At 8?");
    w.answer(true, Value::Null).await;

    w.act(&say, json!({ "text": "Or 9?" })).await;
    let id = w.asked().await;
    w.settle(&id, "changes-requested", "Offer 7 as well").await;
    let seen = w.see(&path).await;
    assert_eq!(
        seen["pending"][0]["error"], "Changes wanted: Offer 7 as well",
        "{seen}"
    );

    // An owner answers at once.
    let body = Some(json!({ "text": "7, 8 or 9?" }));
    w.ok(&w.owner, Method::POST, &say, body).await;
    assert!(w.pending().await.is_empty());
    assert_eq!(w.h.told(REQUEST).await.len(), 2);

    // The same for AI clients.
    let mut mcp = w.h.mcp().await;
    let mut args = json!({ "org": ORG });
    let r = mcp.call("get_approval_rules", args.clone()).await.unwrap();
    assert_eq!(r["replies"], true);
    args["reason"] = json!("asked by the owner");
    args["replies"] = json!(false);
    assert!(
        mcp.call("update_approval_rules", args.clone())
            .await
            .is_err()
    );
    args["confirm"] = json!(true);
    let r = mcp.call("update_approval_rules", args).await.unwrap();
    assert_eq!(r["replies"], false);
    w.h.drop().await;
}
