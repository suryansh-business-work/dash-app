//! The Support API end to end against MongoDB (`TEST_MONGODB_URI`): an owner and a plain member sign in with
//! cookies; the website's events arrive as the queue would deliver them.

use crate::Support;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub owner: String,
    pub agent: String,
}

impl World {
    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(
                method,
                &format!("/api/o/{ORG}/support{path}"),
                body,
                Some(who),
            )
            .await
    }

    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(&self.agent, Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.agent, Method::POST, path, Some(body)).await
    }

    pub async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("owner@acme.com"))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }

    pub async fn all(&self, module: &str) -> Vec<Value> {
        self.h
            .records
            .all(ORG, module, &Map::new())
            .await
            .unwrap()
            .iter()
            .map(|r| r.json())
            .collect()
    }
}

async fn world() -> World {
    world_with(false).await
}

/// `events`: the broker runs, so AI can be asked and answered.
pub async fn world_with(events: bool) -> World {
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(Support))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(
        ORG,
        "owner@acme.com",
        "owner",
        &["support"],
        1,
    ))
    .await;
    h.send(member_event(
        ORG,
        "agent@acme.com",
        "member",
        &["support"],
        1,
    ))
    .await;
    World {
        h,
        owner: sso("owner@acme.com", false),
        agent: sso("agent@acme.com", false),
    }
}

pub fn new_ticket() -> Value {
    json!({ "subject": "Refund not received", "customer": "Asha", "email": "asha@example.com", "channel": "email",
            "category": "billing", "priority": "high", "description": "I was charged twice." })
}

#[tokio::test]
async fn settings_are_read_by_all_and_changed_by_managers() {
    let w = world().await;
    let (s, now) = w.call(&w.agent, Method::GET, "/settings", None).await;
    assert_eq!(s, StatusCode::OK, "{now}");
    assert_eq!(now["sla"]["urgent"], 1.0);
    assert_eq!(now["reopenDays"], 3);
    assert_eq!(now["canEdit"], false);
    let (s, _) = w
        .call(
            &w.agent,
            Method::PUT,
            "/settings",
            Some(json!({ "slaHighHours": 2 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings",
            Some(json!({ "slaHighHours": 0, "reopenDays": 99 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (s, saved) = w
        .call(
            &w.owner,
            Method::PUT,
            "/settings",
            Some(json!({ "slaHighHours": 2, "problemCategories": [{ "label": "Payments" }] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["sla"]["high"], 2.0);
    assert_eq!(saved["problem"]["categories"][0]["key"], "PAYMENTS");
    assert_eq!(w.all("settings").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_ticket_is_numbered_timed_and_threaded() {
    let w = world().await;
    let (s, bad) = w
        .post("/tickets", json!({ "subject": "", "description": "" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (s, made) = w.post("/tickets", new_ticket()).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let t = &made["ticket"];
    let id = t["id"].as_str().unwrap().to_owned();
    assert!(t["values"]["ticketNo"].as_str().unwrap().starts_with("ST-"));
    assert!(t["values"]["firstResponseDue"].is_string());
    let (s, detail) = w
        .call(&w.agent, Method::GET, &format!("/tickets/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{detail}");
    assert_eq!(detail["replies"].as_array().unwrap().len(), 1);
    assert_eq!(detail["replies"][0]["values"]["role"], "customer");
    assert_eq!(detail["sla"]["state"], "on-track");
    assert_eq!(detail["sla"]["hours"], 4.0);

    // The agent answers: waiting on the customer, first response stamped, the answer queued for email.
    let (s, after) = w
        .post(
            &format!("/tickets/{id}/replies"),
            json!({ "body": "We are on it.", "role": "agent" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{after}");
    assert_eq!(after["ticket"]["values"]["status"], "waiting-on-customer");
    assert_eq!(after["sla"]["state"], "met");
    assert_eq!(after["ticket"]["values"]["assignee"], "agent@acme.com");
    let outbox: Vec<Value> = w
        .all("outbox")
        .await
        .into_iter()
        .filter(|o| o["values"]["kind"] == "agent-reply")
        .collect();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0]["values"]["to"], "asha@example.com");

    // A note changes nothing; the customer's answer opens it again.
    let (_, noted) = w
        .post(
            &format!("/tickets/{id}/replies"),
            json!({ "body": "Checked the ledger.", "role": "note" }),
        )
        .await;
    assert_eq!(noted["ticket"]["values"]["status"], "waiting-on-customer");
    let (_, back) = w
        .post(
            &format!("/tickets/{id}/replies"),
            json!({ "body": "Still nothing.", "role": "customer" }),
        )
        .await;
    assert_eq!(back["ticket"]["values"]["status"], "open");
    let (s, empty) = w
        .post(&format!("/tickets/{id}/replies"), json!({ "body": " " }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(empty["fields"]["body"], "Reply text is required");
    w.h.drop().await;
}

#[tokio::test]
async fn status_triage_reopen_and_feedback() {
    let w = world().await;
    let (_, made) = w.post("/tickets", new_ticket()).await;
    let id = made["ticket"]["id"].as_str().unwrap().to_owned();

    let (s, early) = w
        .post(&format!("/tickets/{id}/feedback"), json!({ "rating": 5 }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{early}");
    assert_eq!(
        early["fields"]["rating"],
        "Ticket must be resolved before feedback"
    );

    let (s, tri) = w
        .post(
            &format!("/tickets/{id}/triage"),
            json!({ "priority": "urgent", "assignee": "owner@acme.com" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{tri}");
    assert_eq!(tri["sla"]["hours"], 1.0);
    let (s, _) = w
        .post(
            &format!("/tickets/{id}/triage"),
            json!({ "assignee": "nobody" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, done) = w
        .post(
            &format!("/tickets/{id}/status"),
            json!({ "status": "resolved" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert!(done["ticket"]["values"]["resolvedAt"].is_string());
    assert_eq!(done["reopen"]["expired"], false);
    assert!(
        done["replies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["values"]["role"] == "system")
    );

    // A low rating raises the alert set up for it.
    w.seed("alert-rules", json!({ "name": "Low ratings", "event": "low-rating", "channel": "slack", "destination": "#support", "active": true }))
        .await;
    let (s, rated) = w
        .post(
            &format!("/tickets/{id}/feedback"),
            json!({ "rating": 2, "comment": "Slow" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{rated}");
    assert_eq!(rated["ticket"]["values"]["rating"], 2);
    let (s, again) = w
        .post(&format!("/tickets/{id}/feedback"), json!({ "rating": 4 }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(again["fields"]["rating"], "Feedback already submitted");
    let alerts: Vec<Value> = w
        .all("outbox")
        .await
        .into_iter()
        .filter(|o| o["values"]["kind"] == "alert" && o["values"]["channel"] == "slack")
        .collect();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0]["values"]["channel"], "slack");
    assert_eq!(alerts[0]["values"]["to"], "#support");

    let (s, re) = w
        .post(
            &format!("/tickets/{id}/reopen"),
            json!({ "reason": "Charged again" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{re}");
    assert_eq!(re["ticket"]["values"]["status"], "open");
    assert_eq!(re["ticket"]["values"]["reopenCount"], 1);

    let (s, _) = w
        .call(
            &w.agent,
            Method::GET,
            &format!("/tickets/{id}/transcript"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn callbacks_record_the_call() {
    let w = world().await;
    let (s, bad) = w.post("/callbacks", json!({ "name": "Ravi" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    let (s, made) = w
        .post(
            "/callbacks",
            json!({ "name": "Ravi", "phone": "+919800000000", "reason": "Order stuck" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["callback"]["id"].as_str().unwrap().to_owned();
    assert!(
        made["callback"]["values"]["requestNo"]
            .as_str()
            .unwrap()
            .starts_with("CB-")
    );
    let (s, done) = w
        .post(
            &format!("/callbacks/{id}/outcome"),
            json!({ "action": "contacted", "durationMinutes": 2.5, "conclusion": "Sorted" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(done["callback"]["values"]["status"], "contacted");
    assert_eq!(done["callback"]["values"]["durationSeconds"], 150);
    assert_eq!(done["callback"]["values"]["contactedBy"], "agent@acme.com");
    let (s, again) = w
        .post(
            &format!("/callbacks/{id}/outcome"),
            json!({ "action": "contacted" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{again}");
    let (s, closed) = w
        .post(
            &format!("/callbacks/{id}/outcome"),
            json!({ "action": "close" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(closed["callback"]["values"]["status"], "closed");
    w.h.drop().await;
}

#[tokio::test]
async fn live_chat_from_first_message_to_ticket() {
    let w = world().await;
    let (s, made) = w
        .post(
            "/chats",
            json!({ "visitor": "Neha", "email": "neha@example.com", "message": "Hello?" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["chat"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["chat"]["values"]["status"], "waiting");
    assert_eq!(made["chat"]["values"]["unread"], 1);

    let (s, answered) = w
        .post(
            &format!("/chats/{id}/messages"),
            json!({ "body": "Hi Neha", "role": "agent" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{answered}");
    assert_eq!(answered["chat"]["values"]["status"], "active");
    assert_eq!(answered["chat"]["values"]["agent"], "agent@acme.com");
    assert_eq!(answered["chat"]["values"]["unread"], 0);
    let roles: Vec<&str> = answered["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["values"]["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["visitor", "system", "agent"]);

    let (_, more) = w
        .post(
            &format!("/chats/{id}/messages"),
            json!({ "body": "Thanks", "role": "visitor" }),
        )
        .await;
    assert_eq!(more["chat"]["values"]["unread"], 1);
    let (_, read) = w.post(&format!("/chats/{id}/read"), json!({})).await;
    assert_eq!(read["chat"]["values"]["unread"], 0);

    let (_, closed) = w.post(&format!("/chats/{id}/close"), json!({})).await;
    assert_eq!(closed["chat"]["values"]["status"], "closed");
    // A visitor writing within the window opens it again.
    let (s, back) = w
        .post(
            &format!("/chats/{id}/messages"),
            json!({ "body": "One more thing", "role": "visitor" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{back}");
    assert_eq!(back["chat"]["values"]["status"], "active");

    let (s, esc) = w.post(&format!("/chats/{id}/ticket"), json!({})).await;
    assert_eq!(s, StatusCode::CREATED, "{esc}");
    assert_eq!(esc["ticket"]["values"]["channel"], "chat");
    assert_eq!(esc["chat"]["values"]["ticket"], esc["ticket"]["id"]);
    let (s, _) = w.post(&format!("/chats/{id}/ticket"), json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn questions_become_faqs() {
    let w = world().await;
    let (s, bad) = w
        .post(
            "/faq-submissions",
            json!({ "question": "Why", "email": "nope" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    assert_eq!(bad["fields"]["question"], "Use at least 5 characters");
    assert_eq!(bad["fields"]["email"], "Invalid email");
    let (s, made) = w
        .post("/faq-submissions", json!({ "question": "How do refunds work?", "email": "Asha@Example.com", "page": "Pricing" }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["submission"]["values"]["email"], "asha@example.com");
    let id = made["submission"]["id"].as_str().unwrap().to_owned();
    let (s, conv) = w
        .post(
            &format!("/faq-submissions/{id}/convert"),
            json!({ "question": "How do refunds work?", "answer": "Within 5 working days.", "category": "billing" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{conv}");
    assert_eq!(conv["submission"]["values"]["status"], "converted");
    assert_eq!(conv["submission"]["values"]["faq"], conv["faq"]["id"]);
    let (s, _) = w
        .post(&format!("/faq-submissions/{id}/ignore"), json!({}))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn problems_are_checked_and_numbered() {
    let w = world().await;
    let (s, bad) = w
        .post(
            "/problems",
            json!({ "reporter": "Asha", "category": "Nope", "message": "short" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    assert_eq!(bad["fields"]["category"], "Pick one of the categories");
    assert_eq!(
        bad["fields"]["message"],
        "Please write at least 10 characters"
    );
    let (s, made) = w
        .post(
            "/problems",
            json!({ "reporter": "Asha", "category": "BUG", "message": "The map does not load." }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert_eq!(made["problem"]["values"]["reportNo"], "RPT-000001");
    assert_eq!(made["problem"]["values"]["category"], "Bug");
    let (_, next) = w
        .post(
            "/problems",
            json!({ "reporter": "Ravi", "category": "Idea", "message": "Dark mode, please." }),
        )
        .await;
    assert_eq!(next["problem"]["values"]["reportNo"], "RPT-000002");
    w.h.drop().await;
}

#[tokio::test]
async fn learnings_follow_the_rules_and_count_activity() {
    let w = world().await;
    let topic = w
        .seed(
            "learning-topics",
            json!({ "label": "Basics", "key": "basics", "active": true }),
        )
        .await;
    let (s, bad) = w
        .post("/learnings", json!({ "title": "", "topic": topic, "videoUrl": "http://x.test/a.avi", "durationSec": 1000 }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    assert_eq!(bad["fields"]["title"], "Give the learning a title");
    assert_eq!(bad["fields"]["videoUrl"], "The video must be an https link");
    let (s, made) = w
        .post(
            "/learnings",
            json!({ "title": "Getting started", "topic": topic, "videoUrl": "https://cdn.example.com/start.mp4", "durationSec": 120, "status": "published" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["learning"]["id"].as_str().unwrap().to_owned();
    for kind in ["view", "view", "play", "like"] {
        let (s, a) = w
            .post(
                &format!("/learnings/{id}/activity"),
                json!({ "kind": kind, "completed": true }),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{a}");
    }
    let (s, off) = w
        .post(
            &format!("/learnings/{id}/activity"),
            json!({ "kind": "download" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{off}");
    let learning =
        w.h.records
            .get(ORG, "learnings", &id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(learning.values["views"], 2);
    assert_eq!(learning.values["plays"], 1);

    let today = crate::rules::day_at(crate::rules::now_ms(), 330);
    let (s, ins) = w
        .call(
            &w.agent,
            Method::GET,
            &format!("/insights?from={today}&to={today}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{ins}");
    assert_eq!(ins["views"], 2);
    assert_eq!(ins["uniqueViewers"], 1);
    assert_eq!(ins["byTopic"][0]["label"], "Basics");
    let (s, _) = w
        .call(&w.agent, Method::GET, "/insights?from=&to=", None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, upd) = w
        .call(
            &w.agent,
            Method::PUT,
            &format!("/learnings/{id}"),
            Some(json!({ "title": "Start here", "topic": topic, "videoUrl": "https://cdn.example.com/start.mp4", "durationSec": 120, "version": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{upd}");
    w.h.drop().await;
}

#[tokio::test]
async fn mailboxes_answer_new_mail_and_thread_replies() {
    let w = world().await;
    let mailbox = w
        .seed("mailboxes", json!({ "mailbox": "help@acme.com", "active": true, "ticketType": "support", "slaMinHours": 24, "slaMaxHours": 48,
            "replyTemplate": "Hi {{sender_name}}, we logged {{ticket_no}} and answer within {{sla}}." }))
        .await;
    let (s, _) = w
        .call(
            &w.agent,
            Method::PUT,
            &format!("/mailboxes/{mailbox}/rule"),
            Some(json!({ "replyTemplate": "x", "ticketType": "support", "slaMinHours": 1, "slaMaxHours": 2, "version": 1 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/mailboxes/{mailbox}/rule"),
            Some(json!({ "replyTemplate": "Thanks", "ticketType": "support", "slaMinHours": 48, "slaMaxHours": 24, "version": 1 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    assert!(
        bad["fields"]["replyTemplate"]
            .as_str()
            .unwrap()
            .contains("{{ticket_no}}")
    );
    assert_eq!(
        bad["fields"]["slaMaxHours"],
        "The longest time cannot be shorter than the shortest"
    );

    let (s, preview) = w
        .post("/mail/preview", json!({ "replyTemplate": "Hi {{sender_name}} — {{ticket_no}} in {{sla}}", "slaMinHours": 24, "slaMaxHours": 48 }))
        .await;
    assert_eq!(s, StatusCode::OK, "{preview}");
    assert!(
        preview["text"]
            .as_str()
            .unwrap()
            .starts_with("Hi Asha — ST-PREVIEW in ")
    );

    let mail = json!({ "mailbox": "HELP@acme.com", "fromEmail": "asha@example.com", "fromName": "Asha",
                       "subject": "Where is my order?", "body": "It has been a week.", "threadId": "t-1" });
    let (s, first) = w.post("/mail/inbound", mail.clone()).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    let no = first["reference"].as_str().unwrap().to_owned();
    assert!(no.starts_with("ST-"));
    let reply = first["reply"]["values"]["body"].as_str().unwrap();
    assert!(reply.contains(&no), "{reply}");
    assert!(reply.starts_with("Hi Asha"), "{reply}");
    assert_eq!(w.all("tickets").await.len(), 1);

    let mut again = mail.clone();
    again["body"] = json!("Any news?");
    let (s, threaded) = w.post("/mail/inbound", again).await;
    assert_eq!(s, StatusCode::OK, "{threaded}");
    assert_eq!(threaded["threaded"], true);
    assert_eq!(
        w.all("tickets").await.len(),
        1,
        "the same thread stays on one ticket"
    );
    assert_eq!(w.all("ticket-replies").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_website_message_becomes_a_numbered_ticket() {
    let w = world().await;
    w.h.send(Envelope::new(
        "website.submissions.created",
        "website",
        ORG,
        "",
        0,
        json!({ "id": "sub-1", "title": "Kiran", "values": { "formType": "contact", "email": "kiran@example.com", "message": "Do you ship to Pune?" } }),
    ))
    .await;
    let tickets = w.all("tickets").await;
    assert_eq!(tickets.len(), 1);
    let t = &tickets[0]["values"];
    assert!(t["ticketNo"].as_str().unwrap().starts_with("ST-"));
    assert_eq!(t["channel"], "web-form");
    let replies = w.all("ticket-replies").await;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["values"]["body"], "Do you ship to Pune?");
    // The shop's contact page.
    let asked = json!({ "subject": "Delivery: order ORD-1", "name": "Asha", "email": "asha@example.com", "topic": "delivery", "orderNumber": "ORD-1", "message": "When?" });
    let data = json!({ "id": "q-1", "title": "Delivery: order ORD-1", "values": asked });
    let ev = Envelope::new("ecomm.questions.created", "ecomm", ORG, "", 0, data);
    w.h.send(ev).await;
    let tickets = w.all("tickets").await;
    let mut all = tickets.iter().map(|t| &t["values"]);
    let shop = all.find(|v| v["customer"] == "Asha").unwrap();
    assert_eq!(shop["subject"], "Delivery: order ORD-1");
    assert!(shop["ticketNo"].as_str().unwrap().starts_with("ST-"));
    w.h.drop().await;
}
