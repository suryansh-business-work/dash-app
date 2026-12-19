//! What people accept and sign in the Employee portal, and what HR and Employee hear again when they start.

use super::{ORG, World, world_with};
use crate::rules::content_hash;
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::setup::SNAPSHOT_REQUEST;
use portal_engine::testing::{member_event, org_event};
use serde_json::{Value, json};

const NISHA: &str = "nisha@acme.com";
const PAPER: &str = r"^legal\.papers-to-sign\.snapshot$";

impl World {
    /// An event about something a person did, as `source` sends it.
    async fn did(&self, source: &str, org: &str, kind: &str, id: &str, values: &Value) {
        let data = json!({ "id": id, "title": "A paper", "values": values, "changed": [], "source": null });
        self.h
            .send(Envelope::new(kind, source, org, NISHA, 0, data))
            .await;
    }

    async fn accepts(&self, source: &str, org: &str, values: &Value) {
        let kind = "employee.policy-acceptances.created";
        self.did(source, org, kind, "e1", values).await;
    }

    async fn tracks(&self, source: &str, org: &str, id: &str, values: &Value) {
        let kind = "tracker.policy-acceptances.created";
        self.did(source, org, kind, id, values).await;
    }

    async fn signs(&self, org: &str, id: &str, values: &Value) {
        let kind = "employee.paper-signatures.created";
        self.did("employee", org, kind, id, values).await;
    }

    /// A published policy with this wording.
    async fn policy(&self, body: Value) -> String {
        let p = self.make("policies", body).await;
        let id = p["id"].as_str().unwrap().to_owned();
        self.change(&id, json!({ "status": "published" })).await;
        id
    }

    async fn change(&self, policy: &str, set: Value) {
        let path = format!("/legal/policies/{policy}");
        let (s, e) = self.put(&self.owner, &path, set).await;
        assert_eq!(s, StatusCode::OK, "{e}");
    }

    async fn asks(&self, module: &str, id: &str, person: Value) {
        let path = format!("/legal/{module}/{id}/ask");
        let body = json!({ "people": [person] });
        let (s, e) = self.post(&self.owner, &path, body).await;
        assert_eq!(s, StatusCode::CREATED, "{e}");
    }

    /// Why signatures were refused, oldest first.
    async fn refusals(&self) -> Vec<Value> {
        let all = self.queued(r"^legal\.paper-signatures\.refused$").await;
        all.into_iter()
            .map(|e| e.data["values"]["reason"].clone())
            .collect()
    }

    async fn starts(&self, portal: &str) {
        let ev = Envelope::new(SNAPSHOT_REQUEST, portal, "", "", 0, json!({}));
        self.h.send(ev).await;
    }

    async fn forget(&self) {
        let outbox = self.h.records.db.collection::<Document>(OUTBOX);
        outbox.delete_many(doc! {}).await.unwrap();
    }
}

#[tokio::test]
async fn a_policy_accepted_in_the_employee_portal_is_accepted_here() {
    let w = world_with(true).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let id = w
        .policy(json!({ "title": "Leave", "category": "other", "content": "Ask first." }))
        .await;
    w.asks("policies", &id, json!({ "email": NISHA })).await;
    w.asks("policies", &id, json!({ "email": "ravi@x.com" }))
        .await;
    assert!(
        w.queued(PAPER).await.is_empty(),
        "a policy is accepted there by itself"
    );
    let hash = content_hash("Ask first.");
    let yes = json!({ "employee": "Nisha@Acme.com", "policy": id, "revision": null, "contentHash": hash,
        "signedName": "Nisha Rao", "acceptedAt": "2026-01-05T10:00:00Z" });

    // Not from another portal, not of another organization, not a wording nobody wrote, not a policy nobody has.
    w.accepts("crm", ORG, &yes).await;
    w.accepts("employee", "globex", &yes).await;
    for (key, odd) in [
        ("contentHash", "made-up"),
        ("policy", "nope"),
        ("employee", ""),
    ] {
        let mut v = yes.clone();
        v[key] = json!(odd);
        w.accepts("employee", ORG, &v).await;
    }
    assert!(w.all("acceptances").await.is_empty());
    assert_eq!(w.request(NISHA).await.values["status"], "sent");

    for _ in 0..2 {
        w.accepts("employee", ORG, &yes).await;
    }
    let all = w.all("acceptances").await;
    assert_eq!(all.len(), 1, "once");
    let v = &all[0].values;
    assert_eq!(
        json!([
            v["email"],
            v["signedName"],
            v["method"],
            v["surface"],
            v["contentHash"],
            v["acceptedAt"],
            v["policyTitle"]
        ]),
        json!([
            NISHA,
            "Nisha Rao",
            "account",
            "portal",
            hash,
            "2026-01-05T10:00:00Z",
            "Leave"
        ])
    );
    let r = w.request(NISHA).await.values;
    assert_eq!(
        json!([
            r["status"],
            r["method"],
            r["signedName"],
            r["wordingHash"],
            r["userAgent"]
        ]),
        json!(["signed", "accept", "Nisha Rao", hash, "Employee portal"])
    );
    assert_eq!(w.request("ravi@x.com").await.values["status"], "sent");
    assert_eq!(w.emails(NISHA, "receipt").await.len(), 1);
    // Employee hears of it once, and one step further from where it began.
    let told = w.queued(r"^legal\.acceptances\.").await;
    assert_eq!((told.len(), told[0].hops), (1, 1));

    // Accepted by the link first: the acceptance stands, and a request that is still open ends.
    w.h.records
        .coll("signature-requests")
        .update_many(doc! {}, doc! { "$set": { "values.status": "opened" } })
        .await
        .unwrap();
    w.accepts("employee", ORG, &yes).await;
    assert_eq!(w.request(NISHA).await.values["status"], "signed");
    assert_eq!(w.all("acceptances").await[0].version, all[0].version);
    w.h.drop().await;
}

#[tokio::test]
async fn a_policy_agreed_to_before_time_is_tracked_is_accepted_here() {
    let w = world_with(true).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let first = "We record working time.";
    let id = w
        .policy(json!({ "title": "Monitoring", "category": "other", "content": first }))
        .await;
    w.asks("policies", &id, json!({ "email": NISHA })).await;
    let yes = |words: &str| json!({ "employee": NISHA, "policy": id, "revision": "1", "contentHash": content_hash(words), "signedName": "Nisha Rao", "acceptedAt": "2026-01-05T10:00:00Z" });

    // Only the Tracker says what was agreed to there, and only of the organization's own policy and wording.
    w.tracks("employee", ORG, "t1", &yes(first)).await;
    w.accepts("tracker", ORG, &yes(first)).await;
    w.tracks("tracker", "globex", "t2", &yes(first)).await;
    w.tracks("tracker", ORG, "t3", &yes("Made up.")).await;
    assert!(w.all("acceptances").await.is_empty());

    // On two computers, and in the Employee portal as well: once.
    w.tracks("tracker", ORG, "t4", &yes(first)).await;
    w.tracks("tracker", ORG, "t5", &yes(first)).await;
    w.accepts("employee", ORG, &yes(first)).await;
    let all = w.all("acceptances").await;
    assert_eq!(all.len(), 1, "once per person and wording");
    let v = &all[0].values;
    assert_eq!(
        json!([v["email"], v["signedName"], v["policy"], v["contentHash"]]),
        json!([NISHA, "Nisha Rao", id, content_hash(first)])
    );
    let r = w.request(NISHA).await.values;
    assert_eq!(
        json!([r["status"], r["userAgent"]]),
        json!(["signed", "Time Tracker"])
    );

    // Another wording is another yes.
    let second = "We record working time and breaks.";
    w.change(&id, json!({ "content": second })).await;
    w.tracks("tracker", ORG, "t6", &yes(second)).await;
    assert_eq!(w.all("acceptances").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_policy_that_changed_meanwhile_is_accepted_as_it_was_read() {
    let w = world_with(true).await;
    let first = "The first wording of this form.";
    let id = w
        .policy(json!({ "title": "Photos", "category": "consent", "content": first }))
        .await;
    w.change(
        &id,
        json!({ "title": "Pictures", "content": "The second wording of this form." }),
    )
    .await;
    w.asks("policies", &id, json!({ "email": NISHA })).await;
    let yes = json!({ "employee": NISHA, "policy": id, "contentHash": content_hash(first), "signedName": "Nisha Rao",
        "acceptedAt": "2999-01-01T00:00:00Z" });
    w.accepts("employee", ORG, &yes).await;
    let a = &w.all("acceptances").await[0].values;
    assert_eq!(
        json!([
            a["policyTitle"],
            a["method"],
            a["contentHash"],
            a["policyUpdatedAt"]
        ]),
        json!(["Photos", "consent", content_hash(first), null])
    );
    assert!(
        a["acceptedAt"].as_str().unwrap() < "2999",
        "not in the future"
    );
    assert_eq!(
        w.request(NISHA).await.values["status"],
        "sent",
        "the new wording is still to accept"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_contract_is_signed_in_the_employee_portal() {
    let w = world_with(true).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let id = w.contract().await;
    w.asks(
        "contracts",
        &id,
        json!({ "name": "Nisha Rao", "email": NISHA, "designation": "Counsel" }),
    )
    .await;
    w.asks(
        "contracts",
        &id,
        json!({ "name": "Asha", "email": "asha@x.com" }),
    )
    .await;
    let papers = w.queued(PAPER).await;
    assert_eq!(
        papers.len(),
        1,
        "only what one of their own people is asked"
    );
    let (paper, v) = (&papers[0].data["id"], &papers[0].data["values"]);
    assert_eq!(papers[0].org_id, ORG);
    assert_eq!(v["signerEmail"], NISHA);
    assert_eq!(v["paper"]["content"], "<p>Rent is <b>100</b></p>");

    let yes = json!({ "request": paper, "employee": NISHA, "action": "sign", "fingerprint": v["paper"]["fingerprint"],
        "signedName": "Nisha Rao", "designation": "Counsel", "initials": "NR", "agree": true });
    w.signs("globex", "g1", &yes).await;
    for (n, (key, odd)) in [
        ("employee", json!("boss@acme.com")),
        ("fingerprint", json!("old")),
        ("agree", json!(false)),
        ("initials", json!("")),
        ("request", json!("nope")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut v = yes.clone();
        v[key] = odd;
        for _ in 0..2 {
            w.signs(ORG, &format!("s{n}"), &v).await;
        }
    }
    let off = json!({ "settings": { "allowType": false } });
    let (s, e) = w.put(&w.owner, "/legal/settings", off).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    w.signs(ORG, "s8", &yes).await;
    let whys = w.refusals().await;
    let mut once = whys.clone();
    once.dedup();
    assert_eq!(
        once,
        [
            "Signature request not found",
            "The wording changed since you opened it. Read it again first.",
            "Tick the box to sign",
            "Initials are required",
            "Signature request not found",
            "This way of signing is switched off",
        ],
        "{whys:?}"
    );
    let told = w.queued(r"^legal\.paper-signatures\.refused$").await;
    let last = told.last().unwrap();
    assert_eq!(last.data["source"], "employee.paper-signatures:s8");
    assert_eq!(last.data["values"]["employee"], NISHA);
    assert_eq!(w.request(NISHA).await.values["status"], "sent");

    w.put(
        &w.owner,
        "/legal/settings",
        json!({ "settings": { "allowType": true } }),
    )
    .await;
    for _ in 0..2 {
        w.signs(ORG, "s9", &yes).await;
    }
    let r = w.request(NISHA).await.values;
    assert_eq!(
        json!([r["status"], r["method"], r["signedName"], r["userAgent"]]),
        json!(["signed", "type", "Nisha Rao", "Employee portal"])
    );
    let c = w.all("contracts").await[0].values.clone();
    let list: Value = serde_json::from_str(c["signatories"].as_str().unwrap()).unwrap();
    let mine = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["email"] == NISHA);
    let mine = mine.unwrap();
    assert_eq!(
        json!([mine["fullName"], mine["method"], mine["signature"]]),
        json!(["Nisha Rao", "type", null])
    );
    assert!(mine["signedAt"].is_string());
    assert_ne!(c["signingStatus"], "signed", "Asha still signs");
    assert_eq!(
        w.refusals().await.len(),
        whys.len(),
        "the same answer twice is fine"
    );
    let mut no = yes.clone();
    no["action"] = json!("decline");
    w.signs(ORG, "s10", &no).await;
    assert_eq!(
        w.refusals().await.last().unwrap(),
        "You have already answered this request"
    );
    let (s, pdf) = w
        .download(
            &format!("/api/o/{ORG}/legal/contracts/{id}/pdf"),
            Some(&w.nisha),
        )
        .await;
    assert_eq!((s, &pdf[..4]), (StatusCode::OK, &b"%PDF"[..]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_paper_is_declined_there_and_files_are_signed_by_the_link() {
    let w = world_with(true).await;
    let id = w.contract().await;
    let me = json!({ "name": "Nisha Rao", "email": NISHA });
    w.asks("contracts", &id, me.clone()).await;
    let paper = w.queued(PAPER).await[0].data["id"].clone();
    let mut no = json!({ "request": paper, "employee": NISHA, "action": "decline", "reason": " " });
    w.signs(ORG, "d1", &no).await;
    assert_eq!(w.refusals().await, ["Say why, in at most 1000 characters"]);
    no["reason"] = json!("The rent is wrong");
    for _ in 0..2 {
        w.signs(ORG, "d2", &no).await;
    }
    let r = w.request(NISHA).await.values;
    assert_eq!(
        json!([r["status"], r["declineReason"], r["userAgent"]]),
        json!(["declined", "The rent is wrong", "Employee portal"])
    );
    let alerts = w.emails("boss@acme.com", "alert").await;
    assert_eq!(alerts.len(), 1, "whoever asked is told once");

    // A wording in a file is not sent, and not signed there either; neither is a policy.
    let body = json!({ "title": "Scanned", "counterparty": "X", "type": "lease", "content": "See the file." });
    let c = w.make("contracts", body).await["id"].clone();
    w.h.records
        .coll("contracts")
        .update_one(
            doc! { "_id": c.as_str().unwrap() },
            doc! { "$set": { "values.attachment": { "id": "f1", "name": "a.pdf", "size": 10 } } },
        )
        .await
        .unwrap();
    w.asks("contracts", c.as_str().unwrap(), me).await;
    let policy = w
        .policy(json!({ "title": "Leave", "category": "other", "content": "Ask first." }))
        .await;
    assert_eq!(w.queued(PAPER).await.len(), 1);
    let file = w.request(NISHA).await.id;
    w.asks("policies", &policy, json!({ "email": NISHA })).await;
    let all = w.all("signature-requests").await;
    let policy = &all
        .iter()
        .find(|r| r.values["kind"] == "policy")
        .unwrap()
        .id;
    for (id, request) in [("f1", &file), ("f2", policy)] {
        let yes = json!({ "request": request, "employee": NISHA, "action": "sign", "agree": true });
        w.signs(ORG, id, &yes).await;
    }
    assert_eq!(
        w.refusals().await[1..],
        [
            "This paper is a file: sign it with the link in the email",
            "A policy is accepted, not signed"
        ]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_portal_that_starts_hears_what_it_missed() {
    let w = world_with(true).await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    w.h.send(member_event(
        "globex",
        "kim@globex.com",
        "owner",
        &["legal"],
        1,
    ))
    .await;
    let contract = w.contract().await;
    let policy = w
        .policy(json!({ "title": "Leave", "category": "other", "content": "Ask first." }))
        .await;
    w.asks(
        "contracts",
        &contract,
        json!({ "name": "Nisha", "email": NISHA }),
    )
    .await;
    for email in [NISHA, "customer@x.com"] {
        let mine = json!({ "email": email, "policyIds": [policy] });
        w.make("acceptances", mine).await;
    }
    let gone = w
        .policy(json!({ "title": "Old", "category": "other", "content": "Gone." }))
        .await;
    let path = format!("/legal/delete/policies/{gone}");
    let (s, _) = w
        .call(&w.owner, axum::http::Method::DELETE, &path, None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let told = async || {
        let all = w.queued(r"^legal\..*\.snapshot$").await;
        let mut kinds: Vec<String> = all
            .iter()
            .map(|e| {
                assert_eq!((e.org_id.as_str(), e.source.as_str()), (ORG, "legal"));
                e.kind.trim_end_matches(".snapshot")["legal.".len()..].to_owned()
            })
            .collect();
        kinds.sort();
        (kinds, all)
    };
    w.forget().await;
    w.starts("crm").await;
    assert!(told().await.0.is_empty());

    w.starts("hr").await;
    let (kinds, all) = told().await;
    assert_eq!(kinds, ["contracts", "policies", "signature-requests"]);
    let p = all.iter().find(|e| e.kind.contains("policies")).unwrap();
    assert_eq!(
        json!([
            p.data["id"],
            p.data["title"],
            p.data["values"]["content"],
            p.data["values"]["status"]
        ]),
        json!([policy, "Leave", "Ask first.", "published"])
    );

    w.forget().await;
    w.starts("tracker").await;
    let (kinds, mine) = told().await;
    assert_eq!(kinds, ["policies"], "nothing about people");
    assert_eq!(mine[0].data["values"], p.data["values"]);

    w.forget().await;
    for _ in 0..2 {
        w.starts("employee").await;
    }
    let (kinds, again) = told().await;
    assert_eq!(
        kinds,
        [
            "acceptances",
            "papers-to-sign",
            "policies",
            "signature-requests"
        ]
    );
    let a = again.iter().find(|e| e.kind.contains("accept")).unwrap();
    assert_eq!(a.data["values"]["email"], NISHA, "not the customers'");
    // The same news has the same id, so who heard it skips it; a change is news.
    let id = |all: &[Envelope]| {
        let p = all.iter().find(|e| e.kind.contains("policies"));
        p.unwrap().id.clone()
    };
    assert_eq!(id(&all), id(&again));
    w.change(&policy, json!({ "content": "Ask twice." })).await;
    w.forget().await;
    w.starts("hr").await;
    assert_ne!(id(&told().await.1), id(&again));
    w.h.drop().await;
}
