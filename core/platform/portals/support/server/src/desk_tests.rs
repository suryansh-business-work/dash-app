//! What helps the team answer in time: canned replies, a drafted reply, the promise to resolve with its warnings and
//! escalations, the opening hours of live chat and who gets a new chat.

use crate::promises::dues;
use crate::routes::settings;
use crate::rules::{iso, now_ms};
use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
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
    let asked = w.h.records.db.collection::<Document>("_outbox");
    let asked = asked
        .find_one(doc! { "routingKey": "support.ai-requests.created" })
        .await
        .unwrap()
        .unwrap();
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

const HOUR: i64 = 3_600_000;

impl World {
    /// Ticket `id` as if it was opened `hours` ago, with the times its priority promises.
    async fn aged(&self, id: &str, hours: f64) {
        let records = &self.h.records;
        let t = records.get(ORG, "tickets", id).await.unwrap().unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let opened = now_ms() - (hours * HOUR as f64) as i64;
        let s = settings(records, ORG).await.unwrap();
        let priority = t.values["priority"].as_str().unwrap();
        let replied = t
            .values
            .get("firstResponseAt")
            .is_some_and(Value::is_string);
        let mut set = doc! { "createdAt": DateTime::from_millis(opened) };
        for (key, at) in dues(&s, priority, opened, replied) {
            set.insert(format!("values.{key}"), at.as_str());
        }
        records
            .coll("tickets")
            .update_one(doc! { "_id": id }, doc! { "$set": set })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_ticket_is_to_be_resolved_by_its_priority() {
    let w = world_with(false).await;
    let bad = json!({ "resolveHighHours": 3000, "resolveLowHours": 0 });
    let (s, v) = w.call(&w.owner, Method::PUT, "/settings", Some(bad)).await;
    assert_eq!(s, WRONG);
    assert!(
        v["fields"]["resolveHighHours"].is_string() && v["fields"]["resolveLowHours"].is_string()
    );
    w.settings(json!({ "resolveUrgentHours": 10, "slaOff": ["low", "odd"] }))
        .await;
    let (_, kept) = w.get("/settings").await;
    let promises =
        json!({ "urgent": 10.0, "high": 24.0, "medium": 72.0, "low": 168.0, "off": ["low"] });
    for (key, value) in promises.as_object().unwrap() {
        assert_eq!(&kept["promises"][key], value);
    }

    // Each state, in the ticket and in the table's filter.
    let soon = w
        .ticket(json!({ "subject": "Soon", "priority": "urgent" }))
        .await;
    w.aged(&soon, 8.0).await;
    let past = w
        .ticket(json!({ "subject": "Past", "priority": "urgent" }))
        .await;
    w.aged(&past, 11.0).await;
    let late = w
        .ticket(json!({ "subject": "Late", "priority": "urgent" }))
        .await;
    w.aged(&late, 11.0).await;
    let met = w
        .ticket(json!({ "subject": "Met", "priority": "urgent" }))
        .await;
    for id in [&late, &met] {
        let to = json!({ "status": "resolved" });
        w.done(Method::POST, &format!("/tickets/{id}/status"), to)
            .await;
    }
    let free = w
        .ticket(json!({ "subject": "Free", "priority": "low" }))
        .await;
    let fresh = w
        .ticket(json!({ "subject": "Fresh", "priority": "high" }))
        .await;
    for (id, state, subject) in [
        (&soon, "due-soon", "Soon"),
        (&past, "overdue", "Past"),
        (&late, "late", "Late"),
        (&met, "met", "Met"),
        (&free, "none", "Free"),
        (&fresh, "on-track", "Fresh"),
    ] {
        let (_, t) = w.get(&format!("/tickets/{id}")).await;
        assert_eq!(t["resolve"]["state"], state, "{t}");
        let only = json!({ "filters": [{ "field": "resolution", "op": "eq", "value": state }] });
        assert_eq!(w.table("tickets", only.clone()).await, [subject]);
        let (_, page) = w.post("/table/tickets", only).await;
        assert_eq!(page["items"][0]["values"]["resolution"], state);
    }
    let two = json!({ "filters": [{ "field": "resolution", "op": "in", "values": ["late", "met"] }], "sort": "subject" });
    assert_eq!(w.table("tickets", two).await, ["Late", "Met"]);
    let nothing = json!({ "filters": [{ "field": "resolution", "op": "in", "values": [] }] });
    assert_eq!(w.table("tickets", nothing).await.len(), 6);
    let odd = json!({ "filters": [{ "field": "resolution", "op": "ne", "value": "late" }] });
    let (s, _) = w.post("/table/tickets", odd).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let first = json!({ "urgentFirst": true, "sort": "subject" });
    assert_eq!(w.table("tickets", first).await[0], "Past");

    // The dashboard counts them with the same filters.
    let (_, board) = w.get("/dashboard").await;
    let number = |list: &str, id: &str| {
        let found = board[list]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id);
        found.unwrap()["value"].clone()
    };
    assert_eq!(
        (number("now", "unresolved"), number("period", "late")),
        (json!(1), json!(1))
    );

    // No promise at all means no first reply is due either; a new priority sets the times again until it is done.
    let (_, t) = w.get(&format!("/tickets/{free}")).await;
    assert_eq!(
        (&t["sla"]["state"], &t["resolve"]["hours"]),
        (&json!("none"), &Value::Null)
    );
    let high = json!({ "priority": "high" });
    let t = w
        .done(
            Method::POST,
            &format!("/tickets/{free}/triage"),
            high.clone(),
        )
        .await;
    assert_eq!(
        (&t["sla"]["state"], &t["resolve"]["hours"]),
        (&json!("on-track"), &json!(24.0))
    );
    let t = w
        .done(Method::POST, &format!("/tickets/{late}/triage"), high)
        .await;
    assert_eq!(t["resolve"]["state"], "late");
    w.h.drop().await;
}

impl World {
    /// The hourly look at promised times.
    async fn hour(&self) {
        crate::overdue::sweep(&self.h.records).await.unwrap();
    }

    /// The alerts by email since the last look, as `(to, body)`, sorted.
    async fn mails(&self) -> Vec<(String, String)> {
        let mut all = Vec::new();
        for m in self.sent("alert").await {
            let word = |key: &str| m[key].as_str().unwrap_or_default().to_owned();
            all.push((word("to"), word("body")));
        }
        self.h
            .records
            .coll("outbox")
            .delete_many(doc! {})
            .await
            .unwrap();
        all.sort();
        all
    }
}

#[tokio::test]
async fn the_team_hears_of_tickets_close_to_a_promised_time_or_past_it() {
    let w = world_with(false).await;
    let rule = json!({ "name": "Late", "event": "ticket-overdue", "channel": "slack", "destination": "#late", "active": true });
    w.seed("alert-rules", rule).await;
    let mine = w
        .ticket(json!({ "subject": "Mine", "assignee": "agent@acme.com" }))
        .await;
    w.aged(&mine, 20.0).await;
    let nobodys = w
        .ticket(json!({ "subject": "Nobody's", "priority": "urgent" }))
        .await;
    w.aged(&nobodys, 9.0).await;
    let waits = w
        .ticket(json!({ "subject": "Waits", "assignee": "agent@acme.com" }))
        .await;
    w.aged(&waits, 90.0).await;
    let to = json!({ "status": "waiting-on-customer" });
    w.done(Method::POST, &format!("/tickets/{waits}/status"), to)
        .await;
    w.ticket(json!({ "subject": "Fresh", "assignee": "agent@acme.com" }))
        .await;
    w.mails().await;

    w.settings(json!({ "slaWarnings": false, "slaEscalate": false }))
        .await;
    let ran = w.h.run_schedules().await;
    assert!(ran.iter().any(|s| s == crate::overdue::SCHEDULE));
    assert!(w.mails().await.is_empty());
    w.settings(json!({ "slaWarnings": true })).await;
    w.hour().await;
    let mails = w.mails().await;
    let of = |to: &str| -> Vec<&str> {
        let theirs = mails.iter().filter(|m| m.0 == to);
        theirs.map(|m| m.1.as_str()).collect()
    };
    let agent = of("agent@acme.com");
    assert_eq!(agent.len(), 1, "{mails:?}");
    assert!(
        agent[0].contains("Mine: first reply overdue")
            && agent[0].contains("Mine: to be resolved soon")
    );
    assert!(
        agent[0].contains("Nobody's: past its time to resolve")
            && agent[0].contains("nobody has it")
    );
    assert!(!agent[0].contains("Waits") && !agent[0].contains("Fresh"));
    let owner = of("owner@acme.com");
    assert!(owner[0].contains("Nobody's") && !owner[0].contains("Mine"));
    assert_eq!(of("#late").len(), 3);

    // Once a day: the next hour says nothing about them, and a long list is cut.
    w.hour().await;
    assert!(w.mails().await.is_empty());
    for n in 0..22 {
        let id = w
            .ticket(json!({ "subject": format!("N{n}"), "assignee": "agent@acme.com" }))
            .await;
        w.aged(&id, 5.0).await;
    }
    w.mails().await;
    w.hour().await;
    let mails = w.mails().await;
    let long = mails.iter().find(|m| m.0 == "agent@acme.com").unwrap();
    assert!(long.1.contains("And 2 more."), "{}", long.1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_ticket_is_escalated_by_hand_and_once_by_itself() {
    let w = world_with(false).await;
    let id = w.ticket(json!({ "assignee": "owner@acme.com" })).await;
    w.mails().await;
    let path = format!("/tickets/{id}/escalate");
    for reason in [json!({}), json!({ "reason": "x".repeat(501) })] {
        let (s, v) = w.post(&path, reason).await;
        assert_eq!(s, WRONG);
        assert!(v["fields"]["reason"].is_string());
    }
    let why = json!({ "reason": "He waits since Monday" });
    let t = w.done(Method::POST, &path, why.clone()).await;
    let v = &t["ticket"]["values"];
    assert_eq!(
        (&v["priority"], &v["escalation"]),
        (&json!("urgent"), &json!(1))
    );
    assert_eq!(
        (&t["sla"]["hours"], &t["resolve"]["hours"]),
        (&json!(1.0), &json!(8.0))
    );
    let note = &t["replies"].as_array().unwrap().last().unwrap()["values"];
    assert_eq!(note["role"], "note");
    assert!(
        note["body"]
            .as_str()
            .unwrap()
            .contains("He waits since Monday")
    );
    let mails = w.mails().await;
    assert_eq!((mails.len(), mails[0].0.as_str()), (1, "owner@acme.com"));
    // The one who has it is not told of their own doing, and urgent stays urgent.
    let (s, t) = w
        .call(&w.owner, Method::POST, &path, Some(why.clone()))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t["ticket"]["values"]["priority"], "urgent");
    assert_eq!(t["ticket"]["values"]["escalation"], 2.0);
    assert!(w.mails().await.is_empty());
    let done = json!({ "status": "resolved" });
    w.done(Method::POST, &format!("/tickets/{id}/status"), done)
        .await;
    assert_eq!(w.post(&path, why.clone()).await.0, WRONG);
    w.closed_to_others(Method::POST, &path, Some(why)).await;

    // By itself: only one that went past a time in the last day, once, and only while Settings has it on.
    let late = w.ticket(json!({ "priority": "medium" })).await;
    w.aged(&late, 30.0).await;
    let old = w.ticket(json!({ "priority": "medium" })).await;
    w.aged(&old, 200.0).await;
    let level = async |id: &str| {
        let v = w.get(&format!("/tickets/{id}")).await.1;
        let v = &v["ticket"]["values"];
        (
            v["escalation"].as_f64(),
            v["priority"].as_str().unwrap().to_owned(),
        )
    };
    w.settings(json!({ "slaEscalate": false })).await;
    w.hour().await;
    assert_eq!(level(&late).await, (None, "medium".to_owned()));
    w.settings(json!({ "slaEscalate": true, "slaWarnings": false }))
        .await;
    w.hour().await;
    w.hour().await;
    assert_eq!(level(&late).await, (Some(1.0), "high".to_owned()));
    assert_eq!(level(&old).await, (None, "medium".to_owned()));

    let mut mcp = w.h.mcp().await;
    let args =
        json!({ "org": ORG, "reason": "Asked by the team", "ticket": old, "why": "Too old" });
    let t = mcp.call("support_escalate_ticket", args).await.unwrap();
    assert_eq!(t["ticket"]["values"]["priority"], "high");
    w.h.drop().await;
}

/// A week that is open at no time, or all the time.
fn week(open: bool) -> Value {
    let day = json!({ "open": open, "from": "00:00", "to": "00:00" });
    Value::Array(vec![day; 7])
}

#[tokio::test]
async fn outside_the_opening_hours_ai_answers_and_the_visitor_reads_so() {
    let w = world_with(true).await;
    let bad = json!({ "chatDays": [{ "from": "9" }], "chatOffline": "x".repeat(501) });
    let (s, v) = w.call(&w.owner, Method::PUT, "/settings", Some(bad)).await;
    assert_eq!(s, WRONG);
    assert!(v["fields"]["chatDays"].is_string() && v["fields"]["chatOffline"].is_string());
    for zone in ["Mars/Base", ""] {
        let (s, v) = w
            .call(
                &w.owner,
                Method::PUT,
                "/settings",
                Some(json!({ "chatZone": zone })),
            )
            .await;
        assert_eq!(s, WRONG);
        assert!(v["fields"]["chatZone"].is_string());
    }
    w.settings(json!({
        "publicHelp": true, "helpExtras": ["chat"], "chatHoursOn": true, "chatZone": "Europe/London",
        "chatDays": week(true), "chatOffline": "Back at nine.",
    }))
    .await;
    let (_, page) = w.public(Method::GET, "", None).await;
    assert_eq!(page["chatAway"], Value::Null);
    let (open, key) = w.visitor("Hi").await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!((&v["away"], &v["withAi"]), (&Value::Null, &json!(false)));

    w.settings(json!({ "chatDays": week(false) })).await;
    let (_, page) = w.public(Method::GET, "", None).await;
    assert_eq!(page["chatAway"], "Back at nine.");
    let (closed, key) = w.visitor("Hello?").await;
    assert_ne!(open, closed);
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(
        (&v["away"], &v["withAi"]),
        (&json!("Back at nine."), &json!(true))
    );
    let said = json!({ "reply": "Hello Asha", "handoff": false }).to_string();
    let ((s, v), _) = tokio::join!(
        w.chat("assistant", json!({ "key": key })),
        w.h.ai_reply(ORG, Ok(&said), 5)
    );
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v.to_string().contains("Hello Asha"));
    let (_, v) = w.chat("person", json!({ "key": key })).await;
    assert_eq!(v["withAi"], false);
    assert!(
        v.to_string()
            .contains("will answer you here when it is back")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_new_chat_goes_to_the_freest_colleague() {
    let w = world_with(false).await;
    let stranger = json!({ "chatAgents": ["someone@else.com"] });
    let (s, v) = w
        .call(&w.owner, Method::PUT, "/settings", Some(stranger))
        .await;
    assert_eq!(s, WRONG);
    assert!(v["fields"]["chatAgents"].is_string());
    let crowd: Vec<String> = (0..21).map(|n| format!("a{n}@acme.com")).collect();
    let crowd = json!({ "chatAgents": crowd });
    let (s, _) = w
        .call(&w.owner, Method::PUT, "/settings", Some(crowd))
        .await;
    assert_eq!(s, WRONG);
    w.settings(json!({ "publicHelp": true, "helpExtras": ["chat"] }))
        .await;
    let (free, _) = w.visitor("Nobody takes chats").await;
    let agent_of = async |id: &str| {
        let chat = w.get(&format!("/chats/{id}")).await.1;
        let v = &chat["chat"]["values"];
        assert_eq!(v["status"], "waiting");
        v["agent"].as_str().unwrap_or_default().to_owned()
    };
    assert_eq!(agent_of(&free).await, "");
    let here = w.done(Method::POST, "/here", json!({})).await;
    assert_eq!(here["takesChats"], false);
    w.closed_to_others(Method::POST, "/here", Some(json!({})))
        .await;

    // Nobody has a page open: the first of them hears by email, and the next chat goes to the other.
    w.settings(
        json!({ "chatAgents": ["Agent@acme.com", "agent@acme.com ", "", "owner@acme.com"] }),
    )
    .await;
    let (_, kept) = w.get("/settings").await;
    assert_eq!(
        kept["chatAgents"],
        json!(["agent@acme.com", "owner@acme.com"])
    );
    w.mails().await;
    let (one, _) = w.visitor("One").await;
    let first = agent_of(&one).await;
    let mails = w.mails().await;
    assert_eq!((mails.len(), &mails[0].0), (1, &first));
    assert!(mails[0].1.contains("writes: One"));
    let (two, _) = w.visitor("Two").await;
    assert_ne!(agent_of(&two).await, first);
    w.mails().await;

    // Whoever has a page open goes first, however many chats they have, and gets no email.
    let here = w.done(Method::POST, "/here", json!({})).await;
    assert_eq!(here["takesChats"], true);
    for n in 0..2 {
        let (id, _) = w.visitor(&format!("More {n}")).await;
        assert_eq!(agent_of(&id).await, "agent@acme.com");
    }
    assert!(w.mails().await.is_empty());

    // The visitor hears a name only when somebody picks the chat up, and that may be anyone.
    let (given, key) = w.visitor("Hello").await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert_eq!(
        (&v["agent"], &v["status"]),
        (&Value::Null, &json!("waiting"))
    );
    let claim = format!("/chats/{given}/claim");
    let (s, v) = w
        .call(&w.owner, Method::POST, &claim, Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::OK);
    let v = &v["chat"]["values"];
    assert_eq!(
        (&v["agent"], &v["status"]),
        (&json!("owner@acme.com"), &json!("active"))
    );
    // Once picked up it stays with them.
    let v = w.done(Method::POST, &claim, json!({})).await;
    assert_eq!(v["chat"]["values"]["agent"], "owner@acme.com");
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert!(v["agent"].is_string());

    // Not while AI has it, and not outside the opening hours.
    w.settings(json!({ "chatHoursOn": true, "chatDays": week(false) }))
        .await;
    let (id, key) = w.visitor("Late").await;
    assert_eq!(agent_of(&id).await, "");
    w.chat("person", json!({ "key": key })).await;
    assert_eq!(agent_of(&id).await, "");
    w.settings(json!({ "chatHoursOn": false, "chatAi": true }))
        .await;
    let (id, key) = w.visitor("Now").await;
    assert_eq!(agent_of(&id).await, "");
    w.chat("person", json!({ "key": key })).await;
    assert_eq!(agent_of(&id).await, "agent@acme.com");
    w.h.drop().await;
}

impl World {
    /// Chat `id` as if nobody wrote for `minutes`, then a look of the chat clock.
    async fn quiet(&self, id: &str, minutes: i64) -> Value {
        let at = iso(now_ms() - minutes * 60_000);
        let set = doc! { "$set": { "values.lastMessageAt": at } };
        let chats = self.h.records.coll("chats");
        chats.update_one(doc! { "_id": id }, set).await.unwrap();
        crate::chat_clock::sweep(&self.h.records).await.unwrap();
        self.get(&format!("/chats/{id}")).await.1
    }
}

#[tokio::test]
async fn ai_steps_in_for_a_visitor_who_waits_and_a_quiet_chat_closes() {
    let w = world_with(true).await;
    let bad = json!({ "chatAiAfter": 10, "chatIdleMinutes": 2000 });
    let (s, v) = w.call(&w.owner, Method::PUT, "/settings", Some(bad)).await;
    assert_eq!(s, WRONG);
    assert!(v["fields"]["chatAiAfter"].is_string() && v["fields"]["chatIdleMinutes"].is_string());
    w.settings(json!({ "publicHelp": true, "helpExtras": ["chat"] }))
        .await;
    let (id, key) = w.visitor("Where is my order?").await;
    assert_eq!(w.quiet(&id, 90).await["chat"]["values"]["withAi"], false);

    // AI steps in, answers although our own line came last, and does not come back after it gave the chat away.
    w.settings(json!({ "chatAiAfter": 60, "chatIdleMinutes": 30, "chatTranscript": true }))
        .await;
    let ran = w.h.run_schedules().await;
    assert!(ran.iter().any(|s| s == crate::chat_clock::SCHEDULE));
    let (fresh, _) = w.visitor("Just now").await;
    crate::chat_clock::sweep(&w.h.records).await.unwrap();
    let (_, v) = w.get(&format!("/chats/{fresh}")).await;
    assert_eq!(
        (&v["chat"]["values"]["withAi"], &v["closesAt"]),
        (&json!(false), &Value::Null)
    );
    let (_, v) = w.get(&format!("/chats/{id}")).await;
    assert_eq!(v["chat"]["values"]["withAi"], true);
    let last = v["messages"].as_array().unwrap().last().unwrap()["values"]["body"].clone();
    assert!(
        last.as_str()
            .unwrap()
            .contains("AI assistant helps you meanwhile")
    );
    let said = json!({ "reply": "A person will look.", "handoff": true }).to_string();
    let ((s, v), _) = tokio::join!(
        w.chat("assistant", json!({ "key": key })),
        w.h.ai_reply(ORG, Ok(&said), 5)
    );
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["withAi"], false);
    let again = json!({ "key": key, "message": "Hello?" });
    w.chat("messages", again).await;
    let v = w.quiet(&id, 90).await;
    assert_eq!(
        (
            &v["chat"]["values"]["withAi"],
            &v["chat"]["values"]["status"]
        ),
        (&json!(false), &json!("waiting"))
    );

    // Once answered, a quiet chat closes and goes to the visitor's address. One an agent wrote down stays.
    let reply = json!({ "body": "It is on its way." });
    w.done(
        Method::POST,
        &format!("/chats/{id}/messages"),
        reply.clone(),
    )
    .await;
    let (_, v) = w.chat("look", json!({ "key": key })).await;
    assert!(v["closesAt"].is_string());
    let who = json!({ "visitor": "Asha", "email": "asha@example.com" });
    w.done(Method::PUT, &format!("/chats/{id}/visitor"), who)
        .await;
    assert_eq!(w.quiet(&id, 29).await["chat"]["values"]["status"], "active");
    assert_eq!(w.quiet(&id, 31).await["chat"]["values"]["status"], "closed");
    let sent = w.sent("transcript").await;
    assert_eq!(
        (sent.len(), &sent[0]["to"]),
        (1, &json!("asha@example.com"))
    );
    let own = json!({ "visitor": "Walk-in", "message": "Hi" });
    let own = w.done(Method::POST, "/chats", own).await;
    let own = own["chat"]["id"].as_str().unwrap().to_owned();
    w.done(Method::POST, &format!("/chats/{own}/messages"), reply)
        .await;
    assert_eq!(
        w.quiet(&own, 90).await["chat"]["values"]["status"],
        "active"
    );
    w.h.drop().await;
}
