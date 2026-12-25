//! The queue tables, transcripts, ratings, customer history, the public help page, AI and the MCP tools, end to end
//! against MongoDB.

use crate::tests::{ORG, World, new_ticket, world_with};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Map, Value, json};

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89,
];

impl World {
    pub async fn ticket(&self, change: Value) -> String {
        let mut v = new_ticket();
        for (k, x) in change.as_object().unwrap() {
            v[k] = x.clone();
        }
        let (s, made) = self.post("/tickets", v).await;
        assert_eq!(s, StatusCode::CREATED, "{made}");
        made["ticket"]["id"].as_str().unwrap().to_owned()
    }

    pub async fn table(&self, module: &str, query: Value) -> Vec<String> {
        let (s, page) = self.post(&format!("/table/{module}"), query).await;
        assert_eq!(s, StatusCode::OK, "{page}");
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let v = &r["values"];
                let name = if v["subject"].is_string() {
                    &v["subject"]
                } else {
                    &v["name"]
                };
                name.as_str().unwrap_or_default().to_owned()
            })
            .collect()
    }

    pub async fn settings(&self, change: Value) {
        let (s, saved) = self
            .call(&self.owner, Method::PUT, "/settings", Some(change))
            .await;
        assert_eq!(s, StatusCode::OK, "{saved}");
    }

    pub async fn sent(&self, kind: &str) -> Vec<Value> {
        self.all("outbox")
            .await
            .into_iter()
            .filter(|o| o["values"]["kind"] == kind)
            .map(|o| o["values"].clone())
            .collect()
    }

    pub async fn public(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(
                method,
                &format!("/api/public/o/{ORG}/support{path}"),
                body,
                None,
            )
            .await
    }

    /// A path of this organization asked by someone who is only in another one, and by nobody.
    pub async fn closed_to_others(&self, method: Method, path: &str, body: Option<Value>) {
        let full = format!("/api/o/{ORG}/support{path}");
        let stranger = sso("stranger@other.com", false);
        let (s, v) = self
            .h
            .call(method.clone(), &full, body.clone(), Some(&stranger))
            .await;
        assert!(
            matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
            "{full} {s} {v}"
        );
        let (s, v) = self.h.call(method, &full, body, None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{full} {v}");
    }
}

async fn world() -> World {
    let w = world_with(false).await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "stranger@other.com",
        "owner",
        &["support"],
        1,
    ))
    .await;
    w
}

#[tokio::test]
async fn the_queue_filters_sorts_and_puts_urgent_first() {
    let w = world().await;
    let low = w
        .ticket(json!({ "subject": "Low one", "priority": "low" }))
        .await;
    w.ticket(
        json!({ "subject": "Urgent one", "priority": "urgent", "assignee": "owner@acme.com" }),
    )
    .await;
    w.ticket(
        json!({ "subject": "High one", "priority": "high", "channel": "phone", "customer": "Ravi" }),
    )
    .await;
    let done = w
        .ticket(json!({ "subject": "Done one", "priority": "urgent" }))
        .await;
    w.post(
        &format!("/tickets/{done}/status"),
        json!({ "status": "resolved" }),
    )
    .await;
    // The low one is overdue.
    let now =
        w.h.records
            .get(ORG, "tickets", &low)
            .await
            .unwrap()
            .unwrap();
    let mut late: Map<String, Value> = now.values.clone();
    late.insert("firstResponseDue".into(), json!("2020-01-01T00:00:00.000Z"));
    w.h.records
        .update(
            ORG,
            "tickets",
            &low,
            &late,
            now.version,
            &Actor::person("owner@acme.com"),
        )
        .await
        .unwrap();

    let all = ["Done one", "High one", "Low one", "Urgent one"];
    assert_eq!(
        w.table("tickets", json!({ "urgentFirst": true })).await,
        ["Low one", "Urgent one", "High one", "Done one"]
    );
    assert_eq!(
        w.table("tickets", json!({ "sort": "priority", "dir": "desc" }))
            .await[2..],
        ["High one", "Low one"]
    );
    assert_eq!(w.table("tickets", json!({ "sort": "subject" })).await, all);
    let filter = |f: &Value| json!({ "filters": [f], "sort": "subject" });
    for (f, want) in [
        (
            json!({ "field": "assignee", "op": "eq", "value": "OWNER@acme.com" }),
            &["Urgent one"][..],
        ),
        (
            json!({ "field": "assignee", "op": "ne", "value": "owner@acme.com" }),
            &all[..3],
        ),
        (
            json!({ "field": "priority", "op": "in", "values": ["low", "high"] }),
            &all[1..3],
        ),
        (
            json!({ "field": "priority", "op": "eq", "value": "high" }),
            &all[1..2],
        ),
        (
            json!({ "field": "channel", "op": "ne", "value": "email" }),
            &all[1..2],
        ),
        (
            json!({ "field": "customer", "op": "contains", "value": "rav" }),
            &all[1..2],
        ),
        (
            json!({ "field": "firstResponseDue", "op": "lte", "value": "2020-01-01" }),
            &all[2..3],
        ),
        (
            json!({ "field": "firstResponseDue", "op": "eq", "value": "2020-01-01" }),
            &all[2..3],
        ),
        (
            json!({ "field": "dueBy", "op": "lte", "value": "2000-01-01" }),
            &[],
        ),
        (
            json!({ "field": "dueBy", "op": "between", "values": ["2000-01-01", ""] }),
            &all,
        ),
        (
            json!({ "field": "dueBy", "op": "between", "values": [] }),
            &all,
        ),
        (
            json!({ "field": "createdAt", "op": "gte", "value": "2000-01-01" }),
            &all,
        ),
        (
            json!({ "field": "createdAt", "op": "between", "values": ["2000-01-01", "2000-01-02"] }),
            &[],
        ),
        (
            json!({ "field": "reopenCount", "op": "between", "values": ["1", "5"] }),
            &[],
        ),
        (
            json!({ "field": "reopenCount", "op": "between", "values": ["", ""] }),
            &all,
        ),
        (
            json!({ "field": "reopenCount", "op": "gte", "value": "1" }),
            &[],
        ),
        (
            json!({ "field": "priority", "op": "in", "values": [] }),
            &all,
        ),
        (
            json!({ "field": "subject", "op": "contains", "value": " " }),
            &all,
        ),
        (json!({ "field": "subject", "op": "is_false" }), &all),
        (json!({ "field": "subject", "op": "is_true" }), &[]),
    ] {
        assert_eq!(w.table("tickets", filter(&f)).await, want, "{f}");
    }
    assert_eq!(
        w.table("tickets", json!({ "q": "ravi" })).await,
        ["High one"]
    );

    for bad in [
        json!({ "pageSize": 7 }),
        json!({ "sort": "description" }),
        json!({ "sort": "nothing" }),
        filter(&json!({ "field": "nothing", "op": "eq", "value": "x" })),
        filter(&json!({ "field": "attachments", "op": "eq", "value": "x" })),
        filter(&json!({ "field": "createdAt", "op": "eq", "value": "soon" })),
        filter(&json!({ "field": "dueBy", "op": "eq", "value": "soon" })),
        filter(&json!({ "field": "reopenCount", "op": "eq", "value": "many" })),
        filter(&json!({ "field": "priority", "op": "near", "value": "high" })),
    ] {
        let (s, v) = w.post("/table/tickets", bad.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad} {v}");
    }
    let (s, _) = w.post("/table/settings", json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.closed_to_others(Method::POST, "/table/tickets", Some(json!({})))
        .await;

    let (_, page) = w
        .post("/table/tickets", json!({ "pageSize": 10, "page": 2 }))
        .await;
    assert_eq!(page["total"], 4);
    assert_eq!(page["items"], json!([]));
    for (name, phone) in [("Asha", "1111111"), ("Ravi", "2222222")] {
        w.post("/callbacks", json!({ "name": name, "phone": phone }))
            .await;
    }
    assert_eq!(
        w.table(
            "callbacks",
            json!({ "urgentFirst": true, "filters": [{ "field": "name", "op": "eq", "value": "ravi" }] })
        )
        .await,
        ["Ravi"]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn many_tickets_change_at_once() {
    let w = world().await;
    let a = w.ticket(json!({ "subject": "One" })).await;
    let b = w.ticket(json!({ "subject": "Two" })).await;
    let c = w
        .ticket(json!({ "subject": "Three", "priority": "low" }))
        .await;
    let (s, out) = w
        .post(
            "/tickets/bulk",
            json!({ "selection": { "ids": [a, "gone"] }, "change": { "status": "resolved" } }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["changed"], 1);
    assert_eq!(out["failed"][0]["id"], "gone");
    assert!(out["failed"][0]["error"].is_string());
    // Every row of a query, and a range of it.
    let query = json!({ "filters": [{ "field": "priority", "op": "eq", "value": "high" }], "sort": "subject" });
    let (_, out) = w
        .post(
            "/tickets/bulk",
            json!({ "selection": { "query": query }, "change": { "assignee": "owner@acme.com" } }),
        )
        .await;
    assert_eq!(out["changed"], 2, "{out}");
    let (_, out) = w
        .post("/tickets/bulk", json!({ "selection": { "query": { "sort": "subject" }, "from": 2, "to": 2 }, "change": { "priority": "urgent" } }))
        .await;
    assert_eq!(out["changed"], 1, "{out}");
    let urgent = json!({ "filters": [{ "field": "priority", "op": "eq", "value": "urgent" }] });
    assert_eq!(w.table("tickets", urgent).await, ["Three"]);
    // A refused change names the reason on every row.
    let (_, out) = w
        .post(
            "/tickets/bulk",
            json!({ "selection": { "ids": [b, c] }, "change": { "assignee": "nobody@acme.com" } }),
        )
        .await;
    assert_eq!(out["changed"], 0);
    assert_eq!(
        out["failed"][1]["error"],
        "Pick a colleague who can open Support"
    );

    for bad in [
        json!({ "selection": { "ids": [b] }, "change": {} }),
        json!({ "selection": { "ids": [] }, "change": { "status": "open" } }),
        json!({ "selection": { "ids": vec!["x"; 501] }, "change": { "status": "open" } }),
        json!({ "selection": { "ids": [b] }, "change": { "status": "lost" } }),
        json!({ "selection": { "ids": [b] }, "change": { "priority": "huge" } }),
    ] {
        let (s, v) = w.post("/tickets/bulk", bad).await;
        assert!(s.is_client_error(), "{s} {v}");
    }
    let body = json!({ "selection": { "ids": [b] }, "change": { "status": "open" } });
    w.closed_to_others(Method::POST, "/tickets/bulk", Some(body))
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn customers_and_the_assignee_are_told() {
    let w = world().await;
    let mut live = w.h.records.live().subscribe();
    let id = w
        .ticket(json!({ "phone": "+919800000001", "assignee": "owner@acme.com" }))
        .await;
    let told = w.sent("update").await;
    assert_eq!(told.len(), 1, "no WhatsApp until Settings say so");
    assert!(
        told[0]["body"]
            .as_str()
            .unwrap()
            .contains("Your ticket number is ST-")
    );
    let alerts = w.sent("alert").await;
    assert_eq!(alerts[0]["to"], "owner@acme.com");
    assert!(
        alerts[0]["subject"]
            .as_str()
            .unwrap()
            .starts_with("Ticket assigned to you")
    );
    let mut heard = false;
    while let Ok(m) = live.try_recv() {
        heard |= m.name.ends_with("assigned") && m.data["ticket"] == json!(id);
    }
    assert!(heard, "the assignee's open page hears it");

    w.settings(json!({ "customerWhatsapp": true })).await;
    let (_, d) = w
        .post(&format!("/tickets/{id}/triage"), json!({ "assignee": "" }))
        .await;
    assert!(d["ticket"]["values"]["assignee"].is_null());
    assert!(
        d["replies"]
            .to_string()
            .contains("Unassigned by agent@acme.com.")
    );
    // Files alone are a message too.
    let (s, up) =
        w.h.upload(
            &format!("/api/o/{ORG}/files?module=ticket-replies&field=attachments"),
            "bill.png",
            PNG,
            Some(&w.agent),
        )
        .await;
    assert!(s.is_success(), "{up}");
    let (s, d) = w
        .post(
            &format!("/tickets/{id}/replies"),
            json!({ "body": "", "attachments": [up["id"]] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    let last = d["replies"].as_array().unwrap().last().unwrap();
    assert_eq!(last["values"]["attachments"].as_array().unwrap().len(), 1);
    let replies = w.sent("agent-reply").await;
    assert_eq!(replies.len(), 2);
    assert!(replies.iter().any(|m| m["channel"] == "whatsapp"));
    assert!(
        replies
            .iter()
            .all(|m| m["body"].as_str().unwrap().contains("1 file")),
        "{replies:?}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_message_that_did_not_go_out_is_in_the_conversation_once() {
    let w = world().await;
    let id = w.ticket(json!({})).await;
    w.post(
        &format!("/tickets/{id}/replies"),
        json!({ "body": "On it." }),
    )
    .await;
    let reply = w
        .all("outbox")
        .await
        .into_iter()
        .find(|o| o["values"]["kind"] == "agent-reply")
        .unwrap();
    let source = format!("support.outbox:{}", reply["id"].as_str().unwrap());
    for (source, status, error) in [
        (source.as_str(), "sent", Value::Null),
        (&source, "failed", json!("Mailbox full")),
        (&source, "failed", json!("Mailbox full")),
        ("support.outbox:gone", "failed", Value::Null),
        ("crm.leads:x", "failed", Value::Null),
    ] {
        w.h.send(Envelope::new(
            "communications.messages.updated",
            "communications",
            ORG,
            "integrations@events",
            0,
            json!({ "id": "m1", "title": "x", "values": { "status": status, "error": error }, "changed": ["status"], "source": source }),
        ))
        .await;
    }
    let (_, d) = w.get(&format!("/tickets/{id}")).await;
    let failed: Vec<&str> = d["replies"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["values"]["body"].as_str())
        .filter(|b| b.contains("could not be sent"))
        .collect();
    assert_eq!(
        failed,
        ["The email to asha@example.com could not be sent: Mailbox full"]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn transcripts_are_files_and_emails() {
    let w = world().await;
    let id = w.ticket(json!({})).await;
    w.post(
        &format!("/tickets/{id}/replies"),
        json!({ "body": "Secret plan", "role": "note" }),
    )
    .await;
    let (_, chat) = w
        .post(
            "/chats",
            json!({ "visitor": "Meera", "message": "Hello there" }),
        )
        .await;
    let chat = chat["chat"]["id"].as_str().unwrap().to_owned();
    let mail = |path: &str| format!("{path}/email");
    let ticket_path = format!("/tickets/{id}/transcript");
    let chat_path = format!("/chats/{chat}/transcript");
    for (path, says) in [
        (&ticket_path, "I was charged twice."),
        (&chat_path, "Hello there"),
    ] {
        for (format, mime) in [
            ("", "text/plain"),
            ("?format=docx", "application/vnd.openxmlformats"),
        ] {
            let full = format!("/api/o/{ORG}/support{path}{format}");
            let res =
                w.h.raw(Method::GET, &full, Body::empty(), None, Some(&w.agent))
                    .await;
            assert_eq!(res.status(), StatusCode::OK);
            let kind = res.headers()["content-type"].to_str().unwrap();
            assert!(kind.starts_with(mime), "{kind}");
            let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
            let body = String::from_utf8_lossy(&bytes);
            assert!(body.contains(says), "{body}");
            assert!(!body.contains("Secret plan"), "notes stay inside");
        }
        let (s, _) = w.get(&format!("{path}?format=pdf")).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        w.closed_to_others(Method::GET, path, None).await;
        w.closed_to_others(
            Method::POST,
            &mail(path),
            Some(json!({ "to": "a@example.com" })),
        )
        .await;
    }
    let (s, v) = w.post(&mail(&ticket_path), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["to"], "asha@example.com");
    let (s, v) = w
        .post(&mail(&chat_path), json!({ "to": "boss@acme.com" }))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    for (body, says) in [
        (json!({}), "Enter an email address"),
        (json!({ "to": "boss" }), "Enter a valid email"),
    ] {
        let (s, v) = w.post(&mail(&chat_path), body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(v["fields"]["to"], says);
    }
    let mut to: Vec<String> = w
        .sent("transcript")
        .await
        .iter()
        .map(|m| m["to"].as_str().unwrap().to_owned())
        .collect();
    to.sort();
    assert_eq!(to, ["asha@example.com", "boss@acme.com"]);
    w.h.drop().await;
}

#[tokio::test]
async fn a_closed_ticket_is_rated_from_the_emailed_link_once() {
    let w = world_with(true).await;
    let id = w.ticket(json!({})).await;
    let link = format!("/tickets/{id}/rating-link");
    let status = format!("/tickets/{id}/status");
    let (s, v) = w.post(&link, json!({})).await;
    assert!(s.is_client_error(), "{v}");
    w.post(&status, json!({ "status": "closed" })).await;
    let token = w.token("How did we do", 1).await;
    let path = format!("/api/t/{token}");
    let (s, page) = w.h.call(Method::GET, &path, None, None).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["org"]["name"], "Acme");
    assert_eq!(page["page"]["subject"], "Refund not received");
    assert_eq!(page["page"]["rated"], false);
    assert_eq!(page["page"]["open"], false);
    for bad in [json!({}), json!({ "rating": 9 })] {
        let (s, v) = w.h.call(Method::POST, &path, Some(bad), None).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    let body = json!({ "rating": 4, "comment": "Good" });
    let (s, v) = w.h.call(Method::POST, &path, Some(body), None).await;
    assert!(s.is_success(), "{v}");
    let (s, _) = w.h.call(Method::GET, &path, None, None).await;
    assert_eq!(s, StatusCode::GONE);
    let (_, d) = w.get(&format!("/tickets/{id}")).await;
    assert_eq!(d["ticket"]["values"]["rating"], 4);
    assert_eq!(d["ticket"]["values"]["feedback"], "Good");
    let (s, _) = w.post(&link, json!({})).await;
    assert!(s.is_client_error(), "already rated");

    // Closing a rated ticket again asks for nothing; an agent's link works for a resolved one.
    w.post(&status, json!({ "status": "open" })).await;
    w.post(&status, json!({ "status": "closed" })).await;
    let told = w.sent("update").await;
    assert!(
        told.iter()
            .any(|m| m["subject"].as_str().unwrap().starts_with("Closed:"))
    );
    let other = w.ticket(json!({})).await;
    w.post(
        &format!("/tickets/{other}/status"),
        json!({ "status": "resolved" }),
    )
    .await;
    let link = format!("/tickets/{other}/rating-link");
    let (s, v) = w.post(&link, json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["url"].as_str().unwrap().contains("/s/"), "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn only_the_team_copies_a_rating_link() {
    let w = world().await;
    let id = w.ticket(json!({})).await;
    let link = format!("/tickets/{id}/rating-link");
    w.closed_to_others(Method::POST, &link, Some(json!({})))
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_customer_has_one_history() {
    let w = world().await;
    let id = w.ticket(json!({ "phone": "+91 98000-12345" })).await;
    w.post(
        &format!("/tickets/{id}/status"),
        json!({ "status": "resolved" }),
    )
    .await;
    w.post(&format!("/tickets/{id}/feedback"), json!({ "rating": 5 }))
        .await;
    w.ticket(json!({ "subject": "Second", "email": "ASHA@example.com" }))
        .await;
    w.ticket(json!({ "subject": "Someone else", "customer": "Ravi", "email": "ravi@example.com" }))
        .await;
    w.post(
        "/callbacks",
        json!({ "name": "Asha", "phone": "09800012345", "reason": "Call me" }),
    )
    .await;
    w.post(
        "/faq-submissions",
        json!({ "question": "How do refunds work here?", "email": "asha@example.com" }),
    )
    .await;
    let (s, h) = w
        .get("/customer?email=asha@example.com&phone=%2B919800012345")
        .await;
    assert_eq!(s, StatusCode::OK, "{h}");
    assert_eq!(h["name"], "Asha");
    assert_eq!(h["openTickets"], 1);
    assert_eq!(h["rating"], 5.0);
    assert_eq!(h["counts"]["tickets"], 2);
    assert_eq!(h["counts"]["callbacks"], 1);
    assert_eq!(h["counts"]["faq-submissions"], 1);
    let items = h["items"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[0]["module"], "faq-submissions");
    assert!(items[0]["no"].is_null());
    let (_, by_phone) = w.get("/customer?phone=98000%2012345").await;
    assert_eq!(by_phone["items"].as_array().unwrap().len(), 2);
    let (_, none) = w.get("/customer?email=new@example.com").await;
    assert_eq!(none["items"], json!([]));
    assert_eq!(none["email"], "new@example.com");
    assert!(none["rating"].is_null());
    // What they bought in the shop is there too, by email or by phone.
    let order = |status: &str, more: Value| {
        let mut v = json!({ "number": "1001", "status": status, "paymentStatus": "paid", "total": 499.5, "items": "2 x Tea", "email": "Asha@Example.com", "phone": "+91 98000 12345" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    let tell = async |kind: &str, id: &str, at: &str, values: Value| {
        let mut ev = portal_engine::events::Envelope::new(
            kind,
            "ecomm",
            ORG,
            "x@acme.test",
            0,
            json!({ "id": id, "values": values }),
        );
        ev.occurred_at = at.into();
        crate::orders::heard(&w.h.records, &ev).await.unwrap();
    };
    let (one, two) = ("2026-12-01T10:00:00.000Z", "2026-12-02T10:00:00.000Z");
    tell(
        "ecomm.orders.updated",
        "o1",
        two,
        order("shipped", json!({})),
    )
    .await;
    // An older word that comes late changes nothing; test orders and orders without an id are left out.
    tell(
        "ecomm.orders.created",
        "o1",
        one,
        order("pending", json!({})),
    )
    .await;
    tell(
        "ecomm.orders.created",
        "o2",
        one,
        order("pending", json!({ "test": true })),
    )
    .await;
    tell("ecomm.orders.created", "", one, order("pending", json!({}))).await;
    for by in ["email=asha@example.com", "phone=9800012345"] {
        let (_, h) = w.get(&format!("/customer?{by}")).await;
        let orders = h["orders"].as_array().unwrap();
        assert_eq!(orders.len(), 1, "{h}");
        assert_eq!(
            (&orders[0]["status"], &orders[0]["total"]),
            (&json!("shipped"), &json!(499.5))
        );
    }
    tell("ecomm.orders.deleted", "o1", two, json!({})).await;
    let (_, h) = w.get("/customer?email=asha@example.com").await;
    assert_eq!(h["orders"], json!([]));
    for bad in ["/customer", "/customer?phone=12", "/customer?email=nope"] {
        let (s, _) = w.get(bad).await;
        assert!(s.is_client_error(), "{bad}");
    }
    w.closed_to_others(Method::GET, "/customer?email=asha@example.com", None)
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_forms_ask_a_sum_when_settings_say_so() {
    let w = world().await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["sum"] }))
        .await;
    let (_, info) = w.public(Method::GET, "", None).await;
    assert_eq!(info["sum"], true);
    let ask = |sum: &Value, answer: String| json!({ "question": "Do you open on Sunday?", "sum": sum["id"], "sumAnswer": answer });
    let shown = async || {
        let (_, sum) = w.public(Method::GET, "/sum", None).await;
        let said = sum["question"].as_str().unwrap().to_owned();
        let right: i64 = said
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse::<i64>().ok())
            .sum();
        (sum, right)
    };
    let send = async |path: &str, body: Value| w.public(Method::POST, path, Some(body)).await;
    let (sum, right) = shown().await;
    let (s, no) = send("/questions", ask(&sum, (right + 1).to_string())).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{no}");
    assert!(no["fields"]["sumAnswer"].is_string(), "{no}");
    // The right answer comes too late: one sum, one try.
    let (s, _) = send("/questions", ask(&sum, right.to_string())).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (sum, right) = shown().await;
    let (s, done) = send("/questions", ask(&sum, format!(" {right} "))).await;
    assert_eq!(s, StatusCode::CREATED, "{done}");
    let call = json!({ "name": "Asha", "phone": "+91 98765 43210" });
    let (s, no) = send("/callbacks", call).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{no}");
}

#[tokio::test]
async fn the_help_page_is_closed_until_settings_open_it() {
    let w = world().await;
    let ask = json!({ "question": "Where is my order now?" });
    let (s, _) = w.public(Method::GET, "", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.settings(json!({ "publicHelp": true })).await;
    let (s, info) = w.public(Method::GET, "", None).await;
    assert_eq!(s, StatusCode::OK, "{info}");
    assert_eq!(info["org"], "Acme");
    let category = info["problem"]["categories"][0]["value"].clone();

    w.seed("faqs", json!({ "question": "How do I pay?", "answer": "By card.", "category": "general", "active": true }))
        .await;
    w.seed("faqs", json!({ "question": "How do partners pay?", "answer": "Monthly.", "category": "billing", "audience": "partners", "topic": "Money", "active": true }))
        .await;
    w.seed("faqs", json!({ "question": "Old one?", "answer": "Gone.", "category": "general", "active": false }))
        .await;
    let (_, all) = w.public(Method::GET, "/faqs", None).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 2, "{all}");
    assert_eq!(all["categories"].as_array().unwrap().len(), 2);
    assert_eq!(
        all["audiences"],
        json!([{ "value": "partners", "label": "Partners" }])
    );
    let (_, mine) = w
        .public(Method::GET, "/faqs?audience=customers", None)
        .await;
    assert_eq!(mine["items"][0]["question"], "How do I pay?");
    assert_eq!(mine["items"].as_array().unwrap().len(), 1);
    let (_, billing) = w.public(Method::GET, "/faqs?category=billing", None).await;
    assert_eq!(billing["items"][0]["topic"], "Money");
    let (_, found) = w.public(Method::GET, "/faqs?q=partners", None).await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);

    let article = |title: &str, status: &str| json!({ "title": title, "category": "getting-started", "body": "<p>Ten days.</p>", "status": status });
    let shown = w.seed("articles", article("Refunds", "published")).await;
    let draft = w.seed("articles", article("Secret", "draft")).await;
    let (_, list) = w.public(Method::GET, "/articles", None).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["title"], "Refunds");
    let (s, one) = w
        .public(Method::GET, &format!("/articles/{shown}"), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(one["body"], "<p>Ten days.</p>");
    for hidden in [draft.as_str(), "gone"] {
        let (s, _) = w
            .public(Method::GET, &format!("/articles/{hidden}"), None)
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }

    // A bot is thanked and forgotten.
    for path in ["/questions", "/problems", "/callbacks"] {
        let bot = json!({ "website": "http://spam.test", "question": "Buy my things now" });
        let (s, v) = w.public(Method::POST, path, Some(bot)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    assert!(w.all("faq-submissions").await.is_empty());
    assert!(w.all("callbacks").await.is_empty());
    let (s, v) = w
        .public(Method::POST, "/problems", Some(json!({ "reporter": "Asha", "email": "Asha@Example.com", "category": category, "message": "The page shows nothing after I sign in.", "screenshots": ["not-mine"] })))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["reference"], "RPT-000001");
    let report = &w.all("problems").await[0];
    assert_eq!(report["createdBy"], "asha@example.com");
    assert!(!report.to_string().contains("not-mine"));
    let (s, v) = w
        .public(Method::POST, "/callbacks", Some(json!({ "name": "Asha", "phone": "9800012345", "reason": "Refund", "ticket": "not-mine" })))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(v["reference"].as_str().unwrap().starts_with("CB-"));
    assert!(w.all("callbacks").await[0]["values"]["ticket"].is_null());
    // Five forms a minute.
    let mut last = StatusCode::CREATED;
    for _ in 0..6 {
        last =
            w.h.call_with(
                Method::POST,
                &format!("/api/public/o/{ORG}/support/questions"),
                Some(ask.clone()),
                None,
                &[("x-real-ip", "203.0.113.7")],
            )
            .await
            .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    let nobody = "/api/public/o/nobody/support";
    let (s, _) = w.h.call(Method::GET, nobody, None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn visitors_forms_are_checked() {
    let w = world().await;
    let ask = |more: Value| {
        let mut v = json!({ "question": "Where is my order now?" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let (s, _) = w
        .public(Method::POST, "/questions", Some(ask(json!({}))))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "closed");
    w.settings(json!({ "publicHelp": true })).await;
    for (path, body, field) in [
        ("/questions", ask(json!({ "email": "nope" })), "email"),
        ("/callbacks", json!({ "name": "Asha" }), "phone"),
        (
            "/problems",
            json!({ "message": "It is broken since today morning" }),
            "reporter",
        ),
    ] {
        let (s, v) = w.public(Method::POST, path, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{path} {v}");
    }
    let (s, v) = w
        .public(
            Method::POST,
            "/questions",
            Some(ask(json!({ "email": "asha@example.com" }))),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["message"], "Thanks! We will look into your question.");
    let kept = &w.all("faq-submissions").await[0];
    assert_eq!(kept["createdBy"], "asha@example.com");
    w.h.drop().await;
}

#[tokio::test]
async fn ai_reads_callback_reasons() {
    let w = world_with(true).await;
    let check = |reason: &str| w.post("/callbacks/check", json!({ "reason": reason }));
    let long = "x".repeat(501);
    for bad in [" ", long.as_str()] {
        let (s, v) = check(bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    let unclear = json!({ "clear": false, "message": "" }).to_string();
    let ((s, v), _) = tokio::join!(check("asdf"), w.h.ai_reply(ORG, Ok(&unclear), 10));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        json!({ "clear": false, "message": "Please say what the call is about." })
    );
    let clear = json!({ "clear": true, "message": "ignored" }).to_string();
    let ((_, v), _) = tokio::join!(check("Refund"), w.h.ai_reply(ORG, Ok(&clear), 10));
    assert_eq!(v, json!({ "clear": true, "message": "" }));

    // On the public form the check asks the customer again; a failing AI never stops them.
    w.settings(json!({ "publicHelp": true, "callbackAiCheck": true }))
        .await;
    let form = json!({ "name": "Asha", "phone": "9800012345", "reason": "asdf" });
    let ask = w.public(Method::POST, "/callbacks", Some(form.clone()));
    let why = json!({ "clear": false, "message": "What is the call about?" }).to_string();
    let ((s, v), _) = tokio::join!(ask, w.h.ai_reply(ORG, Ok(&why), 10));
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(v["fields"]["reason"], "What is the call about?");
    let ask = w.public(Method::POST, "/callbacks", Some(form));
    let ((s, v), _) = tokio::join!(ask, w.h.ai_reply(ORG, Err("No credit"), 0));
    assert_eq!(s, StatusCode::CREATED, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_with_ai_answers_in_its_words() {
    let w = world_with(true).await;
    let template = "We got it: {{ticket_no}}.";
    w.seed("mailboxes", json!({ "mailbox": "help@acme.com", "ticketType": "support", "active": true, "aiEnabled": true,
        "replyTemplate": template, "slaMinHours": 24, "slaMaxHours": 48 }))
        .await;
    let mail = |thread: &str| {
        w.post("/mail/inbound", json!({ "mailbox": "help@acme.com", "fromEmail": "asha@example.com", "fromName": "Asha", "subject": "Refund", "body": "Where is my refund?", "threadId": thread }))
    };
    let words = Ok("Sorry about the refund, Asha.");
    let ((s, v), _) = tokio::join!(mail("t1"), w.h.ai_reply(ORG, words, 30));
    assert!(s.is_success(), "{v}");
    let reply = &v["reply"]["values"];
    let body = reply["body"].as_str().unwrap();
    assert!(
        body.starts_with("Sorry about the refund, Asha.") && body.contains("Your reference: ST-"),
        "{body}"
    );
    assert_eq!(reply["byAi"], true);
    let ((_, v), _) = tokio::join!(mail("t2"), w.h.ai_reply(ORG, Err("Down"), 0));
    let body = v["reply"]["values"]["body"].as_str().unwrap();
    assert!(body.starts_with("We got it: ST-"), "{v}");

    let preview = || {
        w.post("/mail/preview", json!({ "replyTemplate": template, "slaMinHours": 1, "slaMaxHours": 2, "aiEnabled": true }))
    };
    let ((s, v), _) = tokio::join!(preview(), w.h.ai_reply(ORG, Ok("Hello, on it."), 30));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["byAi"], true);
    let ((_, v), _) = tokio::join!(preview(), w.h.ai_reply(ORG, Err("Down"), 0));
    assert_eq!(v["byAi"], false);
    assert!(v["note"].is_string(), "{v}");

    // The threads panel.
    let (s, t) = w.get("/mail/threads").await;
    assert_eq!(s, StatusCode::OK);
    let items = t["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["subject"], "Refund");
    assert_eq!(items[0]["status"], "open");
    assert_eq!(items[1]["byAi"], true);
    let (_, t) = w.get("/mail/threads?mailbox=another").await;
    assert_eq!(t["items"], json!([]));
    w.closed_to_others(Method::GET, "/mail/threads", None).await;
    w.h.drop().await;
}

#[tokio::test]
async fn topics_in_use_stay_and_faqs_are_checked() {
    let w = world().await;
    let topic = |key: &str| json!({ "label": key, "key": key, "active": true });
    let used = w.seed("learning-topics", topic("basics")).await;
    let empty = w.seed("learning-topics", topic("empty")).await;
    let record = |id: &str| format!("/api/o/{ORG}/m/learning-topics/{id}");
    for (title, says) in [
        ("First video", "1 learning uses this topic."),
        ("Second video", "2 learnings use this topic."),
    ] {
        w.seed("learnings", json!({ "title": title, "topic": used, "videoUrl": "https://cdn.example.com/a.mp4", "status": "draft" }))
            .await;
        let (s, v) =
            w.h.call(Method::DELETE, &record(&used), None, Some(&w.owner))
                .await;
        assert!(s.is_client_error(), "{v}");
        assert!(v["error"].as_str().unwrap().starts_with(says), "{v}");
    }
    let (s, v) =
        w.h.call(Method::DELETE, &record(&empty), None, Some(&w.owner))
            .await;
    assert!(s.is_success(), "{s} {v}");

    let add = |answer: String| {
        let body = json!({ "values": { "question": "How do I pay here?", "answer": answer, "category": "general", "audience": "customers" } });
        w.h.call(
            Method::POST,
            "/api/o/acme/m/faqs",
            Some(body),
            Some(&w.agent),
        )
    };
    let (s, v) = add("x".repeat(5001)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["fields"]["answer"].is_string());
    let (s, v) = add("By card, always.".into()).await;
    assert!(s.is_success(), "{v}");
    w.h.drop().await;
}

fn with(mut v: Value) -> Value {
    v["org"] = json!(ORG);
    v
}

/// The arguments of a write tool.
fn why(v: Value) -> Value {
    let mut v = with(v);
    v["reason"] = json!("Asked by the team");
    v
}

#[tokio::test]
async fn mcp_runs_the_ticket_desk() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<Value> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].clone())
        .collect();
    for t in crate::mcp::tools() {
        assert!(names.contains(&json!(t.name)), "{}", t.name);
    }
    let t = mcp
        .call("support_open_ticket", why(json!({ "subject": "Broken cup", "description": "It came broken.", "email": "asha@example.com", "customer": "Asha" })))
        .await
        .unwrap();
    let id = t["ticket"]["id"].clone();
    assert!(t["ticketNo"].as_str().unwrap().starts_with("ST-"));
    let r = mcp
        .call(
            "support_reply_to_ticket",
            why(json!({ "id": id, "body": "We send a new one." })),
        )
        .await
        .unwrap();
    assert_eq!(r["ticket"]["values"]["status"], "waiting-on-customer");
    let r = mcp
        .call(
            "support_triage_ticket",
            why(json!({ "ticket": id, "priority": "urgent", "assignee": "owner@acme.com" })),
        )
        .await
        .unwrap();
    assert_eq!(r["ticket"]["values"]["assignee"], "owner@acme.com");
    for sort in ["-createdAt", "subject"] {
        let l = mcp
            .call("support_list", with(json!({ "table": "tickets", "sort": sort, "filters": [{ "field": "assignee", "op": "eq", "value": "owner@acme.com" }] })))
            .await
            .unwrap();
        assert_eq!(l["total"], 1);
    }
    let r = mcp
        .call(
            "support_set_ticket_status",
            why(json!({ "ticket": id, "status": "resolved" })),
        )
        .await
        .unwrap();
    assert_eq!(r["ticket"]["values"]["status"], "resolved");
    let r = mcp
        .call("support_rating_link", why(json!({ "ticket": id })))
        .await
        .unwrap();
    assert!(r["url"].as_str().unwrap().contains("/s/"));
    let r = mcp
        .call(
            "support_reopen_ticket",
            why(json!({ "ticket": id, "why": "Still broken" })),
        )
        .await
        .unwrap();
    assert_eq!(r["ticket"]["values"]["status"], "open");
    // Many at once and emails need a yes.
    let mut many = why(json!({ "tickets": [id], "status": "closed" }));
    assert!(
        mcp.call("support_change_tickets", many.clone())
            .await
            .is_err()
    );
    many["confirm"] = json!(true);
    let r = mcp.call("support_change_tickets", many).await.unwrap();
    assert_eq!(r["changed"], 1);
    let r = mcp
        .call("support_get_ticket", with(json!({ "ticket": id })))
        .await
        .unwrap();
    assert_eq!(r["ticket"]["values"]["status"], "closed");
    let r = mcp
        .call(
            "support_transcript",
            with(json!({ "of": "ticket", "id": id })),
        )
        .await
        .unwrap();
    assert!(r["text"].as_str().unwrap().contains("We send a new one."));
    assert!(
        mcp.call(
            "support_transcript",
            with(json!({ "of": "letter", "id": id }))
        )
        .await
        .is_err()
    );
    let r = mcp
        .call(
            "support_email_transcript",
            why(json!({ "of": "ticket", "id": id, "confirm": true })),
        )
        .await
        .unwrap();
    assert_eq!(r["to"], "asha@example.com");
    let r = mcp
        .call(
            "support_customer_history",
            with(json!({ "email": "asha@example.com" })),
        )
        .await
        .unwrap();
    assert_eq!(r["counts"]["tickets"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn mcp_runs_callbacks_chats_and_questions() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let cb = mcp
        .call(
            "support_request_callback",
            why(json!({ "name": "Asha", "phone": "9800012345", "about": "Cup" })),
        )
        .await
        .unwrap();
    assert_eq!(cb["values"]["reason"], "Cup");
    let r = mcp
        .call(
            "support_record_call",
            why(json!({ "callback": cb["id"], "action": "contacted", "durationMinutes": 3 })),
        )
        .await
        .unwrap();
    assert_eq!(r["values"]["durationSeconds"], 180);
    let blank = with(json!({ "about": " " }));
    assert!(
        mcp.call("support_check_callback_reason", blank)
            .await
            .is_err()
    );

    let (_, chat) = w
        .post("/chats", json!({ "visitor": "Meera", "message": "Hello" }))
        .await;
    let chat = &chat["chat"]["id"];
    mcp.call(
        "support_reply_to_chat",
        why(json!({ "id": chat, "body": "Hi Meera" })),
    )
    .await
    .unwrap();
    let r = mcp
        .call("support_get_chat", with(json!({ "chat": chat })))
        .await
        .unwrap();
    assert!(r.to_string().contains("Hi Meera"));
    let r = mcp
        .call("support_chat_to_ticket", why(json!({ "chat": chat })))
        .await
        .unwrap();
    assert_eq!(r["values"]["channel"], "chat");
    let r = mcp
        .call("support_close_chat", why(json!({ "chat": chat })))
        .await
        .unwrap();
    assert_eq!(r["values"]["status"], "closed");

    let ask = |q: &str| w.post("/faq-submissions", json!({ "question": q }));
    let (_, q) = ask("Do you ship to Goa?").await;
    mcp.call("support_publish_question", why(json!({ "submission": q["submission"]["id"], "question": "Do you ship to Goa?", "answer": "Yes, we do ship there." })))
        .await
        .unwrap();
    assert_eq!(w.all("faqs").await.len(), 1);
    let (_, q) = ask("Do you ship to Mars?").await;
    let r = mcp
        .call(
            "support_ignore_question",
            why(json!({ "submission": q["submission"]["id"] })),
        )
        .await
        .unwrap();
    assert_eq!(r["values"]["status"], "ignored");
    let (_, s) = w.get("/settings").await;
    let category = &s["problem"]["categories"][0]["key"];
    let r = mcp
        .call("support_report_problem", why(json!({ "reporter": "Asha", "category": category, "message": "The page shows nothing after I sign in." })))
        .await
        .unwrap();
    assert_eq!(r["reportNo"], "RPT-000001");
    let r = mcp
        .call("support_mail_threads", with(json!({})))
        .await
        .unwrap();
    assert_eq!(r["items"], json!([]));
    w.h.drop().await;
}
