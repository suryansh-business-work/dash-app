//! What HR asks its people to sign: one request per question, an answer when it cannot be asked, and the way back.

use super::flows::signed_answer;
use super::{ORG, World, world_with};
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::org_event;
use serde_json::{Value, json};

const MEERA: &str = "meera@acme.com";

impl World {
    async fn hr(&self, org: &str, what: &str, id: &str, values: Value) {
        let kind = format!("hr.legal-assignments.{what}");
        let data = json!({ "id": id, "title": "Office lease", "values": values, "changed": [], "source": null });
        self.h
            .send(Envelope::new(&kind, "hr", org, MEERA, 0, data))
            .await;
    }

    /// The events that wait to go out whose kind matches, oldest first.
    pub(super) async fn queued(&self, kind: &str) -> Vec<Envelope> {
        let mut found = self
            .h
            .records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": { "$regex": kind } })
            .sort(doc! { "$natural": 1 })
            .await
            .unwrap();
        let mut out = Vec::new();
        while found.advance().await.unwrap() {
            let d = found.deserialize_current().unwrap();
            out.push(serde_json::from_str(d.get_str("body").unwrap()).unwrap());
        }
        out
    }

    /// What HR hears about requests, oldest first: the event, its source, its status and why.
    async fn told(&self, org: &str) -> Vec<Value> {
        let all = self.queued(r"^legal\.signature-requests\.").await;
        let told = all.iter().filter(|ev| ev.org_id == org).map(|ev| {
            let v = &ev.data["values"];
            let what = ev.kind.rsplit('.').next().unwrap();
            json!([what, ev.data["source"], v["status"], v["declineReason"]])
        });
        told.collect()
    }
}

fn asks(kind: &str, paper: &str, email: &str) -> Value {
    json!({ "kind": kind, "paper": paper, "signerName": "Asha Rao", "signerEmail": email, "designation": null,
        "message": "Before your first day" })
}

#[tokio::test]
async fn a_paper_hr_asks_for_is_signed_here_and_hr_follows_it() {
    let w = world_with(true).await;
    let id = w.contract().await;
    for _ in 0..2 {
        w.hr(ORG, "created", "a1", asks("contract", &id, "asha@x.com"))
            .await;
    }
    let all = w.all("signature-requests").await;
    assert_eq!(all.len(), 1, "the same question twice is one request");
    assert_eq!(all[0].source.as_deref(), Some("hr.legal-assignments:a1"));
    let v = &all[0].values;
    assert_eq!(
        json!([
            v["title"],
            v["contract"],
            v["signerName"],
            v["message"],
            v["status"],
            all[0].created_by
        ]),
        json!([
            "Office lease",
            id,
            "Asha Rao",
            "Before your first day",
            "sent",
            MEERA
        ])
    );
    let mails = w.emails("asha@x.com", "signature").await;
    assert_eq!(mails.len(), 1);
    assert!(
        mails[0].1.contains("Before your first day"),
        "{}",
        mails[0].1
    );

    let token = w.token("asha@x.com", "signature").await;
    let (_, page) = w.h.get(&format!("/api/t/{token}")).await;
    let print = &page["page"]["paper"]["fingerprint"];
    let (s, r) = w.answer(&token, signed_answer(print)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let source = "hr.legal-assignments:a1";
    assert_eq!(
        w.told(ORG).await,
        [
            json!(["created", source, "sent", null]),
            json!(["updated", source, "opened", null]),
            json!(["updated", source, "signed", null]),
        ]
    );
    // What was signed stays signed, and a question whose request was deleted is not asked again.
    w.hr(ORG, "updated", "a1", json!({ "status": "withdrawn" }))
        .await;
    let signed = w.request("asha@x.com").await;
    assert_eq!(signed.values["status"], "signed");
    w.h.records
        .coll("signature-requests")
        .update_one(
            doc! { "_id": &signed.id },
            doc! { "$set": { "deletedAt": mongodb::bson::DateTime::now() } },
        )
        .await
        .unwrap();
    w.hr(ORG, "created", "a1", asks("contract", &id, "asha@x.com"))
        .await;
    assert!(w.all("signature-requests").await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn a_paper_to_read_is_never_signed_and_is_taken_back() {
    let w = world_with(true).await;
    let id = w.contract().await;
    let mut read = asks("contract", &id, "nisha@acme.com");
    read["readOnly"] = json!(true);
    w.hr(ORG, "created", "a1", read.clone()).await;
    w.hr(ORG, "created", "a2", read).await;
    let told = w.told(ORG).await;
    assert_eq!(told[0][2], "to-read");
    assert_eq!(told[1][3], "This person has it to read already");
    let contract = async || w.all("contracts").await[0].clone();
    assert_eq!(
        contract().await.values["status"],
        "draft",
        "nothing is locked"
    );

    let mails = w.emails("nisha@acme.com", "signature").await;
    assert_eq!(mails.len(), 1);
    assert!(
        mails[0].1.contains("asks you to read “Office lease”"),
        "{}",
        mails[0].1
    );
    let token = w.token("nisha@acme.com", "signature").await;
    let at = format!("/api/t/{token}");
    let (_, page) = w.h.get(&at).await;
    assert_eq!(page["page"]["status"], "to-read");
    let print = &page["page"]["paper"]["fingerprint"];
    let (s, _) = w.answer(&token, signed_answer(print)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let reader = w.request("nisha@acme.com").await;
    assert!(reader.values["openedAt"].is_string());
    let remind = format!("/legal/signature-requests/{}/remind", reader.id);
    let (s, _) = w.post(&w.nisha, &remind, json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // A member reads it on the Employee portal too, each new wording again.
    let offers = async || w.queued(r"^legal\.papers-to-sign\.").await;
    assert_eq!(offers().await.len(), 1);
    let edit = json!({ "title": "Office lease", "counterparty": "Landlord LLP", "type": "lease", "content": "New words" });
    let (s, v) = w
        .put(&w.nisha, &format!("/legal/contracts/{id}"), edit)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let sent = offers().await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].data["values"]["paper"]["content"], "New words");

    // Stopping to sign takes nothing from a reader; HR does.
    let (s, _) = w
        .post(
            &w.owner,
            &format!("/legal/contracts/{id}/signing/stop"),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.h.get(&at).await.0, StatusCode::OK);
    w.hr(ORG, "updated", "a1", json!({ "status": "cancelled" }))
        .await;
    assert_eq!(w.h.get(&at).await.0, StatusCode::GONE);

    let ask = format!("/legal/contracts/{id}/ask");
    let who = json!({ "people": [{ "name": "Ravi", "email": "ravi@x.com" }], "readOnly": true });
    assert_eq!(
        w.post(&w.nisha, &ask, who.clone()).await.0,
        StatusCode::CREATED
    );
    let (_, again) = w.post(&w.nisha, &ask, who.clone()).await;
    assert_eq!((&again["asked"], &again["skipped"]), (&json!(0), &json!(1)));
    let (s, _) = w.post(&w.owner, "/legal/policies/none/ask", who).await;
    assert_ne!(s, StatusCode::CREATED);
    w.h.drop().await;
}

#[tokio::test]
async fn what_hr_takes_back_can_no_longer_be_signed() {
    let w = world_with(true).await;
    let id = w.contract().await;
    for (ask, email) in [("a1", "asha@x.com"), ("a2", "ravi@x.com")] {
        w.hr(ORG, "created", ask, asks("contract", &id, email))
            .await;
    }
    let token = w.token("asha@x.com", "signature").await;
    // Any other news about it, and news of another organization, change nothing.
    w.hr(ORG, "updated", "a1", json!({ "status": "asked" }))
        .await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    w.hr("globex", "updated", "a1", json!({ "status": "withdrawn" }))
        .await;
    assert_eq!(w.request("asha@x.com").await.values["status"], "sent");

    let back = json!({ "status": "cancelled" });
    for _ in 0..2 {
        w.hr(ORG, "updated", "a1", back.clone()).await;
    }
    assert_eq!(w.request("asha@x.com").await.values["status"], "cancelled");
    let (s, _) = w.h.get(&format!("/api/t/{token}")).await;
    assert_eq!(s, StatusCode::GONE);
    let status = || async { w.all("contracts").await[0].values["status"].clone() };
    assert_eq!(status().await, "sent-for-signature", "Ravi still signs");
    w.hr(ORG, "updated", "a2", json!({ "status": "withdrawn" }))
        .await;
    assert_eq!(status().await, "draft");
    w.hr(ORG, "updated", "unknown", json!({ "status": "withdrawn" }))
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn hr_hears_why_a_paper_cannot_be_asked() {
    let w = world_with(true).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let id = w.contract().await;
    let draft = w
        .make(
            "policies",
            json!({ "title": "Leave", "category": "other", "content": "Ask first" }),
        )
        .await;
    let draft = draft["id"].as_str().unwrap().to_owned();
    let old = w
        .make("documents", json!({ "title": "Old rules", "documentType": "Rules", "category": "business", "content": "Old" }))
        .await;
    let path = format!("/legal/documents/{}/active", old["id"].as_str().unwrap());
    let off = json!({ "active": false, "version": old["version"] });
    let (s, _) = w.post(&w.nisha, &path, off).await;
    assert_eq!(s, StatusCode::OK);
    let old = old["id"].as_str().unwrap().to_owned();
    // A paper of another organization is none of theirs.
    w.hr(
        "globex",
        "created",
        "g1",
        asks("contract", &id, "asha@x.com"),
    )
    .await;
    assert_eq!(
        w.told("globex").await,
        [json!([
            "refused",
            "hr.legal-assignments:g1",
            "cancelled",
            "Contract not found"
        ])]
    );
    assert!(w.all("signature-requests").await.is_empty());

    w.hr(ORG, "created", "a1", asks("contract", &id, "asha@x.com"))
        .await;
    w.hr(ORG, "created", "a2", asks("contract", &id, "asha@x.com"))
        .await;
    w.hr(ORG, "created", "a3", asks("policy", &draft, "asha@x.com"))
        .await;
    w.hr(ORG, "created", "a4", asks("letter", &id, "asha@x.com"))
        .await;
    w.hr(ORG, "created", "a6", asks("document", &old, "asha@x.com"))
        .await;
    w.hr(ORG, "created", "a5", asks("contract", &id, "nobody"))
        .await;
    let told = w.told(ORG).await;
    let whys: Vec<&Value> = told
        .iter()
        .filter(|t| t[0] == "refused")
        .map(|t| &t[3])
        .collect();
    assert_eq!(
        whys,
        [
            "This person has already been asked",
            "Publish the policy before asking people to accept it",
            "This cannot be signed",
            "This paper is no longer in use",
            "Enter a valid email address",
        ]
    );
    assert_eq!(w.all("signature-requests").await.len(), 1);
    w.h.drop().await;
}
