//! The Legal API end to end against MongoDB (`TEST_MONGODB_URI`): a legal team member and an owner sign in with
//! cookies; documents, contracts, policies, acceptances, grievances and appeals go through the routes.

mod check;
mod compliance;
mod content;
mod flows;
mod from_employee;
mod from_hr;
mod groups;
mod policies;
mod public;

use crate::Legal;
use crate::routes::{
    ALREADY_DECIDED, ALREADY_NOTIFIED, CONTRACT_LOCKED, DOCUMENT_LOCKED, MANAGERS_ONLY,
    POLICY_NOT_FOUND, SLUG_TAKEN,
};
use crate::rules::content_hash;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::files;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";

struct World {
    h: Harness,
    /// A member of the legal team.
    nisha: String,
    /// The organization's owner.
    owner: String,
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

    async fn post(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::POST, path, Some(body)).await
    }

    async fn put(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::PUT, path, Some(body)).await
    }

    async fn get(&self, who: &str, path: &str) -> (StatusCode, Value) {
        self.call(who, Method::GET, path, None).await
    }

    /// A signature image as the page uploads it.
    async fn signature(&self) -> Value {
        let f = files::store(
            &self.h.records.db,
            ORG,
            "nisha@acme.com",
            "signature.png",
            "image/png",
            b"\x89PNG",
        )
        .await
        .expect("store");
        json!({ "id": f.id })
    }
}

async fn world() -> World {
    world_with(false).await
}

/// `events`: what the portal tells the others is kept in `_outbox`.
async fn world_with(events: bool) -> World {
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(Legal))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "nisha@acme.com", "member", &["legal"], 1))
        .await;
    h.send(member_event(ORG, "boss@acme.com", "owner", &["legal"], 1))
        .await;
    World {
        h,
        nisha: sso("nisha@acme.com", false),
        owner: sso("boss@acme.com", false),
    }
}

fn sign_body(sig: &Value) -> Value {
    json!({ "fullName": "Nisha Rao", "designation": "Counsel", "initials": "NR", "method": "draw", "signature": sig })
}

#[tokio::test]
async fn documents_are_numbered_versioned_cloned_and_locked_once_signed() {
    let w = world().await;
    let (s, e) = w
        .post(
            &w.nisha,
            "/legal/documents",
            json!({ "title": " ", "category": "business" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["title"], "Document name is required");
    assert_eq!(e["fields"]["documentType"], "Document type is required");

    let (s, doc) = w
        .post(
            &w.nisha,
            "/legal/documents",
            json!({ "title": "Vendor NDA", "documentType": "Non-disclosure agreement", "category": "business", "content": "First" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{doc}");
    assert_eq!(doc["values"]["documentNo"], "DOC-000001");
    assert_eq!(doc["values"]["signingStatus"], "unsigned");
    assert_eq!(doc["values"]["active"], true);
    let id = doc["id"].as_str().unwrap().to_owned();

    // An edit of the wording keeps what it replaced, written down as replaced by the editor.
    let (s, edited) = w
        .put(
            &w.owner,
            &format!("/legal/documents/{id}"),
            json!({ "content": "Second", "version": doc["version"] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{edited}");
    assert_eq!(edited["values"]["versionCount"], 1);
    let (_, versions) = w
        .get(&w.nisha, &format!("/legal/documents/{id}/versions"))
        .await;
    let items = versions["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["values"]["content"], "First");
    assert_eq!(items[0]["values"]["editedBy"], "boss@acme.com");
    assert_eq!(items[0]["values"]["versionNo"], 1);

    // A stale version is refused with the record as it is now.
    let (s, e) = w
        .put(
            &w.nisha,
            &format!("/legal/documents/{id}"),
            json!({ "content": "Third", "version": 1 }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["current"]["values"]["content"], "Second");

    // Saving the same wording adds no version.
    let (_, same) = w
        .put(
            &w.nisha,
            &format!("/legal/documents/{id}"),
            json!({ "content": "Second", "version": edited["version"] }),
        )
        .await;
    assert_eq!(same["values"]["versionCount"], 1);

    let (s, copy) = w
        .post(&w.nisha, &format!("/legal/documents/{id}/clone"), json!({}))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(copy["values"]["title"], "Copy of Vendor NDA");
    assert_eq!(copy["values"]["documentNo"], "DOC-000002");
    assert_eq!(copy["values"]["content"], "Second");
    assert_eq!(copy["values"]["versionCount"], 0);

    // Signing needs every field; once signed nothing changes but the active switch.
    let (s, e) = w
        .post(
            &w.nisha,
            &format!("/legal/sign/documents/{id}"),
            json!({ "method": "draw" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["fullName"], "Full name is required");
    assert_eq!(e["fields"]["signature"], "A signature is required");
    let sig = w.signature().await;
    let (s, signed) = w
        .post(
            &w.nisha,
            &format!("/legal/sign/documents/{id}"),
            sign_body(&sig),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{signed}");
    assert_eq!(signed["values"]["signingStatus"], "signed");
    assert!(signed["values"]["signedAt"].is_string());
    assert_eq!(signed["values"]["signatures"][0]["id"], sig["id"]);
    let list: Value =
        serde_json::from_str(signed["values"]["signatories"].as_str().unwrap()).unwrap();
    assert_eq!(list[0]["email"], "nisha@acme.com");
    assert_eq!(list[0]["designation"], "Counsel");

    let (s, e) = w
        .put(
            &w.nisha,
            &format!("/legal/documents/{id}"),
            json!({ "title": "Changed" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], DOCUMENT_LOCKED);
    let (s, e) = w
        .post(
            &w.nisha,
            &format!("/legal/sign/documents/{id}"),
            sign_body(&sig),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], "This document is already signed.");
    let (s, off) = w
        .post(
            &w.nisha,
            &format!("/legal/documents/{id}/active"),
            json!({ "active": false }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(off["values"]["active"], false);

    // The generic records API cannot touch a signed document (or any document): only these routes write them.
    let generic = format!("/m/documents/{id}");
    let mut forged = off["values"].clone();
    forged["content"] = json!("Forged");
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &generic,
            Some(json!({ "values": forged, "version": off["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.call(&w.owner, Method::DELETE, &generic, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/m/documents",
            Some(json!({ "values": { "title": "Fake", "documentNo": "DOC-000001" } })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Deleting: a member may delete an unsigned document, only an owner or admin a signed one.
    let copy_id = copy["id"].as_str().unwrap();
    let (s, _) = w
        .call(
            &w.nisha,
            Method::DELETE,
            &format!("/legal/delete/documents/{copy_id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w
        .call(
            &w.nisha,
            Method::DELETE,
            &format!("/legal/delete/documents/{id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/legal/delete/documents/{id}?version=1"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "a stale version");
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/legal/delete/documents/{id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    let (s, _) = w
        .post(&w.nisha, "/legal/sign/compliance/x", sign_body(&sig))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_signed_draft_contract_becomes_active_and_locks() {
    let w = world().await;
    let (s, e) = w
        .post(
            &w.nisha,
            "/legal/contracts",
            json!({ "status": "nope", "startDate": "soon" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["title"], "Title is required");
    assert_eq!(e["fields"]["status"], "Unknown contract status");
    assert_eq!(e["fields"]["startDate"], "Invalid date");

    let (s, c) = w
        .post(
            &w.nisha,
            "/legal/contracts",
            json!({ "title": "Office lease", "counterparty": "Landlord LLP", "type": "lease", "value": 120000, "startDate": "2026-01-01", "endDate": "2026-12-31" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    assert_eq!(c["values"]["contractNo"], "CTR-000001");
    assert_eq!(c["values"]["status"], "draft");
    let id = c["id"].as_str().unwrap().to_owned();

    let (s, edited) = w
        .put(
            &w.nisha,
            &format!("/legal/contracts/{id}"),
            json!({ "status": "in-review" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(edited["values"]["status"], "in-review");
    assert_eq!(edited["values"]["counterparty"], "Landlord LLP");
    let (_, back) = w
        .put(
            &w.nisha,
            &format!("/legal/contracts/{id}"),
            json!({ "status": "draft" }),
        )
        .await;
    assert_eq!(back["values"]["status"], "draft");

    let sig = w.signature().await;
    let (s, signed) = w
        .post(
            &w.nisha,
            &format!("/legal/sign/contracts/{id}"),
            sign_body(&sig),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{signed}");
    assert_eq!(signed["values"]["status"], "active");
    assert_eq!(signed["values"]["signingStatus"], "signed");
    let (s, e) = w
        .put(
            &w.nisha,
            &format!("/legal/contracts/{id}"),
            json!({ "title": "x" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], CONTRACT_LOCKED);
    let (s, e) = w
        .post(
            &w.nisha,
            &format!("/legal/sign/contracts/{id}"),
            sign_body(&sig),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], "This contract is already signed.");

    // Archiving is still possible: it takes the contract out of force.
    let (s, archived) = w
        .post(
            &w.nisha,
            &format!("/legal/contracts/{id}/archive"),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(archived["values"]["status"], "archived");
    w.h.drop().await;
}

#[tokio::test]
async fn policies_keep_their_wordings_and_tell_who_accepted() {
    let w = world().await;
    let (s, p) = w
        .post(
            &w.nisha,
            "/legal/policies",
            json!({ "title": "Privacy Policy", "category": "privacy", "status": "published", "content": "v1 wording" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    assert_eq!(p["values"]["slug"], "privacy-policy");
    assert_eq!(p["values"]["policyNo"], "POL-000001");
    assert_eq!(p["values"]["contentHash"], content_hash("v1 wording"));
    assert_eq!(p["values"]["editedBy"], "nisha@acme.com");
    let id = p["id"].as_str().unwrap().to_owned();

    let (s, e) = w
        .post(
            &w.nisha,
            "/legal/policies",
            json!({ "title": "Privacy policy" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["slug"], SLUG_TAKEN);
    let (s, e) = w
        .post(
            &w.nisha,
            "/legal/policies",
            json!({ "title": "Photo consent", "category": "consent", "content": "short" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["content"],
        "Consent text must be at least 20 characters"
    );

    // Two people accept the first wording; accepting it again refreshes, it does not add.
    for who in ["a@x.com", "B@x.com", "a@x.com"] {
        let (s, r) = w
            .post(
                &w.nisha,
                "/legal/acceptances",
                json!({ "email": who, "policyIds": [id], "method": "account" }),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
    }
    let all =
        w.h.records
            .all(ORG, "acceptances", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(all.len(), 2);
    let (_, reach) = w
        .get(&w.nisha, &format!("/legal/policies/{id}/reach"))
        .await;
    assert_eq!(reach["count"], 2);

    // A member may reword, but only an owner or admin may tell everyone.
    let (s, e) = w
        .put(
            &w.nisha,
            &format!("/legal/policies/{id}"),
            json!({ "content": "v2 wording", "notify": true }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(e["error"], MANAGERS_ONLY);
    let (s, r) = w
        .put(
            &w.owner,
            &format!("/legal/policies/{id}"),
            json!({ "content": "v2 wording", "notify": true, "notifySummary": "Clearer wording" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["notified"], 2);
    assert_eq!(r["policy"]["values"]["editedBy"], "boss@acme.com");
    assert_eq!(
        r["policy"]["values"]["lastNotifiedHash"],
        content_hash("v2 wording")
    );
    let notices =
        w.h.records
            .all(ORG, "notices", &serde_json::Map::new())
            .await
            .unwrap();
    let told: Vec<_> = notices
        .iter()
        .filter(|n| n.values["kind"] == "policy")
        .collect();
    assert_eq!(told.len(), 2);
    let words = told[0].values["summary"].as_str().unwrap();
    assert!(words.contains("Clearer wording"), "{words}");
    assert_eq!(told[0].values["status"], "queued");
    let (s, e) = w
        .post(&w.owner, &format!("/legal/policies/{id}/notify"), json!({}))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], ALREADY_NOTIFIED);

    // The history: the first wording, kept with its own author, then the live one.
    let (_, h) = w
        .get(&w.nisha, &format!("/legal/policies/{id}/versions"))
        .await;
    let items = h["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["isCurrent"], true);
    assert_eq!(items[0]["versionNo"], 2);
    assert_eq!(items[1]["content"], "v1 wording");
    assert_eq!(items[1]["editedBy"], "nisha@acme.com");

    // An acceptance of the old wording is outstanding against the new one.
    let a = all.iter().find(|a| a.values["email"] == "a@x.com").unwrap();
    let (s, d) = w
        .get(&w.nisha, &format!("/legal/acceptances/{}/detail", a.id))
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["acceptedVersion"]["versionNo"], 1);
    assert_eq!(d["isCurrent"], false);
    assert_eq!(d["outstanding"][0]["id"], id);
    assert_eq!(d["personAcceptances"].as_array().unwrap().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn only_published_policies_are_accepted_and_consents_need_a_name() {
    let w = world().await;
    let (_, draft) = w
        .post(
            &w.nisha,
            "/legal/policies",
            json!({ "title": "Draft terms", "content": "x" }),
        )
        .await;
    let (s, e) = w
        .post(
            &w.nisha,
            "/legal/acceptances",
            json!({ "email": "a@x.com", "policyIds": [draft["id"]] }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["policyIds"], POLICY_NOT_FOUND);
    let (s, e) = w
        .post(
            &w.nisha,
            "/legal/acceptances",
            json!({ "email": "a@x.com", "policyIds": [], "method": "consent" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["policyIds"],
        "Select at least one policy to accept"
    );
    assert_eq!(
        e["fields"]["signedName"],
        "Type the name the consent is signed with"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_support_ticket_moved_to_grievances_opens_one_grievance() {
    let w = world().await;
    let ticket = |values: Value| {
        let data =
            json!({ "id": "t1", "title": "Refund", "values": values, "changed": ["category"] });
        let kind = "support.tickets.updated";
        Envelope::new(kind, "support", ORG, "agent@acme.com", 1, data)
    };
    let refund = json!({
        "ticketNo": "ST-1A2B3C", "subject": "Refund", "customer": "Ravi", "email": "Ravi@X.com", "phone": "12",
        "category": "grievance", "channel": "web-form", "description": "No refund yet",
    });
    let but = |key: &str, v: Value| {
        let mut other = refund.clone();
        other[key] = v;
        ticket(other)
    };
    // Other categories, a ticket without its number yet, and one nobody can answer open nothing.
    for (key, v) in [
        ("category", json!("billing")),
        ("ticketNo", Value::Null),
        ("email", Value::Null),
    ] {
        w.h.send(but(key, v)).await;
    }
    for _ in 0..2 {
        w.h.send(ticket(refund.clone())).await;
    }
    let second = json!({
        "ticketNo": "ST-9", "subject": "Rude call", "email": "asha@x.com", "phone": "+91 98765 43210",
        "category": "grievance", "channel": "phone",
    });
    w.h.send(ticket(second)).await;

    let rows =
        w.h.records
            .all(ORG, "grievances", &serde_json::Map::new())
            .await
            .unwrap();
    let mut seen: Vec<Value> = rows
        .iter()
        .map(|g| {
            let v = &g.values;
            json!([
                v["grievanceNo"],
                v["supportTicketRef"],
                v["name"],
                v["email"],
                v["phone"],
                v["raisedVia"],
                v["description"],
                v["status"]
            ])
        })
        .collect();
    seen.sort_by_key(ToString::to_string);
    assert_eq!(
        json!(seen),
        json!([
            [
                "GRV-000001",
                "ST-1A2B3C",
                "Ravi",
                "ravi@x.com",
                null,
                "website",
                "No refund yet",
                "received"
            ],
            [
                "GRV-000002",
                "ST-9",
                "asha@x.com",
                "asha@x.com",
                "+91 98765 43210",
                "portal",
                "Rude call",
                "received"
            ],
        ])
    );
    let told =
        w.h.records
            .all(ORG, "notices", &serde_json::Map::new())
            .await
            .unwrap();
    assert!(
        told.iter()
            .any(|n| n.values["policyTitle"] == "We received your grievance GRV-000001")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn grievances_are_logged_and_closed_by_the_officer() {
    let w = world().await;
    let (s, e) = w
        .post(&w.nisha, "/legal/grievances", json!({ "email": "bad" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["name"], "Name is required");
    assert_eq!(e["fields"]["email"], "Enter a valid email address");
    assert_eq!(e["fields"]["phone"], "Phone is required");
    assert_eq!(e["fields"]["description"], "Please describe your grievance");

    let (s, g) = w
        .post(
            &w.nisha,
            "/legal/grievances",
            json!({ "name": "Ravi", "email": "Ravi@X.com", "subject": "Refund", "description": "No refund yet", "raisedVia": "email" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{g}");
    assert_eq!(g["values"]["grievanceNo"], "GRV-000001");
    assert_eq!(g["values"]["status"], "received");
    assert_eq!(g["values"]["email"], "ravi@x.com");
    let id = g["id"].as_str().unwrap().to_owned();

    let (s, e) = w
        .post(
            &w.nisha,
            &format!("/legal/grievances/{id}/status"),
            json!({ "status": "resolved" }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(e["error"], MANAGERS_ONLY);
    let (s, e) = w
        .post(
            &w.owner,
            &format!("/legal/grievances/{id}/status"),
            json!({ "status": "closed" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["status"], "Unknown grievance status");
    let (s, r) = w
        .post(
            &w.owner,
            &format!("/legal/grievances/{id}/status"),
            json!({ "status": "resolved", "resolution": "Refunded" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["handledBy"], "boss@acme.com");
    assert_eq!(r["values"]["resolution"], "Refunded");
    assert!(r["values"]["resolvedAt"].is_string());
    let (_, reopened) = w
        .post(
            &w.owner,
            &format!("/legal/grievances/{id}/status"),
            json!({ "status": "in-review" }),
        )
        .await;
    assert!(reopened["values"]["resolvedAt"].is_null());
    assert_eq!(reopened["values"]["resolution"], "Refunded");
    w.h.drop().await;
}

#[tokio::test]
async fn the_officer_is_one_record_only_managers_change() {
    let w = world().await;
    let (s, o) = w.get(&w.nisha, "/legal/grievance-officer").await;
    assert_eq!(s, StatusCode::OK);
    assert!(o["officer"].is_null());
    let body = json!({ "name": "Meera", "email": "officer@acme.com", "phone": "+91 98765 43210" });
    let (s, _) = w
        .put(&w.nisha, "/legal/grievance-officer", body.clone())
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .put(
            &w.owner,
            "/legal/grievance-officer",
            json!({ "name": "Meera", "phone": "12" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["email"], "Email is required");
    assert_eq!(e["fields"]["phone"], "Enter a valid phone number");
    let (s, first) = w.put(&w.owner, "/legal/grievance-officer", body).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    let (_, second) = w
        .put(
            &w.owner,
            "/legal/grievance-officer",
            json!({ "name": "Meera Iyer", "email": "officer@acme.com", "phone": "9876543210" }),
        )
        .await;
    assert_eq!(second["officer"]["id"], first["officer"]["id"]);
    assert_eq!(second["officer"]["values"]["name"], "Meera Iyer");
    let all =
        w.h.records
            .all(ORG, "grievance-officer", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(all.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn appeals_are_decided_once_and_a_denial_says_why() {
    let w = world().await;
    let (s, e) = w
        .post(
            &w.nisha,
            "/legal/appeals",
            json!({ "appellantEmail": "c@x.com", "action": "deduction", "points": 5 }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["subject"], "Say what is being appealed");
    assert_eq!(e["fields"]["reason"], "Pick a reason for the appeal");
    assert_eq!(e["fields"]["message"], "Tell us why in a few words");
    assert_eq!(e["fields"]["points"], "Only a deduction can be appealed");

    let (s, a) = w
        .post(
            &w.nisha,
            "/legal/appeals",
            json!({ "subject": "Late cancellation", "appellantEmail": "c@x.com", "action": "deduction", "points": -5, "reason": "incorrect", "message": "I cancelled in time" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{a}");
    assert_eq!(a["values"]["appealNo"], "APL-000001");
    assert_eq!(a["values"]["status"], "pending");
    let id = a["id"].as_str().unwrap().to_owned();

    let (s, _) = w
        .post(
            &w.nisha,
            &format!("/legal/appeals/{id}/decide"),
            json!({ "decision": "accept" }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .post(
            &w.owner,
            &format!("/legal/appeals/{id}/decide"),
            json!({ "decision": "deny", "note": " " }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["note"], "Say why the appeal is denied");
    let (s, e) = w
        .post(
            &w.owner,
            &format!("/legal/appeals/{id}/decide"),
            json!({ "decision": "maybe" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["decision"],
        "Choose to accept or deny the appeal"
    );
    let (s, d) = w
        .post(
            &w.owner,
            &format!("/legal/appeals/{id}/decide"),
            json!({ "decision": "deny", "note": "Cancelled after the cut-off" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["values"]["status"], "denied");
    assert_eq!(d["values"]["decidedBy"], "boss@acme.com");
    let (s, e) = w
        .post(
            &w.owner,
            &format!("/legal/appeals/{id}/decide"),
            json!({ "decision": "accept" }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], ALREADY_DECIDED);
    w.h.drop().await;
}

#[tokio::test]
async fn numbers_are_never_reused_after_a_delete() {
    let w = world().await;
    let body = json!({ "name": "R", "email": "r@x.com", "phone": "9876543210", "subject": "S", "description": "D" });
    let (_, first) = w.post(&w.nisha, "/legal/grievances", body.clone()).await;
    // Grievances are written only through the Legal routes; an extension-side delete (soft) keeps the number taken.
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/m/grievances/{}", first["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let deleted =
        w.h.records
            .set_deleted(
                ORG,
                "grievances",
                first["id"].as_str().unwrap(),
                true,
                None,
                &portal_engine::records::Actor::person("boss@acme.com"),
            )
            .await
            .unwrap();
    assert!(matches!(deleted, portal_engine::records::Outcome::Done(_)));
    let (_, second) = w.post(&w.nisha, "/legal/grievances", body).await;
    assert_eq!(second["values"]["grievanceNo"], "GRV-000002");
    w.h.drop().await;
}

#[tokio::test]
async fn people_outside_the_organization_are_refused() {
    let w = world().await;
    let stranger = sso("someone@else.com", false);
    let (s, _) = w.get(&stranger, "/legal/grievance-officer").await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );
    let (s, _) = w
        .post(
            &stranger,
            "/legal/documents",
            json!({ "title": "x", "documentType": "y" }),
        )
        .await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );
    w.h.drop().await;
}
