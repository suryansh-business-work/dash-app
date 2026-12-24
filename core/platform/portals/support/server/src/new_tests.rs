//! Personal links, mail rules and addresses, the customer's own pages, public chat with its assistant, urgent alerts,
//! payments on tickets, alert rules and the learnings list, end to end against MongoDB.

use crate::my_tickets::{LIST, ONE};
use crate::rules::LINK_LEFT_OUT;
use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{member_event, org_event};
use serde_json::{Value, json};

/// Events are written, and a stranger has an organization of their own.
async fn world() -> World {
    let w = world_with(true).await;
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

impl World {
    /// The bodies of the messages handed to Communications: what really leaves, links included.
    async fn leaving(&self) -> Vec<Value> {
        let mut rows = self
            .h
            .records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": "support.outbox.created" })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap();
        let mut out = Vec::new();
        while rows.advance().await.unwrap() {
            let d = rows.deserialize_current().unwrap();
            let ev: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
            if ev["data"]["values"]["status"] == "queued" {
                out.push(ev["data"].clone());
            }
        }
        out
    }

    /// The token of the last personal link that left in a message whose subject starts with `subject`; `nth` from the
    /// start of the message.
    pub async fn token(&self, subject: &str, nth: usize) -> String {
        let all = self.leaving().await;
        let mail = all
            .iter()
            .rev()
            .find(|m| m["title"].as_str().unwrap().starts_with(subject))
            .unwrap_or_else(|| panic!("no mail {subject}: {all:?}"));
        let body = mail["values"]["body"].as_str().unwrap();
        body.split("/s/")
            .nth(nth)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    }

    async fn page(&self, token: &str, body: Option<Value>) -> (StatusCode, Value) {
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        self.h
            .call(method, &format!("/api/t/{token}"), body, None)
            .await
    }

    async fn event(&self, kind: &str, org: &str, values: Value) {
        let source = kind.split('.').next().unwrap();
        let data = json!({ "id": "x1", "title": "x", "values": values });
        self.h
            .send(Envelope::new(kind, source, org, "", 0, data))
            .await;
    }

    async fn ticket_of(&self, id: &str) -> Value {
        self.get(&format!("/tickets/{id}")).await.1
    }
}

fn bodies(detail: &Value) -> Vec<&str> {
    let replies = detail["replies"].as_array().unwrap();
    replies
        .iter()
        .map(|r| r["values"]["body"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn no_record_keeps_a_personal_link() {
    let w = world().await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["tickets"] }))
        .await;
    let id = w.ticket(json!({})).await;
    w.post(
        &format!("/tickets/{id}/status"),
        json!({ "status": "closed" }),
    )
    .await;
    for o in w.all("outbox").await {
        let v = &o["values"];
        let body = v["body"].as_str().unwrap();
        assert!(!body.contains("/s/"), "{body}");
        assert!(body.contains(LINK_LEFT_OUT), "{body}");
        assert_eq!(v["status"], "sending");
    }
    // What leaves is the same message of the same record, with the links in it.
    let sent = w.leaving().await;
    let kept: Vec<Value> = w.all("outbox").await;
    assert_eq!(sent.len(), kept.len());
    for m in &sent {
        assert!(kept.iter().any(|k| k["id"] == m["id"]));
        assert!(m["values"]["body"].as_str().unwrap().contains("/s/"));
    }
    // Its result still finds the record.
    let first = sent[0]["id"].as_str().unwrap();
    let data = json!({ "id": "m1", "title": "", "source": format!("support.outbox:{first}"), "values": { "status": "sent" } });
    w.h.send(Envelope::new(
        "communications.messages.updated",
        "communications",
        ORG,
        "",
        1,
        data,
    ))
    .await;
    let now = w.all("outbox").await;
    let sent = now.iter().find(|o| o["id"] == first).unwrap();
    assert_eq!(sent["values"]["status"], "sent");

    // A link someone pastes into a reply reaches the customer, not the conversation.
    let url = format!("https://support.dashapp.cloud/s/{}", "a".repeat(43));
    let (s, v) = w
        .post(
            &format!("/tickets/{id}/replies"),
            json!({ "body": format!("Rate us: {url}") }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        bodies(&v)
            .last()
            .unwrap()
            .ends_with(&format!("Rate us: {LINK_LEFT_OUT}"))
    );
    let left = w.leaving().await;
    assert!(
        left.last().unwrap()["values"]["body"]
            .as_str()
            .unwrap()
            .contains(&url)
    );
    // The chat has no way to hide it from the team, so it is refused.
    let (_, c) = w
        .post("/chats", json!({ "visitor": "Asha", "message": "Hi" }))
        .await;
    let chat = c["chat"]["id"].as_str().unwrap();
    let (s, v) = w
        .post(&format!("/chats/{chat}/messages"), json!({ "body": url }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn word_rules_sort_an_email_and_mark_a_grievance() {
    let w = world().await;
    let mailbox = w
        .seed("mailboxes", json!({ "mailbox": "help@acme.com", "ticketType": "support", "active": true, "replyTemplate": "We got it: {{ticket_no}}." }))
        .await;
    let path = format!("/mailboxes/{mailbox}/words");
    let rules = json!({ "rules": [
        { "words": ["Complaint", "legal notice"], "category": "grievance", "priority": "high", "assignee": "agent@acme.com" },
        { "words": ["refund"], "category": "billing" },
    ] });
    let put = |who: &str, body: Value| {
        let who = who.to_owned();
        let (w, path) = (&w, &path);
        async move { w.call(&who, Method::PUT, path, Some(body)).await }
    };
    let (s, _) = put(&w.agent, rules.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for bad in [
        json!([{ "words": [], "category": "billing" }]),
        json!([{ "words": ["x"], "category": "not-there" }]),
        json!([{ "words": ["x"], "assignee": "nobody@else.com" }]),
    ] {
        let (s, v) = put(&w.owner, json!({ "rules": bad })).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    let (s, v) = put(&w.owner, rules).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.closed_to_others(Method::PUT, &path, Some(json!({ "rules": [] })))
        .await;

    let mail = |subject: &str, body: &str| {
        w.post("/mail/inbound", json!({ "mailbox": "help@acme.com", "fromEmail": "asha@example.com", "fromName": "Asha", "subject": subject, "body": body }))
    };
    let (s, v) = mail("My order", "This is a formal complaint.").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let t = w.ticket_of(v["ticket"].as_str().unwrap()).await;
    let values = &t["ticket"]["values"];
    assert_eq!(values["category"], "grievance");
    assert_eq!(values["priority"], "high");
    assert_eq!(values["assignee"], "agent@acme.com");
    assert!(bodies(&t).contains(&"Sorted by a mail rule: the email says \"complaint\"."));
    // Legal hears of it: the event that opens the ticket carries the category.
    let made =
        w.h.records
            .db
            .collection::<Document>(OUTBOX)
            .find_one(doc! { "routingKey": "support.tickets.created" })
            .await
            .unwrap()
            .unwrap();
    let ev: Value = serde_json::from_str(made.get_str("body").unwrap()).unwrap();
    assert_eq!(ev["data"]["values"]["category"], "grievance");
    // The colleague it went to is told.
    let told = w.sent("alert").await;
    assert!(
        told.iter().any(|m| m["to"] == "agent@acme.com"
            && m["body"]
                .as_str()
                .unwrap()
                .starts_with("A mail rule assigned")),
        "{told:?}"
    );

    let (_, v) = mail("Where is my refund?", "Please say.").await;
    let t = w.ticket_of(v["ticket"].as_str().unwrap()).await;
    assert_eq!(t["ticket"]["values"]["category"], "billing");
    assert!(t["ticket"]["values"]["assignee"].is_null());
    let (_, v) = mail("Hello", "A question.").await;
    let plain = v["ticket"].as_str().unwrap().to_owned();
    let t = w.ticket_of(&plain).await;
    assert_eq!(t["ticket"]["values"]["category"], "question");

    // Quoting the number answers that ticket, but only for its own customer.
    let no = t["ticketNo"].as_str().unwrap().to_owned();
    let (_, v) = mail(&format!("Re: Hello [{no}]"), "One more thing.").await;
    assert_eq!(v["threaded"], true);
    assert_eq!(v["ticket"]["id"], plain.as_str());
    let (_, v) = w
        .post("/mail/inbound", json!({ "mailbox": "help@acme.com", "fromEmail": "mallory@example.com", "subject": no, "body": "Let me in." }))
        .await;
    assert_ne!(v["ticket"], plain.as_str());

    // The same through a tool; members may not.
    let mut mcp = w.h.mcp().await;
    let r = mcp
        .call("support_set_mail_words", json!({ "org": ORG, "reason": "Asked by the team", "mailbox": mailbox, "rules": [{ "words": ["angry"], "priority": "urgent" }] }))
        .await
        .unwrap();
    assert_eq!(r["rules"][0]["priority"], "urgent");
    // The organization lets everyone use AI apps; a mailbox's rules stay with owners and admins.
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
    let mut member = w.h.mcp_as(ORG, "agent@acme.com", true).await;
    assert!(
        member
            .call("support_set_mail_words", json!({ "org": ORG, "reason": "Asked by the team", "mailbox": mailbox, "rules": [] }))
            .await
            .is_err()
    );
    let (s, v) = put(&w.owner, json!({ "rules": [] })).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["mailbox"]["values"]["sortingRules"].is_null(), "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_provider_posts_emails_to_a_mailboxs_address() {
    let w = world().await;
    let mailbox = w
        .seed("mailboxes", json!({ "mailbox": "help@acme.com", "ticketType": "support", "active": true, "replyTemplate": "We got it: {{ticket_no}}." }))
        .await;
    let path = format!("/mailboxes/{mailbox}/address");
    for method in [Method::POST, Method::DELETE] {
        let (s, _) = w.call(&w.agent, method, &path, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    w.closed_to_others(Method::POST, &path, None).await;
    let make = || async {
        let (s, v) = w.call(&w.owner, Method::POST, &path, None).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        let url = v["url"].as_str().unwrap().to_owned();
        url[url.find("/api/").unwrap()..].to_owned()
    };
    let old = make().await;
    let url = make().await;
    let (_, list) = w.get("/mail/addresses").await;
    let item = &list["items"][0];
    assert_eq!(item["mailbox"], mailbox.as_str());
    assert!(item["since"].is_string() && item["lastUsedAt"].is_null());
    assert!(!list.to_string().contains(url.rsplit('/').next().unwrap()));
    w.closed_to_others(Method::GET, "/mail/addresses", None)
        .await;

    let mail = json!({ "from": "Asha Rao <Asha@Example.com>", "subject": "Broken cup", "text": "It came broken.", "messageId": "<m1>" });
    let send = |to: &str, mail: Value| {
        let to = to.to_owned();
        let w = &w;
        async move { w.h.call(Method::POST, &to, Some(mail), None).await }
    };
    let (s, _) = send(&old, mail.clone()).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "the address before stopped working"
    );
    let (s, v) = send(&url, mail.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "received": true }));
    let tickets = w.all("tickets").await;
    assert_eq!(tickets[0]["values"]["email"], "asha@example.com");
    assert_eq!(tickets[0]["values"]["customer"], "Asha Rao");
    let (_, list) = w.get("/mail/addresses").await;
    assert!(list["items"][0]["lastUsedAt"].is_string());
    let (s, _) = send(&url, json!({ "from": "nobody" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // A paused mailbox says so, a suspended organization takes nothing, a stopped address neither.
    let m =
        w.h.records
            .get(ORG, "mailboxes", &mailbox)
            .await
            .unwrap()
            .unwrap();
    let (s, v) = w
        .call(&w.owner, Method::PUT, &format!("/mailboxes/{mailbox}/rule"), Some(json!({ "replyTemplate": "{{ticket_no}}", "ticketType": "support", "active": false, "slaMinHours": 1, "slaMaxHours": 2, "version": m.version })))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = send(&url, mail.clone()).await;
    assert_eq!(v["received"], false);
    let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = send(&url, mail).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_customer_reads_and_answers_their_tickets() {
    let w = world().await;
    let ask = |email: &str| {
        w.public(
            Method::POST,
            "/tickets/link",
            Some(json!({ "email": email })),
        )
    };
    let (s, _) = ask("asha@example.com").await;
    assert_eq!(s, StatusCode::NOT_FOUND, "the help page is closed");
    w.settings(json!({ "publicHelp": true })).await;
    let (s, _) = ask("asha@example.com").await;
    assert_eq!(s, StatusCode::NOT_FOUND, "the pages are not offered");
    w.settings(json!({ "helpExtras": ["tickets", "nonsense"] }))
        .await;
    let (_, info) = w.public(Method::GET, "", None).await;
    assert_eq!(info["extras"], json!(["tickets"]));

    let id = w.ticket(json!({})).await;
    let other = w.ticket(json!({ "email": "ravi@example.com" })).await;
    w.post(
        &format!("/tickets/{id}/replies"),
        json!({ "body": "We are looking into it." }),
    )
    .await;
    w.post(
        &format!("/tickets/{id}/replies"),
        json!({ "body": "He sounds angry", "role": "note" }),
    )
    .await;

    // The answer never says who is a customer, and one address is not flooded.
    let (_, unknown) = ask("stranger@example.com").await;
    let (s, known) = ask(" ASHA@example.com ").await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(known, unknown);
    ask("asha@example.com").await;
    let bot = json!({ "email": "ravi@example.com", "website": "x" });
    w.public(Method::POST, "/tickets/link", Some(bot)).await;
    let links = w.sent("update").await;
    let links: Vec<_> = links
        .iter()
        .filter(|m| m["subject"] == "Your support tickets")
        .collect();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0]["to"], "asha@example.com");
    for bad in ["", "asha"] {
        let (s, _) = ask(bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }

    let token = w.token("Your support tickets", 1).await;
    let (s, page) = w.page(&token, None).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["kind"], LIST);
    assert_eq!(page["page"]["tickets"].as_array().unwrap().len(), 1);
    assert_eq!(page["page"]["tickets"][0]["subject"], "Refund not received");
    let act = |body: Value| w.page(&token, Some(body));
    assert!(
        w.ticket_of(&id).await["ticket"]["values"]["customerReadAt"].is_null(),
        "seeing the list is not reading"
    );
    let (s, v) = act(json!({ "action": "open", "ticket": id })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let messages = v["result"]["ticket"]["messages"]
        .as_array()
        .or_else(|| v["ticket"]["messages"].as_array())
        .unwrap_or_else(|| panic!("{v}"))
        .clone();
    let said: Vec<(&str, &str)> = messages
        .iter()
        .map(|m| (m["who"].as_str().unwrap(), m["body"].as_str().unwrap()))
        .collect();
    assert_eq!(
        said,
        [
            ("you", "I was charged twice."),
            ("team", "We are looking into it.")
        ]
    );
    assert_eq!(messages[1]["name"], "Support", "never an agent's address");
    let d = w.ticket_of(&id).await;
    assert!(d["ticket"]["values"]["customerReadAt"].is_string());

    for (bad, code) in [
        (
            json!({ "action": "open", "ticket": other }),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({ "action": "erase", "ticket": id }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "action": "reply", "ticket": id, "body": " " }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "action": "rate", "ticket": id, "rating": 5 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "action": "new", "subject": "", "message": "Hi" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "action": "new", "subject": "Long", "message": "x".repeat(10_001) }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (s, v) = act(bad.clone()).await;
        assert_eq!(s, code, "{bad} {v}");
    }
    let (s, v) = act(json!({ "action": "reply", "ticket": id, "body": "Any news?" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let d = w.ticket_of(&id).await;
    assert_eq!(d["ticket"]["values"]["status"], "open");
    assert_eq!(bodies(&d).last(), Some(&"Any news?"));

    // One ticket's own page, from the email about it.
    w.post(
        &format!("/tickets/{id}/status"),
        json!({ "status": "resolved" }),
    )
    .await;
    let one = w.token("Resolved", 1).await;
    let (_, page) = w.page(&one, None).await;
    assert_eq!(page["kind"], ONE);
    assert_eq!(page["page"]["ticket"]["done"], true);
    assert_eq!(page["page"]["ticket"]["mayReply"], true);
    let (s, _) = w
        .page(
            &one,
            Some(json!({ "action": "rate", "ticket": id, "rating": 4 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w
        .page(
            &one,
            Some(json!({ "action": "new", "subject": "Second", "message": "Hi" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(w.ticket_of(&id).await["ticket"]["values"]["rating"], 4);

    // New tickets, with the name they had, until there are too many.
    let new = || act(json!({ "action": "new", "subject": "Second", "message": "Another thing" }));
    let (s, v) = new().await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let tickets = w.all("tickets").await;
    let second = tickets
        .iter()
        .find(|t| t["values"]["subject"] == "Second")
        .unwrap();
    assert_eq!(second["values"]["customer"], "Asha");
    let mut last = StatusCode::OK;
    for _ in 0..10 {
        last = new().await.0;
    }
    assert_eq!(last, StatusCode::UNPROCESSABLE_ENTITY);

    // Taking the pages back closes the links.
    w.settings(json!({ "helpExtras": [] })).await;
    let (s, _) = w.page(&token, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

const START: &str = "/chats";

impl World {
    /// Starts a public chat: its id and the visitor's key.
    pub async fn visitor(&self, message: &str) -> (String, String) {
        let body = json!({ "visitor": "Asha", "message": message });
        let (s, v) = self.public(Method::POST, START, Some(body)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        let chats = self.all("chats").await;
        let made = chats
            .iter()
            .find(|c| c["values"]["chatNo"] == v["chatNo"])
            .unwrap();
        (
            made["id"].as_str().unwrap().to_owned(),
            v["key"].as_str().unwrap().to_owned(),
        )
    }

    pub async fn chat(&self, step: &str, body: Value) -> (StatusCode, Value) {
        self.public(Method::POST, &format!("/chats/{step}"), Some(body))
            .await
    }
}

fn lines(chat: &Value) -> Vec<(&str, &str)> {
    chat["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("{chat}"))
        .iter()
        .map(|m| (m["who"].as_str().unwrap(), m["body"].as_str().unwrap()))
        .collect()
}

#[tokio::test]
async fn a_visitor_chats_with_the_team() {
    let w = world().await;
    let body = json!({ "visitor": "Asha", "message": "Hi" });
    w.settings(json!({ "publicHelp": true })).await;
    let (s, _) = w.public(Method::POST, START, Some(body)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.settings(json!({ "helpExtras": ["chat"], "chatWelcome": "Hello there" }))
        .await;
    for bad in [
        json!({ "visitor": "", "message": "Hi" }),
        json!({ "visitor": "Asha", "message": "" }),
        json!({ "visitor": "Asha", "message": "x".repeat(2001) }),
        json!({ "visitor": "Asha", "message": "Hi", "email": "asha" }),
    ] {
        let (s, v) = w.public(Method::POST, START, Some(bad)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    let bot = json!({ "visitor": "Bot", "message": "Hi", "website": "x" });
    let (s, v) = w.public(Method::POST, START, Some(bot)).await;
    assert_eq!(s, StatusCode::CREATED);
    assert!(v["key"].is_null() && w.all("chats").await.is_empty());

    w.seed(
        "alert-rules",
        json!({ "name": "Chats", "event": "chat-started", "channel": "slack", "destination": "#support", "active": true }),
    )
    .await;
    let (id, key) = w.visitor("Where is my order?").await;
    assert_eq!(w.sent("alert").await.len(), 1);
    let row =
        w.h.records
            .db
            .collection::<Document>("_chat_visitors")
            .find_one(doc! { "_id": &id })
            .await
            .unwrap()
            .unwrap();
    assert_ne!(row.get_str("tokenHash").unwrap(), key);
    let (s, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["welcome"], "Hello there");
    assert_eq!(v["status"], "waiting");
    assert_eq!(v["withAi"], false);
    assert!(v["readAt"].is_null() && v["agent"].is_null());
    for step in ["look", "messages", "assistant", "person", "close", "rating"] {
        let wrong = json!({ "key": "nope", "message": "Hi" });
        let (s, _) = w.chat(step, wrong).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{step}");
    }

    // Typing both ways, and who is there.
    let detail = format!("/chats/{id}");
    w.chat("look", json!({ "key": key, "typing": true })).await;
    let (_, d) = w.get(&detail).await;
    assert_eq!(d["presence"], json!({ "online": true, "typing": true }));
    let (s, v) = w
        .chat("messages", json!({ "key": key, "message": "It is late." }))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, d) = w.get(&detail).await;
    assert_eq!(d["presence"]["typing"], false);
    assert_eq!(d["chat"]["values"]["unread"], 2);
    w.chat("look", json!({ "key": key, "typing": true })).await;
    w.chat("look", json!({ "key": key, "typing": false })).await;
    let (_, d) = w.get(&detail).await;
    assert_eq!(d["presence"]["typing"], false);
    let typing = format!("/chats/{id}/typing");
    let (s, _) = w.post(&typing, json!({})).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    w.closed_to_others(Method::POST, &typing, None).await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(v["typing"], true);

    // Ticks: the agent read it, then the visitor read the answer. No address of a colleague goes out.
    w.post(&format!("/chats/{id}/read"), json!({})).await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert!(v["readAt"].is_string());
    let (_, d) = w.get(&detail).await;
    assert!(d["chat"]["values"]["visitorReadAt"].is_null());
    w.post(
        &format!("/chats/{id}/messages"),
        json!({ "body": "It arrives today." }),
    )
    .await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(v["agent"], "Support");
    assert!(!v.to_string().contains("agent@acme.com"), "{v}");
    assert_eq!(
        lines(&v)[2..],
        [
            ("notice", "Support joined the chat."),
            ("team", "It arrives today.")
        ]
    );
    let (_, d) = w.get(&detail).await;
    assert!(d["chat"]["values"]["visitorReadAt"].is_string());

    // Closing, rating once, and writing again opens it.
    let (s, _) = w.chat("rating", json!({ "key": key, "rating": 2 })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, v) = w.chat("close", json!({ "key": key })).await;
    assert_eq!(v["status"], "closed");
    assert_eq!(v["mayReply"], true);
    let low = json!({ "name": "Low", "event": "low-rating", "channel": "email", "destination": "boss@acme.com", "active": true,
        "message": "Call {{title}} back today.\n{{detail}}" });
    w.seed("alert-rules", low).await;
    let rate = json!({ "key": key, "rating": 2, "comment": "Slow" });
    let (s, v) = w.chat("rating", rate.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["rating"], 2.0);
    let (s, _) = w.chat("rating", rate).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let alerts = w.sent("alert").await;
    let told = alerts.iter().find(|a| a["to"] == "boss@acme.com").unwrap();
    let body = told["body"].as_str().unwrap();
    assert!(
        body.starts_with("Call ") && body.contains(" back today.\n"),
        "{body}"
    );
    assert!(
        !body.contains("{{") && !body.contains("Low rating"),
        "{body}"
    );
    let (_, v) = w
        .chat("messages", json!({ "key": key, "message": "One more" }))
        .await;
    assert_eq!(v["status"], "active");

    // An old key opens nothing.
    let old = DateTime::from_millis(0);
    w.h.records
        .db
        .collection::<Document>("_chat_visitors")
        .update_one(doc! { "_id": &id }, doc! { "$set": { "createdAt": old } })
        .await
        .unwrap();
    let (s, _) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_assistant_answers_until_a_person_is_needed() {
    let w = world().await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["chat"], "chatAi": true }))
        .await;
    for (event, to) in [("chat-started", "#support")] {
        w.seed("alert-rules", json!({ "name": "Chats", "event": event, "channel": "slack", "destination": to, "active": true }))
            .await;
    }
    w.seed("faqs", json!({ "question": "How long does delivery take?", "answer": "Three days.", "category": "general", "active": true }))
        .await;
    let (id, key) = w.visitor("How long is delivery?").await;
    assert!(
        w.sent("alert").await.is_empty(),
        "nobody is called while AI answers"
    );
    let turn = || w.chat("assistant", json!({ "key": key }));
    let reply = json!({ "reply": "It takes three days.", "handoff": false }).to_string();
    let ((s, v), _) = tokio::join!(turn(), w.h.ai_reply(ORG, Ok(&reply), 30));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["withAi"], true);
    assert_eq!(v["messages"][1]["name"], "Assistant");
    assert_eq!(lines(&v)[1], ("ai", "It takes three days."));
    // What it was asked held the FAQ that fits.
    let asked =
        w.h.records
            .db
            .collection::<Document>("_outbox")
            .find_one(doc! { "routingKey": "support.ai-requests.created" })
            .await
            .unwrap()
            .unwrap();
    assert!(asked.get_str("body").unwrap().contains("Three days."));
    // Nothing new to answer: no second answer.
    let (_, v) = turn().await;
    assert_eq!(lines(&v).len(), 2);

    let say = |m: &str| w.chat("messages", json!({ "key": key, "message": m }));
    say("My order 12 is lost!").await;
    let reply = json!({ "reply": "A person will look.", "handoff": true }).to_string();
    let ((_, v), _) = tokio::join!(turn(), w.h.ai_reply(ORG, Ok(&reply), 30));
    assert_eq!(v["withAi"], false);
    assert_eq!(
        lines(&v)[3..],
        [
            ("ai", "A person will look."),
            ("notice", "A person from our team will answer you here.")
        ]
    );
    assert_eq!(w.sent("alert").await.len(), 1);
    say("Hello?").await;
    let (_, v) = turn().await;
    assert_eq!(
        lines(&v).last(),
        Some(&("you", "Hello?")),
        "AI stays out of it"
    );

    // Asked for a person, AI that fails, and a colleague who answers first: each takes the chat from AI.
    let (_, key) = w.visitor("I want a person").await;
    let (_, v) = w.chat("person", json!({ "key": key })).await;
    assert_eq!(v["withAi"], false);
    let (_, v) = w.chat("person", json!({ "key": key })).await;
    assert_eq!(lines(&v).len(), 2, "said once");
    let (_, key) = w.visitor("Opening hours?").await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(v["withAi"], true);
    let ask = w.chat("assistant", json!({ "key": key }));
    let ((s, v), _) = tokio::join!(ask, w.h.ai_reply(ORG, Err("No credit"), 0));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["withAi"], false);
    let (third, key) = w.visitor("Price?").await;
    w.post(
        &format!("/chats/{third}/messages"),
        json!({ "body": "Ten." }),
    )
    .await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(v["withAi"], false);
    assert_eq!(w.sent("alert").await.len(), 3);
    assert_ne!(id, third);
    w.h.drop().await;
}

#[tokio::test]
async fn a_visitor_is_passed_to_crm_once() {
    let w = world().await;
    let (_, c) = w
        .post("/chats", json!({ "visitor": "Guest", "message": "Hi" }))
        .await;
    let id = c["chat"]["id"].as_str().unwrap();
    let path = format!("/chats/{id}/customer");
    let (s, v) = w.post(&path, json!({})).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "nothing to reach them on: {v}"
    );
    let who = json!({ "visitor": "Asha", "phone": "+91 98000 12345" });
    let name = format!("/chats/{id}/visitor");
    w.call(&w.agent, Method::PUT, &name, Some(who)).await;
    let (s, first) = w.post(&path, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert!(first["chat"]["values"]["customerAt"].is_string());
    let mut mcp = w.h.mcp().await;
    let ask = json!({ "org": ORG, "reason": "Asked by the team", "chat": id });
    let again = mcp.call("support_chat_to_customer", ask).await.unwrap();
    assert_eq!(again["version"], first["chat"]["version"], "{again}");
    w.closed_to_others(Method::POST, &path, Some(json!({})))
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn an_agent_writes_down_who_the_visitor_is() {
    let w = world().await;
    let (_, c) = w
        .post("/chats", json!({ "visitor": "Guest", "message": "Hi" }))
        .await;
    assert!(c["presence"].is_null(), "an agent logged it: nobody is on");
    let id = c["chat"]["id"].as_str().unwrap();
    let path = format!("/chats/{id}/visitor");
    let put = |body: Value| w.call(&w.agent, Method::PUT, &path, Some(body));
    for bad in [
        json!({ "visitor": "" }),
        json!({ "visitor": "x".repeat(121) }),
        json!({ "visitor": "Asha", "email": "asha" }),
    ] {
        let (s, v) = put(bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    let full =
        json!({ "visitor": "Asha", "email": "Asha@Example.com", "phone": "+91 98000 12345" });
    let (s, v) = put(full.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["chat"]["values"]["email"], "asha@example.com");
    let (_, h) = w.get("/customer?email=asha@example.com").await;
    assert_eq!(h["counts"]["chats"], 1, "the chat is in their history now");
    w.closed_to_others(Method::PUT, &path, Some(full)).await;
    let mut mcp = w.h.mcp().await;
    let r = mcp
        .call(
            "support_name_chat_visitor",
            json!({ "org": ORG, "reason": "Asked by the team", "chat": id, "name": "Asha Rao" }),
        )
        .await
        .unwrap();
    assert_eq!(r["values"]["visitor"], "Asha Rao");
    assert!(r["values"]["email"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn an_urgent_alert_is_taken_and_resolved() {
    let w = world().await;
    let form = json!({ "name": "Asha", "phone": "+91 98000 12345", "message": "Locked in", "latitude": 18.52, "longitude": 73.85 });
    w.settings(json!({ "publicHelp": true })).await;
    let (s, _) = w.public(Method::POST, "/sos", Some(form.clone())).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.settings(json!({ "helpExtras": ["sos"] })).await;
    w.seed("alert-rules", json!({ "name": "Help", "event": "sos-raised", "channel": "sms", "destination": "+91 90000 00000", "active": true }))
        .await;
    for (bad, field) in [
        (json!({ "name": "Asha" }), "phone"),
        (json!({ "phone": "12" }), "phone"),
        (json!({ "email": "asha" }), "email"),
        (
            json!({ "phone": "9800012345", "message": "x".repeat(1001) }),
            "message",
        ),
        (
            json!({ "phone": "9800012345", "latitude": 91, "longitude": 0 }),
            "latitude",
        ),
        (json!({ "phone": "9800012345", "latitude": 10 }), "latitude"),
    ] {
        let (s, v) = w.public(Method::POST, "/sos", Some(bad)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let mut bot = form.clone();
    bot["website"] = json!("x");
    w.public(Method::POST, "/sos", Some(bot)).await;
    assert!(w.all("sos-alerts").await.is_empty());

    let (s, v) = w.public(Method::POST, "/sos", Some(form)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(v["reference"].as_str().unwrap().starts_with("SOS-"), "{v}");
    let made = &w.all("sos-alerts").await[0];
    assert_eq!(made["values"]["cameFrom"], "web");
    let id = made["id"].as_str().unwrap();
    let out = &w.sent("alert").await[0];
    let body = out["body"].as_str().unwrap();
    assert_eq!(out["to"], "+91 90000 00000");
    assert!(body.starts_with("URGENT: someone needs help: SOS-"));
    assert!(body.contains("+91 98000 12345") && body.contains("mlat=18.52&mlon=73.85"));

    let at = |step: &str| format!("/sos/{id}/{step}");
    for step in ["acknowledge", "resolve", "ticket"] {
        w.closed_to_others(Method::POST, &at(step), Some(json!({ "resolution": "x" })))
            .await;
    }
    let (s, v) = w.post(&at("acknowledge"), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["alert"]["values"]["acknowledgedBy"], "agent@acme.com");
    let told = w.sent("update").await;
    assert_eq!(told[0]["channel"], "sms");
    assert_eq!(told[0]["to"], "+91 98000 12345");
    let (s, _) = w.post(&at("acknowledge"), json!({})).await;
    assert_eq!(s, StatusCode::OK, "taking it twice is fine");
    let (s, v) = w
        .call(&w.owner, Method::POST, &at("acknowledge"), Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");

    let (s, v) = w.post(&at("ticket"), json!({})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["ticket"]["values"]["priority"], "urgent");
    assert_eq!(v["ticket"]["values"]["assignee"], "agent@acme.com");
    let (s, _) = w.post(&at("ticket"), json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);

    for bad in [String::new(), "x".repeat(2001)] {
        let (s, _) = w.post(&at("resolve"), json!({ "resolution": bad })).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let done = json!({ "resolution": "The guard opened the door." });
    let (s, v) = w.post(&at("resolve"), done.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["alert"]["values"]["status"], "resolved");
    for step in ["resolve", "acknowledge"] {
        let (s, _) = w.post(&at(step), done.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }

    // An agent logs one from a call, the app sends one with an email only, tools do the rest.
    let logged = json!({ "phone": "9800012345", "place": "Gate 4" });
    let (s, v) = w.post("/sos", logged.clone()).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["alert"]["values"]["cameFrom"], "agent");
    assert_eq!(v["alert"]["values"]["name"], "Someone");
    w.closed_to_others(Method::POST, "/sos", Some(logged)).await;
    let quick = v["alert"]["id"].as_str().unwrap();
    let (_, v) = w.post(&format!("/sos/{quick}/resolve"), done).await;
    assert_eq!(v["alert"]["values"]["acknowledgedBy"], "agent@acme.com");
    let app = json!({ "email": "ravi@example.com", "app": true });
    w.public(Method::POST, "/sos", Some(app)).await;
    let (_, list) = w
        .post(
            "/table/sos-alerts",
            json!({ "filters": [{ "field": "cameFrom", "op": "eq", "value": "app" }] }),
        )
        .await;
    assert_eq!(list["total"], 1, "{list}");
    let third = list["items"][0]["id"].clone();
    let mut mcp = w.h.mcp().await;
    let why = |v: Value| {
        let mut v = v;
        v["org"] = json!(ORG);
        v["reason"] = json!("Asked by the team");
        v
    };
    let r = mcp
        .call("support_take_urgent_alert", why(json!({ "alert": third })))
        .await
        .unwrap();
    assert_eq!(r["values"]["status"], "acknowledged");
    assert_eq!(w.sent("update").await.last().unwrap()["channel"], "email");
    mcp.call(
        "support_urgent_alert_to_ticket",
        why(json!({ "alert": third })),
    )
    .await
    .unwrap();
    let r = mcp
        .call(
            "support_resolve_urgent_alert",
            why(json!({ "alert": third, "resolution": "Safe" })),
        )
        .await
        .unwrap();
    assert_eq!(r["values"]["resolution"], "Safe");
    let r = mcp
        .call(
            "support_raise_urgent_alert",
            why(json!({ "phone": "9800012345" })),
        )
        .await
        .unwrap();
    assert_eq!(r["values"]["status"], "open");
    w.h.drop().await;
}

#[tokio::test]
async fn a_refund_moves_on_the_ticket_about_it() {
    let w = world().await;
    w.h.send(Envelope::new(
        "finance.payments.updated",
        "finance",
        ORG,
        "",
        0,
        json!({ "id": "p0", "title": "", "values": { "reference": "PAY-1", "status": "success" } }),
    ))
    .await;
    let id = w.ticket(json!({})).await;
    let path = format!("/tickets/{id}/payment");
    let put = |r: &str| {
        w.call(
            &w.agent,
            Method::PUT,
            &path,
            Some(json!({ "reference": r })),
        )
    };
    let (s, _) = put(&"x".repeat(121)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, v) = put(" pay_ABC ").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["ticket"]["values"]["paymentRef"], "pay_ABC");
    assert_eq!(bodies(&v).last(), Some(&"About payment pay_ABC."));
    let n = v["replies"].as_array().unwrap().len();
    let (_, v) = put("pay_ABC").await;
    assert_eq!(
        v["replies"].as_array().unwrap().len(),
        n,
        "the same one again says nothing"
    );
    w.closed_to_others(Method::PUT, &path, Some(json!({ "reference": "x" })))
        .await;

    let pay = |status: &str| json!({ "gatewayPaymentId": "PAY_abc", "reference": "T-9", "status": status });
    w.event("finance.payments.updated", "other", pay("success"))
        .await;
    assert!(w.ticket_of(&id).await["ticket"]["values"]["paymentStatus"].is_null());
    w.event("finance.payments.updated", ORG, pay("partially-refunded"))
        .await;
    w.event("finance.payments.updated", ORG, pay("partially-refunded"))
        .await;
    w.event("finance.payments.updated", ORG, pay("odd")).await;
    let t = w.ticket_of(&id).await;
    assert_eq!(t["ticket"]["values"]["paymentStatus"], "partly-refunded");
    assert_eq!(t["ticket"]["values"]["status"], "open");
    assert_eq!(bodies(&t).last(), Some(&"pay_ABC: partly refunded."));
    assert_eq!(t["replies"].as_array().unwrap().len(), n + 1);
    w.event("finance.payments.updated", ORG, pay("refunded"))
        .await;
    let t = w.ticket_of(&id).await;
    assert_eq!(t["ticket"]["values"]["status"], "resolved");
    let told = w.sent("update").await;
    assert!(
        told.iter()
            .any(|m| m["subject"].as_str().unwrap().starts_with("Refunded:")),
        "{told:?}"
    );

    // A ticket that is done is only noted; an empty reference takes the payment off.
    let mut mcp = w.h.mcp().await;
    let why = |r: &str| json!({ "org": ORG, "reason": "Asked by the team", "ticket": id, "reference": r });
    let r = mcp.call("support_link_payment", why("1001")).await.unwrap();
    assert!(r["ticket"]["values"]["paymentStatus"].is_null());
    let order = json!({ "number": "1001", "paymentStatus": "refunded" });
    w.event("ecomm.orders.updated", ORG, order).await;
    let t = w.ticket_of(&id).await;
    assert_eq!(t["ticket"]["values"]["paymentStatus"], "refunded");
    let told = w.sent("update").await;
    let refunds = told
        .iter()
        .filter(|m| m["subject"].as_str().unwrap().starts_with("Refunded:"));
    assert_eq!(refunds.count(), 1);
    let (_, v) = put("").await;
    assert!(v["ticket"]["values"]["paymentRef"].is_null());
    assert_eq!(bodies(&v).last(), Some(&"No longer about payment 1001."));
    w.h.drop().await;
}

#[tokio::test]
async fn alert_rules_are_checked_and_tested() {
    let w = world().await;
    let module = format!("/api/o/{ORG}/m/alert-rules");
    let rule = |to: &str| json!({ "values": { "name": "Queue", "event": "ticket-created", "channel": "slack", "destination": to, "active": true } });
    let (s, v) =
        w.h.call(
            Method::POST,
            &module,
            Some(rule("#Support Team")),
            Some(&w.owner),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(
        v["fields"]["destination"]
            .as_str()
            .unwrap()
            .starts_with("Enter a Slack channel")
    );
    let (s, v) =
        w.h.call(
            Method::POST,
            &module,
            Some(rule("#support")),
            Some(&w.owner),
        )
        .await;
    assert!(s.is_success(), "{v}");
    let id = v["id"]
        .as_str()
        .or_else(|| v["record"]["id"].as_str())
        .unwrap_or_else(|| panic!("{v}"))
        .to_owned();
    let (_, r) = w.get("/alert-rules/results").await;
    assert_eq!(r["items"], json!({}));
    let path = format!("/alert-rules/{id}/test");
    let (s, v) = w.post(&path, json!({})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["message"]["values"]["to"], "#support");
    assert_eq!(v["message"]["values"]["subject"], "Test alert: Queue");
    w.closed_to_others(Method::POST, &path, None).await;
    w.closed_to_others(Method::GET, "/alert-rules/results", None)
        .await;
    let sent = v["message"]["id"].as_str().unwrap();
    let data = json!({ "id": "m1", "title": "", "source": format!("support.outbox:{sent}"), "values": { "status": "failed", "error": "channel_not_found" } });
    w.h.send(Envelope::new(
        "communications.slack-messages.updated",
        "communications",
        ORG,
        "",
        1,
        data,
    ))
    .await;
    let mut mcp = w.h.mcp().await;
    let r = mcp
        .call("support_alert_results", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(r["items"][&id]["status"], "failed");
    assert_eq!(r["items"][&id]["error"], "channel_not_found");
    let mut again = json!({ "org": ORG, "reason": "Asked by the team", "rule": id });
    assert!(
        mcp.call("support_test_alert", again.clone()).await.is_err(),
        "it sends something"
    );
    again["confirm"] = json!(true);
    mcp.call("support_test_alert", again).await.unwrap();
    let (_, r) = w.get("/alert-rules/results").await;
    assert_eq!(r["items"][&id]["status"], "queued");
    w.h.drop().await;
}

#[tokio::test]
async fn a_learning_is_published_and_deleted_from_the_list() {
    let w = world().await;
    let topic = w
        .seed(
            "learning-topics",
            json!({ "label": "Start", "key": "start" }),
        )
        .await;
    let new = |title: &str| json!({ "title": title, "topic": topic, "videoUrl": "https://cdn.example.com/a.mp4", "durationSec": 60 });
    let mut ids = Vec::new();
    for title in ["One", "Two"] {
        let (s, v) = w.post("/learnings", new(title)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        ids.push(v["learning"]["id"].as_str().unwrap().to_owned());
    }
    let status = format!("/learnings/{}/status", ids[0]);
    let (s, _) = w.post(&status, json!({ "status": "gone" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    for _ in 0..2 {
        let (s, v) = w.post(&status, json!({ "status": "published" })).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["learning"]["values"]["status"], "published");
    }
    w.closed_to_others(Method::POST, &status, Some(json!({ "status": "draft" })))
        .await;
    let one = format!("/learnings/{}", ids[0]);
    w.closed_to_others(Method::DELETE, &one, None).await;
    let (s, _) = w.call(&w.agent, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w.call(&w.agent, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, list) = w.post("/table/learnings", json!({})).await;
    assert_eq!(list["total"], 1);

    let mut mcp = w.h.mcp().await;
    let mut args = json!({ "org": ORG, "reason": "Asked by the team", "learning": ids[1], "status": "published" });
    let r = mcp
        .call("support_publish_learning", args.clone())
        .await
        .unwrap();
    assert_eq!(r["values"]["status"], "published");
    args.as_object_mut().unwrap().remove("status");
    assert!(
        mcp.call("support_delete_learning", args.clone())
            .await
            .is_err()
    );
    args["confirm"] = json!(true);
    mcp.call("support_delete_learning", args).await.unwrap();
    assert!(w.all("learnings").await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn the_pages_may_play_videos_from_elsewhere_and_nothing_else() {
    let w = world().await;
    let res =
        w.h.raw(Method::GET, "/", axum::body::Body::empty(), None, None)
            .await;
    let csp = res.headers()["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("media-src 'self' https:"), "{csp}");
    let directive = |name: &str| {
        csp.split("; ")
            .find(|d| d.starts_with(name))
            .unwrap_or_default()
    };
    assert!(csp.contains("default-src 'self'"), "{csp}");
    // Connections may go to the portals of this platform too, but only to named hosts and this page.
    assert!(
        directive("connect-src")
            .split(' ')
            .all(|s| s == "connect-src"
                || s == "'self'"
                || s.starts_with("http://localhost:")
                || s.starts_with("https://")),
        "{csp}"
    );
    assert!(
        directive("connect-src").contains("'self'") && !directive("connect-src").contains(" *"),
        "{csp}"
    );
    w.h.drop().await;
}
