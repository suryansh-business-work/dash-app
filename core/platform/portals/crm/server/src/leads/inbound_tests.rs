//! Incoming emails and website forms end to end against MongoDB (`TEST_MONGODB_URI`).

use super::detail_tests::{DEFINITION, ORG};
use crate::Crm;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

struct World {
    h: Harness,
    owner: String,
    member: String,
}

async fn world() -> World {
    let ext = Crm::new("http://127.0.0.1:9/dns-query");
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(ext))).await;
    for org in [ORG, "other"] {
        h.send(org_event(org, 1, org)).await;
    }
    h.send(member_event(ORG, "owner@acme.com", "owner", &["crm"], 1))
        .await;
    h.send(member_event(ORG, "sam@acme.com", "member", &["crm"], 2))
        .await;
    World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("sam@acme.com", false),
    }
}

impl World {
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}{path}");
        self.h.call(method, &path, body, Some(&self.owner)).await
    }

    async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(method, path, body).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    async fn lead(&self, name: &str, more: Value) -> String {
        let mut values = json!({ "name": name, "leadType": "business" });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        let body = Some(json!({ "values": values }));
        let v = self.ok(Method::POST, "/crm/leads", body).await;
        v["lead"]["id"].as_str().unwrap().to_owned()
    }

    async fn leads(&self) -> Vec<Value> {
        let v = self.ok(Method::GET, "/crm/leads", None).await;
        v["items"].as_array().unwrap().clone()
    }

    async fn log(&self, lead: &str) -> Vec<Value> {
        let path = format!("/crm/comms?lead={lead}&direction=inbound");
        let v = self.ok(Method::GET, &path, None).await;
        v["items"].as_array().unwrap().clone()
    }

    async fn mail(&self, id: &str, more: Value) {
        let mut values = json!({
            "channel": "email", "mailbox": "Hello@Acme.com", "from": "Asha@Blue.in", "name": "Asha",
            "to": ["hello@acme.com"], "subject": "Lunch", "text": "Can you do 40 lunches?",
            "messageId": format!("<{id}@blue.in>"), "automated": false, "at": "2026-12-10T10:00:00Z",
        });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        let data = json!({ "id": id, "title": "Lunch", "values": values });
        let kind = super::inbound::MAIL_EVENT;
        self.h
            .send(Envelope::new(kind, "integrations", ORG, "system", 0, data))
            .await;
    }

    async fn bytes(&self, path: &str) -> (StatusCode, Vec<u8>) {
        let sent = self
            .h
            .raw(Method::GET, path, axum::body::Body::empty(), None, None);
        let r = sent.await;
        let status = r.status();
        let bytes = axum::body::to_bytes(r.into_body(), 100_000).await.unwrap();
        (status, bytes.to_vec())
    }

    async fn form(&self, what: &str, id: &str, values: Value) {
        let kind = format!("marketing.website-leads.{what}");
        let data = json!({ "id": id, "title": "Asha", "values": values });
        self.h
            .send(Envelope::new(&kind, "marketing", ORG, "system", 0, data))
            .await;
    }
}

#[tokio::test]
async fn a_known_persons_email_goes_to_their_leads_log_once() {
    let w = world().await;
    let rows = json!([{ "name": "Ravi", "email": "ravi@blue.in" }, { "name": "Asha", "email": "asha@blue.in" }]);
    let id = w.lead("Blue Cafe", json!({ "contacts": rows })).await;
    // Nearly the same address is somebody else.
    let near = json!([{ "name": "Other", "email": "asha@blue.in.example" }]);
    let other = w.lead("Other Cafe", json!({ "contacts": near })).await;
    let files = json!([{ "name": "menu.pdf", "type": "application/pdf", "size": 9 }]);
    w.mail("m1", json!({ "attachments": files })).await;
    // The same email again, seen by a second mailbox.
    w.mail(
        "m2",
        json!({ "messageId": "<m1@blue.in>", "mailbox": "sales@acme.com" }),
    )
    .await;
    let log = w.log(&id).await;
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0]["status"], "RECEIVED");
    assert_eq!(log[0]["direction"], "INBOUND");
    assert_eq!(log[0]["contactName"], "Asha");
    assert_eq!(log[0]["contactValue"], "asha@blue.in");
    assert_eq!(log[0]["body"], "Can you do 40 lunches?");
    assert_eq!(log[0]["attachments"], json!(["menu.pdf"]));
    assert!(
        log[0]["createdAt"]
            .as_str()
            .unwrap()
            .starts_with("2026-12-10T10")
    );
    assert!(w.log(&other).await.is_empty());
    let view = w
        .ok(Method::GET, &format!("/crm/leads/{id}/view"), None)
        .await;
    assert_eq!(view["counts"]["communications"], 1);

    // Automatic replies, bounces, colleagues, the inbox itself and broken senders leave no trace.
    w.mail("m3", json!({ "automated": true })).await;
    w.mail("m4", json!({ "from": "sam@acme.com" })).await;
    w.mail("m5", json!({ "from": "hello@acme.com" })).await;
    w.mail("m6", json!({ "from": "nobody" })).await;
    // A stranger is no lead until somebody says so.
    w.mail("m7", json!({ "from": "new@else.in" })).await;
    assert_eq!(w.leads().await.len(), 2);
    let all = w.ok(Method::GET, "/crm/comms", None).await;
    assert_eq!(all["total"], 1, "{all}");
    // No message id and a clock ahead of ours.
    w.mail(
        "m8",
        json!({ "messageId": "", "at": "2999-01-01T00:00:00Z" }),
    )
    .await;
    let log = w.log(&id).await;
    assert_eq!(log.len(), 2);
    assert!(!log[0]["createdAt"].as_str().unwrap().starts_with("2999"));
    w.h.send(Envelope::new(
        super::inbound::MAIL_EVENT,
        "integrations",
        ORG,
        "system",
        0,
        json!({ "id": "m9" }),
    ))
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_contacts_email_goes_to_their_companys_lead_and_moves_last_contacted() {
    let w = world().await;
    let contact = |name: &str, email: &str, company: &str| {
        let values = json!({ "name": name, "email": email, "company": company, "lastContacted": "2026-12-01" });
        json!({ "values": values })
    };
    let path = "/m/contacts";
    let asha = w
        .ok(
            Method::POST,
            path,
            Some(contact("Asha Rao", "asha@blue.in", "blue cafe")),
        )
        .await;
    w.ok(
        Method::POST,
        path,
        Some(contact("Zed", "zed@alone.in", "Alone")),
    )
    .await;
    let id = w
        .lead("Lunch deal", json!({ "company": "Blue Cafe" }))
        .await;
    w.mail("m1", json!({ "name": "" })).await;
    let log = w.log(&id).await;
    assert_eq!(log.len(), 1);
    assert_eq!(log[0]["contactName"], "Asha Rao");
    let record = asha["id"]
        .as_str()
        .or(asha["record"]["id"].as_str())
        .unwrap();
    assert_eq!(log[0]["contact"], record);
    let read = |v: Value| {
        let values = if v["values"].is_object() {
            &v["values"]
        } else {
            &v["record"]["values"]
        };
        values["lastContacted"].as_str().unwrap().to_owned()
    };
    let one = format!("{path}/{record}");
    assert_eq!(read(w.ok(Method::GET, &one, None).await), "2026-12-10");
    // An older email does not move it back.
    w.mail("m2", json!({ "at": "2026-11-10T10:00:00Z" })).await;
    assert_eq!(read(w.ok(Method::GET, &one, None).await), "2026-12-10");
    // A contact whose company has no lead: the CRM's log has the email.
    w.mail("m3", json!({ "from": "zed@alone.in" })).await;
    let all = w
        .ok(Method::GET, "/crm/comms?search=zed@alone.in", None)
        .await;
    assert_eq!(all["total"], 1);
    assert_eq!(all["items"][0]["lead"], "");
    assert_eq!(w.leads().await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_stranger_becomes_a_lead_only_for_the_inboxes_chosen() {
    let w = world().await;
    let path = "/crm/settings/incoming-mail";
    w.mail("m1", json!({})).await;
    let v = w.ok(Method::GET, path, None).await;
    assert_eq!(v["leadInboxes"], json!([]));
    assert_eq!(v["inboxes"], json!(["hello@acme.com"]));
    assert_eq!(v["canManage"], true);
    assert!(w.leads().await.is_empty());

    let full = format!("/api/o/{ORG}{path}");
    let body = json!({ "leadInboxes": ["hello@acme.com"], "revision": 0 });
    let (s, _) =
        w.h.call(Method::PUT, &full, Some(body.clone()), Some(&w.member))
            .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, seen) = w.h.call(Method::GET, &full, None, Some(&w.member)).await;
    assert_eq!(seen["canManage"], false);
    let (s, e) = w
        .call(
            Method::PUT,
            path,
            Some(json!({ "leadInboxes": ["hello"], "revision": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["leadInboxes"], "hello is no email address");
    let many: Vec<String> = (0..21).map(|i| format!("a{i}@acme.com")).collect();
    let (s, _) = w
        .call(
            Method::PUT,
            path,
            Some(json!({ "leadInboxes": many, "revision": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let twice = json!({ "leadInboxes": [" Hello@Acme.com", "hello@acme.com", ""], "revision": 0 });
    let v = w.ok(Method::PUT, path, Some(twice)).await;
    assert_eq!(v["leadInboxes"], json!(["hello@acme.com"]));
    let (s, _) = w.call(Method::PUT, path, Some(body)).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let args = |inboxes: Value| json!({ "org": ORG, "lead_inboxes": inboxes, "leadInboxes": inboxes, "revision": 1, "reason": "Test", "confirm": true });
    let access = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    w.h.send(Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "",
        "",
        0,
        access,
    ))
    .await;
    let mut member = w.h.mcp_as(ORG, "sam@acme.com", true).await;
    let refused = member.call("crm_save_incoming_mail", args(json!([]))).await;
    assert!(refused.is_err());
    let mut mcp = w.h.mcp().await;
    let saved = mcp
        .call("crm_save_incoming_mail", args(json!(["hello@acme.com"])))
        .await
        .unwrap();
    assert_eq!(saved["revision"], 2);
    let read = mcp
        .call("crm_get_incoming_mail", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(read["leadInboxes"], json!(["hello@acme.com"]));

    w.mail("m2", json!({ "name": "", "mailbox": "sales@acme.com" }))
        .await;
    assert!(w.leads().await.is_empty(), "another inbox");
    w.mail("m3", json!({ "name": "" })).await;
    w.mail("m4", json!({ "subject": "Again" })).await;
    let leads = w.leads().await;
    assert_eq!(leads.len(), 1, "{leads:?}");
    let values = &leads[0]["values"];
    assert_eq!(values["name"], "asha@blue.in");
    assert_eq!(values["email"], "asha@blue.in");
    assert_eq!(values["leadSource"], "other");
    assert_eq!(w.log(leads[0]["id"].as_str().unwrap()).await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_website_form_becomes_a_lead_without_doubling_one() {
    let w = world().await;
    let sent = json!({ "name": "Asha Rao", "email": "Asha@Blue.in", "phone": "+91 98765 43210", "message": "40 lunches", "campaign": "c1", "campaignName": "Diwali", "page": "/menu" });
    w.form("created", "l1", sent.clone()).await;
    w.form("created", "l1", sent.clone()).await;
    w.form("updated", "l1", sent).await;
    w.form("created", "l2", json!({ "email": "broken" })).await;
    let leads = w.leads().await;
    assert_eq!(leads.len(), 1, "{leads:?}");
    let values = &leads[0]["values"];
    assert_eq!(values["name"], "Asha Rao");
    assert_eq!(values["leadSource"], "website");
    assert_eq!(values["phone"], "+91 98765 43210");
    assert!(values["notes"].as_str().unwrap().contains("40 lunches"));
    let path = format!(
        "/crm/leads/{}/form-responses",
        leads[0]["id"].as_str().unwrap()
    );
    let got = w.ok(Method::GET, &path, None).await;
    assert_eq!(got["responses"].as_array().unwrap().len(), 1);
    assert_eq!(got["responses"][0]["subject"], "Diwali");
    assert_eq!(got["responses"][0]["pageUrl"], "/menu");
    // Somebody with a phone number another lead has, and one that is no phone number: both are kept.
    let same = json!({ "name": "B", "email": "b@blue.in", "phone": "+91 98765 43210", "campaignName": "Diwali" });
    w.form("created", "l3", same).await;
    let odd = json!({ "name": "Chen", "email": "chen@blue.in", "phone": "call me", "campaignName": "Diwali" });
    w.form("created", "l4", odd).await;
    let leads = w.leads().await;
    assert_eq!(leads.len(), 3);
    let with = |email: &str| {
        let l = leads.iter().find(|l| l["values"]["email"] == email);
        l.unwrap()["values"].clone()
    };
    assert_eq!(with("b@blue.in")["name"], "b@blue.in");
    assert_eq!(with("b@blue.in")["phone"], "+91 98765 43210");
    assert!(with("chen@blue.in")["phone"].is_null());
    // Marketing removed the person: what they wrote goes, the lead stays.
    w.form("deleted", "l1", json!({})).await;
    let got = w.ok(Method::GET, &path, None).await;
    assert_eq!(got["responses"], json!([]));
    assert_eq!(w.leads().await.len(), 3);
    w.h.drop().await;
}

impl World {
    async fn chat(&self, org: &str, id: &str, more: Value) {
        let mut values = json!({
            "name": "Asha Rao", "email": "Asha@Blue.in", "phone": null, "company": "Blue Cafe", "city": "Pune", "contact": "m1",
            "network": "instagram", "handle": "@asha.eats", "need": "40 lunches on Friday", "score": 82, "lead": "hot", "assignee": "sam@acme.com",
        });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        let data = json!({ "id": id, "title": "Asha Rao", "values": values, "changed": [], "source": null });
        let kind = super::chats::EVENT;
        let by = "mo@acme.com";
        self.h
            .send(Envelope::new(kind, "marketing", org, by, 0, data))
            .await;
    }

    async fn passed(&self, lead: &str) -> Value {
        let path = format!("/crm/leads/{lead}/social");
        self.ok(Method::GET, &path, None).await["passedOn"].clone()
    }
}

#[tokio::test]
async fn a_chat_marketing_passed_on_is_one_lead() {
    let w = world().await;
    w.chat(ORG, "c1", json!({})).await;
    w.chat(ORG, "c1", json!({ "score": 90 })).await;
    let leads = w.leads().await;
    assert_eq!(leads.len(), 1, "{leads:?}");
    let v = &leads[0]["values"];
    for (k, want) in [
        ("name", "Asha Rao"),
        ("email", "asha@blue.in"),
        ("company", "Blue Cafe"),
        ("city", "Pune"),
        ("leadSource", "instagram"),
        ("platform", "instagram"),
        ("priority", "high"),
        ("assignee", "sam@acme.com"),
        (
            "notes",
            "From a chat on Instagram (@asha.eats).\n40 lunches on Friday",
        ),
    ] {
        assert_eq!(v[k], want, "{k}: {v}");
    }
    let id = leads[0]["id"].as_str().unwrap();
    let passed = w.passed(id).await;
    assert_eq!(passed.as_array().unwrap().len(), 1);
    assert_eq!(passed[0]["score"], 90);
    assert_eq!(passed[0]["interest"], "hot");
    assert_eq!(passed[0]["by"], "mo@acme.com");
    let view = format!("/crm/leads/{id}/view");
    let view = w.ok(Method::GET, &view, None).await;
    assert_eq!(view["counts"]["chats"], 1, "{}", view["counts"]);

    // Another chat of the same person belongs to the same lead.
    let x = json!({ "network": "x", "handle": "asha", "email": " ASHA@blue.in ", "score": 30, "lead": "cold" });
    w.chat(ORG, "c2", x).await;
    assert_eq!(w.leads().await.len(), 1);
    let passed = w.passed(id).await;
    assert_eq!(passed[0]["network"], "x");
    assert_eq!(passed.as_array().unwrap().len(), 2);
    // Somebody deleted the lead: its chat does not bring it back.
    let version = w.leads().await[0]["version"].clone();
    let path = format!("/crm/leads/{id}/form?version={version}");
    w.ok(Method::DELETE, &path, None).await;
    w.chat(ORG, "c1", json!({})).await;
    assert!(w.leads().await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn a_chat_finds_the_lead_with_the_same_phone() {
    let w = world().await;
    let row = json!([{ "name": "Ravi", "phone": "+91 98765 43210" }]);
    let ravi = w
        .lead(
            "Ravi Cafe",
            json!({ "contacts": row, "leadSource": "referral" }),
        )
        .await;
    let number = json!({ "name": "Ravi", "email": null, "phone": "(98765) 43210", "score": null, "lead": "warm", "need": "" });
    w.chat(ORG, "c1", number).await;
    let leads = w.leads().await;
    assert_eq!(leads.len(), 1, "{leads:?}");
    // Where the lead came from first stays; the chat says where this came from.
    assert_eq!(leads[0]["values"]["leadSource"], "referral");
    let passed = w.passed(&ravi).await;
    assert_eq!(passed[0]["network"], "instagram");
    assert!(passed[0]["score"].is_null());
    // Their messages are found by the chat's handle, which the lead itself does not have.
    let dm = json!({ "kind": "dm", "message": "Hello", "network": "instagram", "author": "Ravi", "authorHandle": "asha.eats" });
    let data = json!({ "id": "i1", "values": dm });
    w.h.send(Envelope::new(
        "marketing.inbox.created",
        "marketing",
        ORG,
        "",
        0,
        data,
    ))
    .await;
    let path = format!("/crm/leads/{ravi}/social");
    let social = w.ok(Method::GET, &path, None).await;
    assert_eq!(social["threads"][0]["matchedOn"], json!(["HANDLE"]));

    // Nobody to call or write to is no lead; a new number is one, also without a name and on a network we do not know.
    w.chat(ORG, "c3", json!({ "email": "", "phone": "12" }))
        .await;
    let new = json!({ "name": "", "email": null, "phone": "040.2233.4455", "network": "mastodon", "handle": "", "lead": "cold", "assignee": "gone@acme.com" });
    w.chat(ORG, "c4", new).await;
    let leads = w.leads().await;
    assert_eq!(leads.len(), 2);
    let new = leads.iter().find(|l| l["id"] != ravi.as_str()).unwrap();
    let v = &new["values"];
    assert_eq!(v["name"], "04022334455");
    assert_eq!(v["phone"], "04022334455");
    assert_eq!(v["leadSource"], "social");
    assert_eq!(v["priority"], "low");
    assert_eq!(v["notes"], "From a chat.\n40 lunches on Friday");
    assert!(v["assignee"].is_null() && v["platform"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn another_organizations_chats_stay_theirs() {
    let w = world().await;
    w.chat("other", "c1", json!({})).await;
    assert!(w.leads().await.is_empty());
    // The same chat id and person here is a lead of its own.
    w.chat(ORG, "c1", json!({ "need": "Ours" })).await;
    let leads = w.leads().await;
    assert_eq!(leads.len(), 1);
    let passed = w.passed(leads[0]["id"].as_str().unwrap()).await;
    assert_eq!(passed.as_array().unwrap().len(), 1);
    assert_eq!(passed[0]["need"], "Ours");
    let theirs = member_event("other", "olga@other.com", "owner", &["crm"], 1);
    w.h.send(theirs).await;
    let olga = sso("olga@other.com", false);
    let (_, list) =
        w.h.call(Method::GET, "/api/o/other/crm/leads", None, Some(&olga))
            .await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
    let path = format!(
        "/api/o/other/crm/leads/{}/social",
        leads[0]["id"].as_str().unwrap()
    );
    let (s, _) = w.h.call(Method::GET, &path, None, Some(&olga)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // An event without a chat or values says nothing.
    for data in [json!({}), json!({ "id": "c9" })] {
        w.h.send(Envelope::new(
            super::chats::EVENT,
            "marketing",
            ORG,
            "",
            0,
            data,
        ))
        .await;
    }
    assert_eq!(w.leads().await.len(), 1);
    w.h.drop().await;
}

impl World {
    async fn joined(&self, org: &str, email: &str, application: &str) {
        let values = json!({ "partner": "p1", "name": "Blue Cafe", "contactName": "Asha", "email": email, "phone": "", "kind": "venue", "application": application, "joinedAt": "2026-12-19T10:00:00Z" });
        let data = json!({ "id": "p1", "title": "Blue Cafe", "values": values });
        let kind = super::joined::EVENT;
        self.h
            .send(Envelope::new(kind, "admin", org, "boss@acme.com", 0, data))
            .await;
    }

    async fn one(&self, lead: &str) -> Value {
        let path = format!("/crm/leads/{lead}/view");
        self.ok(Method::GET, &path, None).await
    }
}

/// Blue Cafe and Red Cafe, Red's status route and the stages it may move to.
async fn two_leads(w: &World) -> (String, String, String, Vec<Value>) {
    let row = |email: &str| json!({ "contacts": [{ "name": "Asha", "email": email }] });
    let blue = w.lead("Blue Cafe", row("asha@blue.in")).await;
    let red = w.lead("Red Cafe", row("ravi@red.in")).await;
    let path = format!("/crm/leads/{red}/status");
    let stages = w.ok(Method::GET, &path, None).await["stages"]
        .as_array()
        .unwrap()
        .clone();
    (blue, red, path, stages)
}

/// The key of the stage that ends in `outcome`.
fn key_of(stages: &[Value], outcome: &str) -> String {
    let s = stages.iter().find(|s| s["outcome"] == outcome);
    s.unwrap()["key"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn who_becomes_a_partner_is_a_lead_that_was_won_once() {
    let w = world().await;
    let (blue, red, path, stages) = two_leads(&w).await;
    let of = |outcome: &str| key_of(&stages, outcome);
    let stage = |v: &Value| v["lead"]["values"]["pipelineStage"].clone();

    // Another organization's partner, nobody the CRM knows and no address at all.
    w.joined("other", "asha@blue.in", "A-1").await;
    w.joined(ORG, "new@else.in", "A-2").await;
    w.joined(ORG, "", "A-3").await;
    let before = w.one(&blue).await;
    assert_ne!(stage(&before), of("won").as_str(), "{before}");
    let lines = before["history"].as_array().unwrap().len();

    w.joined(ORG, "Asha@Blue.in", "A-4").await;
    w.joined(ORG, "asha@blue.in", "A-4").await;
    let after = w.one(&blue).await;
    assert_eq!(stage(&after), of("won").as_str(), "{after}");
    assert_eq!(after["lead"]["values"]["stage"], "converted");
    let history = after["history"].as_array().unwrap();
    assert_eq!(history.len(), lines + 1);
    assert_eq!(
        history[0]["why"],
        "Became a partner: Blue Cafe (application A-4)"
    );
    assert_eq!(history[0]["by"], "boss@acme.com");

    // A lead that was lost before stays lost.
    let lost = of("lost");
    let move_to = json!({ "stage": lost });
    w.ok(Method::POST, &path, Some(move_to)).await;
    w.joined(ORG, "ravi@red.in", "").await;
    assert_eq!(stage(&w.one(&red).await), lost.as_str());
    w.h.drop().await;
}

impl World {
    async fn met(&self, org: &str, email: &str, booking: &str, result: &str, note: &str) {
        let values = json!({ "booking": booking, "what": "Intro call", "name": "Asha", "email": email, "result": result, "note": note, "decidedBy": "boss@acme.com" });
        let data = json!({ "id": "o1", "title": "Intro call", "values": values });
        let ev = Envelope::new(
            "bookings.outcomes.created",
            "bookings",
            org,
            "boss@acme.com",
            0,
            data,
        );
        self.h.send(ev).await;
    }
}

#[tokio::test]
async fn a_no_after_a_meeting_loses_the_open_lead_once() {
    let w = world().await;
    let (blue, red, path, stages) = two_leads(&w).await;
    let of = |outcome: &str| key_of(&stages, outcome);
    let stage = |v: &Value| v["lead"]["values"]["pipelineStage"].clone();

    // A yes, another organization, a stranger and no address change nothing.
    w.met(ORG, "asha@blue.in", "b1", "approved", "").await;
    w.met("other", "asha@blue.in", "b2", "denied", "").await;
    w.met(ORG, "new@else.in", "b3", "denied", "").await;
    w.met(ORG, "", "b4", "denied", "").await;
    let before = w.one(&blue).await;
    assert_ne!(stage(&before), of("lost").as_str(), "{before}");
    let lines = before["history"].as_array().unwrap().len();

    w.met(ORG, "Asha@Blue.in", "b5", "denied", "Not a fit for us")
        .await;
    w.met(ORG, "asha@blue.in", "b5", "denied", "Not a fit for us")
        .await;
    let after = w.one(&blue).await;
    assert_eq!(stage(&after), of("lost").as_str(), "{after}");
    let history = after["history"].as_array().unwrap();
    assert_eq!(history.len(), lines + 1);
    assert_eq!(history[0]["why"], "Meeting result was no: Not a fit for us");
    assert_eq!(history[0]["by"], "boss@acme.com");

    // A lead that was won before stays won; the other lead is untouched.
    let won = json!({ "stage": of("won") });
    w.ok(Method::POST, &path, Some(won)).await;
    w.met(ORG, "ravi@red.in", "b6", "denied", "").await;
    assert_eq!(stage(&w.one(&red).await), of("won").as_str());
    w.h.drop().await;
}

impl World {
    async fn booked(
        &self,
        org: &str,
        kind: &str,
        id: &str,
        email: &str,
        starts: &str,
        status: &str,
    ) {
        let values = json!({ "number": format!("B-{id}"), "what": "Intro call", "name": "Asha", "kind": "service", "email": email, "startsAt": starts, "status": status, "guests": 2 });
        let data = json!({ "id": id, "title": "Intro call", "values": values });
        let ev = Envelope::new(
            &format!("bookings.bookings.{kind}"),
            "bookings",
            org,
            "",
            0,
            data,
        );
        self.h.send(ev).await;
    }
}

#[tokio::test]
async fn the_lead_page_lists_the_meetings_booked_with_its_address() {
    let w = world().await;
    let row = |email: &str| json!({ "contacts": [{ "name": "Asha", "email": email }] });
    let blue = w.lead("Blue Cafe", row("asha@blue.in")).await;
    let nobody = w.lead("No Address", json!({})).await;
    let of = |lead: &str| format!("/crm/leads/{lead}/visits");

    w.booked(
        ORG,
        "created",
        "b1",
        "Asha@Blue.in",
        "2999-01-01T10:00:00Z",
        "confirmed",
    )
    .await;
    w.booked(
        ORG,
        "created",
        "b2",
        "asha@blue.in",
        "2020-01-01T10:00:00Z",
        "completed",
    )
    .await;
    w.booked(
        ORG,
        "created",
        "b3",
        "asha@blue.in",
        "2999-02-01T10:00:00Z",
        "cancelled",
    )
    .await;
    w.booked(
        ORG,
        "created",
        "b4",
        "ravi@red.in",
        "2999-01-01T10:00:00Z",
        "confirmed",
    )
    .await;
    w.booked(
        "other",
        "created",
        "b5",
        "asha@blue.in",
        "2999-01-01T10:00:00Z",
        "confirmed",
    )
    .await;
    // Ravi was not known and is a contact now, once; Asha is a lead already.
    w.booked(
        ORG,
        "created",
        "b6",
        "Ravi@red.in",
        "2999-01-02T10:00:00Z",
        "pending",
    )
    .await;
    let path = "/m/contacts";
    let made = w.ok(Method::GET, path, None).await;
    assert_eq!(made["total"], 1, "{made}");
    let ravi = made["items"][0]["id"].as_str().unwrap();
    let page = w
        .ok(Method::GET, &format!("/crm/contacts/{ravi}/page"), None)
        .await;
    let line = &page["timeline"][0];
    assert_eq!(
        (&line["kind"], &line["title"]),
        (&json!("meeting"), &json!("Booking B-b6 Intro call"))
    );

    // A result is written to its booking: a note longer than the page needs is cut, other organizations are not touched.
    let result = json!({ "booking": "b2", "result": "approved", "note": "n".repeat(400), "decidedBy": "boss@acme.com" });
    let data = json!({ "id": "o1", "values": result });
    w.h.send(Envelope::new(
        "bookings.outcomes.created",
        "bookings",
        ORG,
        "boss@acme.com",
        0,
        data,
    ))
    .await;
    // Events without a booking or values say nothing.
    w.h.send(Envelope::new(
        "bookings.bookings.created",
        "bookings",
        ORG,
        "",
        0,
        json!({}),
    ))
    .await;
    w.h.send(Envelope::new(
        "bookings.bookings.deleted",
        "bookings",
        ORG,
        "",
        0,
        json!({ "id": "zz" }),
    ))
    .await;

    let seen = w.ok(Method::GET, &of(&blue), None).await;
    let ids: Vec<&str> = seen["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["b3", "b1", "b2"], "{seen}");
    assert_eq!((&seen["total"], &seen["upcoming"]), (&json!(3), &json!(1)));
    let old = &seen["items"][2];
    assert_eq!(
        (&old["result"], &old["decidedBy"], &old["number"]),
        (&json!("approved"), &json!("boss@acme.com"), &json!("B-b2"))
    );
    assert_eq!(old["resultNote"].as_str().unwrap().len(), 300);
    assert_eq!(seen["items"][1]["guests"], 2.0);

    // A booking that was deleted goes; a lead without an address has nothing; another organization's lead is not found.
    w.booked(ORG, "deleted", "b1", "asha@blue.in", "", "").await;
    assert_eq!(w.ok(Method::GET, &of(&blue), None).await["total"], 2);
    let none = w.ok(Method::GET, &of(&nobody), None).await;
    assert_eq!((&none["total"], &none["upcoming"]), (&json!(0), &json!(0)));
    let (status, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/other/crm/leads/{blue}/visits"),
            None,
            Some(&sso("olga@other.com", false)),
        )
        .await;
    assert_ne!(status, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn an_answer_goes_in_the_same_conversation() {
    let w = world().await;
    let rows = json!([{ "name": "Asha", "email": "asha@blue.in" }]);
    let id = w.lead("Blue Cafe", json!({ "contacts": rows })).await;
    let send = format!("/crm/leads/{id}/email");
    let first =
        json!({ "to": "asha@blue.in", "mode": "text", "subject": "Lunch", "body": "Forty?" });
    w.ok(Method::POST, &send, Some(first)).await;
    w.mail(
        "m1",
        json!({ "subject": "RE: Lunch", "at": "2099-01-01T00:00:00Z", "references": "<m0@blue.in>",
            "to": ["hello@acme.com", "Asha@blue.in"], "cc": ["Boss@blue.in"] }),
    )
    .await;
    let other =
        json!({ "to": "asha@blue.in", "mode": "text", "subject": "Dinner", "body": "And?" });
    w.ok(Method::POST, &send, Some(other)).await;

    let got = w.log(&id).await[0]["id"].as_str().unwrap().to_owned();
    let path = format!("/crm/comms/{got}/conversation");
    let v = w.ok(Method::GET, &path, None).await;
    assert_eq!(v["messages"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["messages"][1]["id"], json!(got));
    assert_eq!(
        (&v["to"], &v["cc"]),
        (&json!("asha@blue.in"), &json!("boss@blue.in"))
    );

    let up = format!("/api/o/{ORG}/files?module=broadcast-messages&field=attachments");
    let (s, file) = w.h.upload(&up, "menu.txt", b"Tea 20", Some(&w.owner)).await;
    assert!(s.is_success(), "{file}");
    let answer = json!({ "to": "asha@blue.in", "cc": "boss@blue.in", "mode": "text", "body": "Yes",
        "answers": got, "files": [file["id"]] });
    let sent = w.ok(Method::POST, &send, Some(answer.clone())).await;
    assert_eq!(sent["log"]["subject"], "RE: Lunch");
    assert_eq!(sent["log"]["attachments"], json!(["menu.txt"]));
    let all =
        w.h.records
            .all(ORG, "broadcast-messages", &serde_json::Map::new())
            .await
            .unwrap();
    let answered = all
        .iter()
        .find(|m| m.values["body"].as_str().is_some_and(|b| b.contains("Yes")));
    let values = &answered.expect("the answer is sent").values;
    assert_eq!(values["replyTo"], "hello@acme.com");
    assert_eq!(values["inReplyTo"], "<m1@blue.in>");
    assert_eq!(values["references"], "<m0@blue.in> <m1@blue.in>");
    assert_eq!(values["cc"], "boss@blue.in");
    let link = values["fileLinks"].as_str().unwrap();
    let open = &link[link.find("/api/crm-mail-files/").unwrap()..];
    let (s, body) = w.bytes(open).await;
    assert_eq!((s, body.as_slice()), (StatusCode::OK, b"Tea 20".as_slice()));
    let v = w.ok(Method::GET, &path, None).await;
    assert_eq!(v["messages"].as_array().unwrap().len(), 3);

    for (key, value) in [
        ("cc", json!("nobody")),
        ("files", json!(["none"])),
        ("files", json!(vec!["x"; 11])),
        ("answers", json!("none")),
    ] {
        let mut bad = answer.clone();
        bad[key] = value;
        let (s, v) = w.call(Method::POST, &send, Some(bad)).await;
        assert!(s.is_client_error(), "{key}: {v}");
    }
    let elsewhere = w
        .lead(
            "Other",
            json!({ "contacts": [{ "name": "R", "phone": "+91 91234 56780" }] }),
        )
        .await;
    let (s, _) = w
        .call(
            Method::POST,
            &format!("/crm/leads/{elsewhere}/email"),
            Some(answer),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        w.bytes("/api/crm-mail-files/none").await.0,
        StatusCode::NOT_FOUND
    );
}
