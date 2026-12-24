//! Signing Legal's papers here, and what Legal had before this portal started. Asha is asked; Ravi never sees it.

use crate::desk_tests::{policy, request};
use crate::tests::{ORG, World, world, world_that};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CLASH: StatusCode = StatusCode::CONFLICT;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const ASHA: &str = "asha@acme.com";
const OFFER: &str = "legal.papers-to-sign.snapshot";
const ASKED: &str = "legal.signature-requests.updated";
const ANSWER: &str = "employee.paper-signatures.created";

fn wording(print: &str) -> Value {
    json!({ "signerEmail": "Asha@acme.com", "signerName": "Asha Rao", "designation": "Designer", "paper": {
        "kind": "contracts", "title": "To sign", "number": "CON-7", "facts": [["With", "Acme"]], "file": null,
        "content": format!("<p>Terms {print}</p>"), "fingerprint": print,
        "signatures": [{ "name": "Meera", "designation": "CEO", "signedAt": "2026-12-01T09:00:00Z" },
            { "name": "Asha Rao", "designation": "", "signedAt": null }] } })
}

fn signature(print: &str) -> Value {
    json!({ "fingerprint": print, "signedName": " Asha Rao ", "designation": "Designer", "initials": "AR", "agree": true })
}

impl World {
    /// Legal asks Asha to sign the contract `r2`.
    async fn asked(&self) {
        let r = request("contract", "c1", "sent");
        self.hears("legal.signature-requests.created", "r2", &[], r)
            .await;
        self.hears(OFFER, "r2", &[], wording("f1")).await;
    }

    async fn get(&self, who: &str, path: &str) -> (StatusCode, Value) {
        self.call(who, Method::GET, path, None).await
    }

    async fn listed(&self) -> Value {
        self.see(&self.asha, "/me/policies").await["papers"][0].clone()
    }

    /// Legal could not take the answer with this id.
    async fn not_taken(&self, answer: &str, source: &str) {
        let data = json!({ "id": answer, "title": "To sign", "changed": ["status"],
            "source": format!("employee.paper-signatures:{answer}"),
            "values": { "request": "r2", "employee": ASHA, "status": "refused", "reason": "Typed signatures are off" } });
        let kind = "legal.paper-signatures.refused";
        self.h
            .send(Envelope::new(kind, source, ORG, ASHA, 1, data))
            .await;
    }

    /// The ids of the answers that were sent.
    async fn answers(&self) -> Vec<String> {
        let outbox = self.h.records.db.collection::<Document>("_outbox");
        let sort = doc! { "createdAt": 1 };
        let mut found = outbox
            .find(doc! { "routingKey": ANSWER })
            .sort(sort)
            .await
            .unwrap();
        let mut out = Vec::new();
        while found.advance().await.unwrap() {
            let d = found.deserialize_current().unwrap();
            let ev: Envelope = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
            out.push(ev.data["id"].as_str().unwrap().to_owned());
        }
        out
    }
}

#[tokio::test]
async fn a_paper_is_read_and_signed_by_whom_legal_asked() {
    let w = world_that(true).await;
    w.asked().await;
    assert_eq!(
        (&w.listed().await["here"], &w.listed().await["answer"]),
        (&json!(true), &Value::Null)
    );
    let path = "/me/papers/r2";
    let read = w.see(&w.asha, path).await;
    assert_eq!(
        json!([
            read["content"],
            read["number"],
            read["facts"],
            read["signerName"],
            read["designation"]
        ]),
        json!([
            "<p>Terms f1</p>",
            "CON-7",
            [["With", "Acme"]],
            "Asha Rao",
            "Designer"
        ])
    );
    assert_eq!(read["signatures"][0]["name"], "Meera");

    // Nobody else reads or signs it: not a colleague, not herself in another organization.
    let (sign, no) = (format!("{path}/sign"), format!("{path}/decline"));
    assert_eq!(w.get(&w.ravi, path).await.0, GONE);
    assert_eq!(w.post(&w.ravi, &sign, signature("f1")).await.0, GONE);
    let reason = json!({ "reason": "Not me" });
    assert_eq!(w.post(&w.ravi, &no, reason).await.0, GONE);
    assert_eq!(w.elsewhere(path).await.0, GONE);

    w.refused(
        &w.asha,
        &sign,
        json!({ "fingerprint": "f1" }),
        &["signedName", "designation", "initials", "agree"],
    )
    .await;
    let mut long = signature("f1");
    long["initials"] = json!("ABCDEFGHIJKLM");
    w.refused(&w.asha, &sign, long, &["initials"]).await;
    assert_eq!(w.post(&w.asha, &sign, signature("f0")).await.0, CLASH);
    assert!(w.h.told(ANSWER).await.is_empty());

    let (s, v) = w.post(&w.asha, &sign, signature("f1")).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(
        (&v["answer"]["action"], &v["answer"]["refused"]),
        (&json!("sign"), &Value::Null)
    );
    assert_eq!(w.post(&w.asha, &sign, signature("f1")).await.0, CLASH);
    let told = w.h.told(ANSWER).await;
    let want = json!({ "request": "r2", "employee": ASHA, "action": "sign", "fingerprint": "f1",
        "signedName": "Asha Rao", "designation": "Designer", "initials": "AR", "agree": true });
    assert_eq!(told, [want], "sent once");
    let home = w.see(&w.asha, "/me/home").await;
    assert!(!home["toDo"].to_string().contains("\"paper\""), "{home}");

    // The wording told again does not lose the answer, and Legal closes it.
    w.hears(OFFER, "r2", &[], wording("f1")).await;
    assert_eq!(w.listed().await["answer"]["action"], "sign");
    w.hears(ASKED, "r2", &[], request("contract", "c1", "signed"))
        .await;
    let p = w.listed().await;
    assert_eq!(
        (&p["status"], &p["answer"]),
        (&json!("signed"), &Value::Null)
    );
    assert_eq!(w.get(&w.asha, path).await.0, OK, "to read again");
    assert_eq!(w.post(&w.asha, &sign, signature("f1")).await.0, CLASH);
    w.hears("legal.signature-requests.deleted", "r2", &[], json!({}))
        .await;
    assert_eq!(w.get(&w.asha, path).await.0, GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn legal_says_why_an_answer_was_not_taken() {
    let w = world_that(true).await;
    w.asked().await;
    let sign = "/me/papers/r2/sign";
    w.post(&w.asha, sign, signature("f1")).await;
    let first = w.answers().await.remove(0);
    w.not_taken(&first, "crm").await;
    w.not_taken("another", "legal").await;
    assert_eq!(w.listed().await["answer"]["refused"], Value::Null);
    for _ in 0..2 {
        w.not_taken(&first, "legal").await;
    }
    let p = w.listed().await;
    assert_eq!(p["answer"]["refused"], "Typed signatures are off");
    let told = "Legal could not take your answer on a paper";
    assert_eq!(w.says(ASHA, told).await, 1);
    let home = w.see(&w.asha, "/me/home").await;
    assert_eq!(home["toDo"][0]["kind"], "paper", "it waits again");

    // She answers again; what was refused before says nothing about it.
    let no = "/me/papers/r2/decline";
    w.refused(&w.asha, no, json!({ "reason": " " }), &["reason"])
        .await;
    let long = json!({ "reason": "x".repeat(1001) });
    w.refused(&w.asha, no, long, &["reason"]).await;
    let (s, v) = w
        .post(&w.asha, no, json!({ "reason": "The salary is wrong" }))
        .await;
    assert_eq!((s, &v["answer"]["action"]), (OK, &json!("decline")), "{v}");
    w.not_taken(&first, "legal").await;
    assert_eq!(w.listed().await["answer"]["refused"], Value::Null);
    // Legal never heard of it: after a while she may answer again.
    let texts = w.h.records.db.collection::<Document>("_paper_texts");
    let long_ago = doc! { "$set": { "answer.at": 1_i64 } };
    texts.update_many(doc! {}, long_ago).await.unwrap();
    assert_eq!(w.listed().await["answer"], Value::Null);
    let (s, _) = w.post(&w.asha, sign, signature("f1")).await;
    assert_eq!(s, OK);
    let told = w.h.told(ANSWER).await;
    assert_eq!(
        json!([told[1]["action"], told[1]["reason"], told[1]["request"]]),
        json!(["decline", "The salary is wrong", "r2"])
    );
    w.hears(ASKED, "r2", &[], request("contract", "c1", "declined"))
        .await;
    let (s, v) = w.get(&w.asha, "/me/papers/r2").await;
    assert_eq!(s, GONE, "its wording is gone");
    assert!(v["error"].as_str().unwrap().contains("link in Legal's"));
    w.h.drop().await;
}

#[tokio::test]
async fn only_legal_sends_papers_and_who_left_signs_none() {
    let w = world_that(true).await;
    let data = json!({ "id": "r2", "title": "To sign", "values": wording("f1"), "changed": [], "source": null });
    w.h.send(Envelope::new(OFFER, "crm", ORG, "x@acme.com", 0, data))
        .await;
    let r = request("contract", "c1", "sent");
    w.hears(ASKED, "r2", &[], r).await;
    assert_eq!(w.listed().await["here"], false);
    w.hears(OFFER, "r2", &[], json!({ "signerEmail": ASHA }))
        .await;
    assert_eq!(w.listed().await["here"], false, "nothing to read");
    w.asked().await;
    w.change(("profiles", "email", ASHA), "status", json!("exited"))
        .await;
    let (s, _) = w.post(&w.asha, "/me/papers/r2/sign", signature("f1")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn what_legal_had_before_is_there_and_nobody_is_told() {
    let w = world().await;
    w.change(
        ("work-rules", "name", "default"),
        "staffPolicies",
        json!(["security"]),
    )
    .await;
    w.hears(
        "legal.policies.snapshot",
        "p1",
        &[],
        policy("security", "h1"),
    )
    .await;
    w.hears(
        "legal.signature-requests.snapshot",
        "r2",
        &[],
        request("contract", "c1", "opened"),
    )
    .await;
    w.hears(OFFER, "r2", &[], wording("f1")).await;
    let page = async || w.see(&w.asha, "/me/policies").await;
    let v = page().await;
    assert_eq!(
        (&v["policies"][0]["waits"], &v["papers"][0]["here"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(w.says(ASHA, "To read and sign").await, 0);
    // She accepted it before; HR may tell who works here only later.
    let there = json!({ "email": ASHA, "policy": "p1", "contentHash": "h1", "acceptedAt": "2026-11-02T09:00:00Z" });
    w.hears("legal.acceptances.snapshot", "a1", &[], there)
        .await;
    let v = page().await;
    assert_eq!(v["policies"][0]["waits"], false);
    assert_eq!(v["policies"][0]["acceptedAt"], "2026-11-02T09:00:00Z");
    w.h.drop().await;
}

#[tokio::test]
async fn a_paper_to_read_is_read_and_waits_for_nobody() {
    let w = world_that(true).await;
    let on = "legal.signature-requests.created";
    w.hears(on, "r2", &[], request("contract", "c1", "to-read"))
        .await;
    w.hears(OFFER, "r2", &[], wording("f1")).await;
    assert_eq!(w.says(ASHA, "To read: To sign").await, 1);
    let read = w.see(&w.asha, "/me/papers/r2").await;
    assert_eq!(
        (&read["status"], &read["content"]),
        (&json!("to-read"), &json!("<p>Terms f1</p>"))
    );
    let home = w.see(&w.asha, "/me/home").await;
    assert_eq!(home["toDo"], json!([]));
    let (s, _) = w.post(&w.asha, "/me/papers/r2/sign", signature("f1")).await;
    assert_eq!(s, CLASH);
    // Taken back, it is gone.
    w.hears(ASKED, "r2", &[], request("contract", "c1", "cancelled"))
        .await;
    assert_eq!(w.get(&w.asha, "/me/papers/r2").await.0, GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn ai_apps_read_a_paper_and_never_sign_it() {
    let w = world().await;
    w.ai_for_everyone().await;
    w.asked().await;
    let mut asha = w.h.mcp_as(ORG, ASHA, true).await;
    let read = asha.call("read_paper", json!({ "id": "r2" })).await;
    assert_eq!(read.unwrap()["content"], "<p>Terms f1</p>");
    let tools = asha.tools().await;
    assert!(!tools.iter().any(|t| t.to_string().contains("sign_paper")));
    let mut ravi = w.h.mcp_as(ORG, "ravi@acme.com", true).await;
    let other = ravi.call("read_paper", json!({ "id": "r2" })).await;
    assert!(other.is_err());
    w.h.drop().await;
}
