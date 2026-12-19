//! Mails of the connected inboxes and questions the AI assistant handed over, end to end against MongoDB.

use crate::inbox;
use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::schedule::due_now;
use serde_json::{Value, json};

impl World {
    /// Integrations tells a mail; `values` changes the sample.
    async fn told(&self, id: &str, change: Value) {
        let mut values = json!({
            "channel": "email", "connection": "c1", "mailbox": "help@acme.com", "from": "asha@example.com", "name": "Asha",
            "to": ["help@acme.com"], "cc": [], "subject": "Broken cup", "text": "It came broken.", "cut": false,
            "messageId": format!("<{id}@example.com>"), "threadId": null, "inReplyTo": null, "references": null,
            "automated": false, "attachments": [], "at": "2026-12-01T10:00:00Z",
        });
        for (k, v) in change.as_object().unwrap() {
            values[k] = v.clone();
        }
        let data = json!({ "id": id, "title": values["subject"], "changed": [], "source": null, "values": values });
        let mut ev = Envelope::new(
            inbox::EVENT,
            "integrations",
            ORG,
            "integrations@events",
            0,
            data,
        );
        ev.id = format!("inbound-{id}-{}", DateTime::now().timestamp_millis());
        self.h.send(ev).await;
    }

    async fn sweep(&self) {
        due_now(&self.h.records, inbox::SCHEDULE).await.unwrap();
        self.h.run_schedules().await;
    }

    async fn mail(&self, id: &str, change: Value) {
        self.told(id, change).await;
        self.sweep().await;
    }

    async fn rows(&self) -> Vec<Document> {
        let mut rows = self
            .h
            .records
            .db
            .collection::<Document>("_mails")
            .find(doc! {})
            .sort(doc! { "at": 1 })
            .await
            .unwrap();
        let mut out = Vec::new();
        while rows.advance().await.unwrap() {
            out.push(rows.deserialize_current().unwrap());
        }
        out
    }

    async fn counts(&self) -> (usize, usize) {
        let tickets = self.all("tickets").await.len();
        (tickets, self.all("ticket-replies").await.len())
    }

    async fn mailbox(&self, values: Value) -> String {
        let mut v = json!({ "mailbox": "help@acme.com", "ticketType": "support", "active": true, "fromInbox": true, "replyTemplate": "We got it: {{ticket_no}}." });
        for (k, x) in values.as_object().unwrap() {
            v[k] = x.clone();
        }
        self.seed("mailboxes", v).await
    }
}

#[tokio::test]
async fn a_mailbox_reads_its_inbox_only_when_a_manager_says_so() {
    let w = world_with(false).await;
    let id = w.mailbox(json!({ "fromInbox": false })).await;
    w.mail("m1", json!({})).await;
    w.told("m0", json!({ "mailbox": "" })).await;
    assert_eq!(w.counts().await, (0, 0), "off until it is chosen");
    let (_, list) = w.get("/mail/addresses").await;
    assert_eq!(list["inboxes"][0]["mailbox"], "help@acme.com");
    assert_eq!(list["inboxes"][0]["taken"], false);
    assert!(list["inboxes"][0]["lastAt"].is_string());

    // Members cannot switch it on: not with the rule, not through the record API, not with a tool.
    let path = format!("/mailboxes/{id}/rule");
    let rule = |version: i64, on: Value| json!({ "replyTemplate": "{{ticket_no}}", "ticketType": "support", "active": true, "slaMinHours": 1, "slaMaxHours": 2, "fromInbox": on, "version": version });
    let (s, _) = w
        .call(&w.agent, Method::PUT, &path, Some(rule(1, json!(true))))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let record = format!("/api/o/{ORG}/m/mailboxes/{id}");
    let put = |values: Value, version: i64| {
        let record = record.clone();
        let w = &w;
        async move {
            let body = json!({ "values": values, "version": version });
            w.h.call(Method::PUT, &record, Some(body), Some(&w.agent))
                .await
        }
    };
    let base = json!({ "mailbox": "help@acme.com", "ticketType": "support", "replyTemplate": "We got it: {{ticket_no}}.", "active": true });
    let with = |k: &str, v: Value| {
        let mut b = base.clone();
        b[k] = v;
        b
    };
    for (key, value) in [
        ("fromInbox", json!(true)),
        (
            "sortingRules",
            json!("[{\"words\":[\"a\"],\"priority\":\"low\"}]"),
        ),
    ] {
        let (s, v) = put(with(key, value), 1).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][key].is_string(), "{v}");
    }
    let (s, v) = put(with("displayName", json!("Help desk")), 1).await;
    assert_eq!(s, StatusCode::OK, "the rest is open as before: {v}");

    let (s, v) = w
        .call(&w.owner, Method::PUT, &path, Some(rule(2, json!(true))))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["mailbox"]["values"]["fromInbox"], true);
    // A page that does not send the choice leaves it.
    let (_, v) = w
        .call(&w.owner, Method::PUT, &path, Some(rule(3, Value::Null)))
        .await;
    assert_eq!(v["mailbox"]["values"]["fromInbox"], true);
    // Pointing a reading mailbox at another inbox is choosing again.
    let mut other = with("mailbox", json!("boss@acme.com"));
    other["fromInbox"] = json!(true);
    let (s, v) = put(other, 4).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["fields"]["mailbox"].is_string(), "{v}");

    w.mail("m2", json!({})).await;
    assert_eq!(w.counts().await, (1, 1));
    let (_, list) = w.get("/mail/addresses").await;
    assert_eq!(list["inboxes"][0]["taken"], true);

    let mut mcp = w.h.mcp().await;
    let args = |on: bool, yes: bool| json!({ "org": ORG, "reason": "Asked by the team", "mailbox": id, "on": on, "confirm": yes });
    let _ = mcp.call("support_read_inbox", args(false, false)).await;
    w.mail("m3", json!({})).await;
    assert_eq!(w.counts().await.0, 2, "nothing changes without a yes");
    mcp.call("support_read_inbox", args(false, true))
        .await
        .unwrap();
    let list = mcp
        .call("support_list_inboxes", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(list["inboxes"][0]["taken"], false);
    w.mail("m4", json!({})).await;
    assert_eq!(w.counts().await.0, 2);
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
            .call("support_read_inbox", args(true, true))
            .await
            .is_err()
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_mail_opens_a_ticket_and_an_answer_goes_into_it() {
    let w = world_with(false).await;
    w.mailbox(json!({})).await;
    let first = json!({ "cc": ["Ravi@example.com"], "threadId": "t1", "attachments": [{ "name": "cup.jpg", "type": "image/jpeg", "size": 2048 }] });
    w.mail("m1", first.clone()).await;
    let t = w.all("tickets").await.remove(0);
    let id = t["id"].as_str().unwrap().to_owned();
    let v = &t["values"];
    assert_eq!(
        (v["channel"].as_str(), v["email"].as_str()),
        (Some("email"), Some("asha@example.com"))
    );
    assert!(
        v["description"]
            .as_str()
            .unwrap()
            .contains("cup.jpg (2 KB)")
    );
    let no = v["ticketNo"].as_str().unwrap().to_owned();
    let sent = w.sent("auto-reply").await;
    assert_eq!(sent[0]["body"], format!("We got it: {no}."));

    // The same mail again, also through another connection, does nothing; its text is gone.
    w.mail("m1", first.clone()).await;
    w.mail(
        "m1b",
        json!({ "messageId": "<m1@example.com>", "connection": "c2" }),
    )
    .await;
    assert_eq!(w.counts().await, (1, 1));
    assert!(w.rows().await.iter().all(|r| !r.contains_key("letter")));

    // Answers: by the headers, by the conversation, by the number; a person in copy may answer too.
    let close = json!({ "status": "resolved" });
    w.post(&format!("/tickets/{id}/status"), close.clone())
        .await;
    w.mail("m2", json!({ "subject": "Re: Broken cup", "inReplyTo": "<x@acme.com>", "references": "<m1@example.com> <x@acme.com>",
        "text": "Still waiting.\n\nOn Mon, Support wrote:\n> We got it." }))
        .await;
    let (_, d) = w.get(&format!("/tickets/{id}")).await;
    assert_eq!(d["ticket"]["values"]["status"], "open", "it opens again");
    let last = |d: &Value| d["replies"].as_array().unwrap().last().unwrap()["values"].clone();
    assert_eq!(last(&d)["body"], "Still waiting.");
    w.mail("m3", json!({ "from": "ravi@example.com", "name": null, "threadId": "t1", "text": "I was there." }))
        .await;
    let (_, d) = w.get(&format!("/tickets/{id}")).await;
    assert_eq!(last(&d)["author"], "ravi@example.com");
    assert_eq!(last(&d)["authorEmail"], "ravi@example.com");
    w.mail(
        "m4",
        json!({ "subject": format!("Cup [{no}]"), "text": "Any news?" }),
    )
    .await;
    assert_eq!(w.counts().await.0, 1);
    assert_eq!(
        w.sent("auto-reply").await.len(),
        1,
        "only the first one is answered"
    );

    // Somebody else who names the ticket, in every way there is, gets a ticket of their own.
    w.mail("m5", json!({ "from": "mallory@example.com", "subject": format!("Re: [{no}]"), "references": "<m1@example.com>", "threadId": "t1" }))
        .await;
    let tickets = w.all("tickets").await;
    assert_eq!(tickets.len(), 2);
    assert_eq!(tickets[1]["values"]["email"], "mallory@example.com");
    let other = tickets[1]["id"].as_str().unwrap();
    let (_, d) = w.get(&format!("/tickets/{other}")).await;
    let note = last(&d);
    assert_eq!(note["role"], "note");
    assert!(note["body"].as_str().unwrap().contains(&no), "{note}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_ticket_that_closed_long_ago_stays_closed() {
    let w = world_with(false).await;
    w.mailbox(json!({})).await;
    w.settings(json!({ "reopenDays": 0 })).await;
    w.mail("m1", json!({})).await;
    let t = w.all("tickets").await.remove(0);
    let id = t["id"].as_str().unwrap();
    w.post(
        &format!("/tickets/{id}/status"),
        json!({ "status": "closed" }),
    )
    .await;
    let long_ago =
        doc! { "$set": { "values.status": "closed", "values.resolvedAt": "2026-01-01T00:00:00Z" } };
    w.h.records
        .db
        .collection::<Document>("tickets")
        .update_one(doc! { "_id": id }, long_ago)
        .await
        .unwrap();
    w.mail("m2", json!({ "inReplyTo": "<m1@example.com>" }))
        .await;
    assert_eq!(w.counts().await.0, 2);
    w.h.drop().await;
}

#[tokio::test]
async fn machines_and_our_own_addresses_open_nothing() {
    let w = world_with(false).await;
    let id = w.mailbox(json!({})).await;
    w.mailbox(json!({ "mailbox": "sales@acme.com", "fromInbox": false }))
        .await;
    w.told("heard", json!({ "mailbox": "billing@acme.com" }))
        .await;
    w.mail("auto", json!({ "automated": true })).await;
    w.mail("own", json!({ "from": "Sales@acme.com" })).await;
    w.mail("own2", json!({ "from": "billing@acme.com" })).await;
    w.mail("bad", json!({ "from": "nobody" })).await;
    assert_eq!(w.counts().await, (0, 0));
    assert!(w.sent("auto-reply").await.is_empty());
    let why: Vec<String> = w
        .rows()
        .await
        .iter()
        .map(|r| r.get_str("state").unwrap().to_owned())
        .collect();
    assert_eq!(why, ["skipped"; 4]);

    // Paused, or switched off between the mail and the work.
    let set = |v: Document| {
        let db = w.h.records.db.clone();
        let id = id.clone();
        async move {
            db.collection::<Document>("mailboxes")
                .update_one(doc! { "_id": id }, doc! { "$set": v })
                .await
                .unwrap();
        }
    };
    set(doc! { "values.active": false }).await;
    w.mail("paused", json!({})).await;
    set(doc! { "values.active": true }).await;
    w.told("off", json!({})).await;
    set(doc! { "values.fromInbox": false }).await;
    w.sweep().await;
    assert_eq!(w.counts().await, (0, 0));
    w.h.drop().await;
}

#[tokio::test]
async fn a_mail_without_words_and_a_flood_of_them() {
    let w = world_with(false).await;
    w.mailbox(json!({})).await;
    for i in 0..6 {
        w.told(
            &format!("m{i}"),
            json!({ "subject": "", "text": "", "messageId": null }),
        )
        .await;
    }
    w.sweep().await;
    let tickets = w.all("tickets").await;
    assert_eq!(tickets.len(), 6);
    assert_eq!(tickets[0]["values"]["subject"], "Email to support");
    assert_eq!(
        tickets[0]["values"]["description"],
        "(The email has no text.)"
    );
    let sent = w.sent("auto-reply").await;
    let skipped: Vec<_> = sent.iter().filter(|m| m["status"] == "skipped").collect();
    assert_eq!(skipped.len(), 1, "the sixth within the hour is not sent");
    w.h.drop().await;
}

#[tokio::test]
async fn a_mail_that_fails_is_tried_again_and_then_told() {
    let w = world_with(false).await;
    let id = w.mailbox(json!({})).await;
    w.told("m1", json!({})).await;
    let coll = w.h.records.db.collection::<Document>("_mails");
    // Nothing can save a ticket whose category is gone from the list: here, a rule nobody can fulfil.
    let broken = doc! { "$set": { "values.sortingRules": "[{\"words\":[\"broken\"],\"category\":\"no-such\"}]" } };
    let mailboxes = w.h.records.db.collection::<Document>("mailboxes");
    mailboxes
        .update_one(doc! { "_id": &id }, broken)
        .await
        .unwrap();
    for _ in 0..5 {
        w.sweep().await;
        coll.update_many(doc! {}, doc! { "$set": { "free": DateTime::now() } })
            .await
            .unwrap();
    }
    let row = w.rows().await.remove(0);
    assert_eq!(row.get_str("state"), Ok("failed"));
    assert!(!row.contains_key("letter"));
    let m = w.all("mailboxes").await.remove(0);
    let said = m["values"]["lastError"].as_str().unwrap();
    assert!(
        said.starts_with("An email from asha@example.com opened no ticket"),
        "{said}"
    );

    // The next one that works clears it; one whose ticket is there already (a try that broke off) opens no second.
    mailboxes
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "values.sortingRules": null } },
        )
        .await
        .unwrap();
    w.mail("m2", json!({})).await;
    assert!(w.all("mailboxes").await[0]["values"]["lastError"].is_null());
    let again = doc! { "$set": { "state": "new", "free": DateTime::now(), "letter": "{\"mailbox\":\"help@acme.com\"}" } };
    coll.update_one(doc! { "source": "integrations.inbound-emails:m2" }, again)
        .await
        .unwrap();
    w.sweep().await;
    assert_eq!(w.counts().await.0, 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_problem_mailbox_files_reports() {
    let w = world_with(false).await;
    w.mailbox(json!({ "ticketType": "problem" })).await;
    w.mail(
        "m1",
        json!({ "threadId": "t1", "text": "The page shows nothing at all." }),
    )
    .await;
    w.mail(
        "m2",
        json!({ "threadId": "t1", "text": "And still nothing." }),
    )
    .await;
    let reports = w.all("problems").await;
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["values"]["reporter"], "Asha");
    assert!(w.all("tickets").await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn a_question_the_assistant_handed_over_is_a_ticket() {
    let w = world_with(false).await;
    let event = |kind: &str, values: Value| {
        let mut v = json!({ "title": "Can I pay in parts?", "person": "kiran@acme.com", "need": "The article says nothing about it.", "status": "open" });
        for (k, x) in values.as_object().unwrap() {
            v[k] = x.clone();
        }
        let data = json!({ "id": "h1", "title": "Can I pay in parts?", "values": v });
        Envelope::new(
            &format!("ai.assistant-handovers.{kind}"),
            "ai",
            ORG,
            "kiran@acme.com",
            0,
            data,
        )
    };
    w.h.send(event("created", json!({}))).await;
    w.h.send(event("created", json!({}))).await;
    let tickets = w.all("tickets").await;
    assert_eq!(tickets.len(), 1);
    let v = &tickets[0]["values"];
    assert!(v["ticketNo"].as_str().unwrap().starts_with("ST-"));
    assert_eq!(v["subject"], "Can I pay in parts?");
    assert_eq!(v["email"], "kiran@acme.com");
    assert_eq!(
        (&v["channel"], &v["category"]),
        (&json!("app"), &json!("question"))
    );
    let first = w.all("ticket-replies").await;
    assert_eq!(
        first[0]["values"]["body"],
        "The article says nothing about it."
    );

    // Answered in the AI portal: the ticket says so, once.
    w.h.send(event("updated", json!({ "status": "closed" })))
        .await;
    let answered =
        json!({ "status": "answered", "answer": "Yes, in three.", "answeredBy": "owner@acme.com" });
    w.h.send(event("updated", answered.clone())).await;
    w.h.send(event("updated", answered)).await;
    let all = w.all("ticket-replies").await;
    assert_eq!(all.len(), 2);
    assert_eq!(all[1]["values"]["role"], "system");
    let body = all[1]["values"]["body"].as_str().unwrap();
    assert!(
        body.starts_with("owner@acme.com answered") && body.ends_with("Yes, in three."),
        "{body}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_mailbox_knows_whether_its_email_account_works() {
    let w = world_with(false).await;
    w.mailbox(json!({})).await;
    let news = |connection: &str, kind: &str, at: &str, org: &str| {
        let values = json!({ "kind": kind, "connection": connection, "message": format!("{kind}: sign in again"), "title": "Email" });
        let data = json!({ "id": format!("{kind}{at}"), "title": "Email", "values": values });
        let mut ev = Envelope::new(
            inbox::HEALTH,
            "integrations",
            org,
            "integrations@events",
            0,
            data,
        );
        ev.occurred_at = at.into();
        w.h.send(ev)
    };
    let state = async || {
        let (_, v) = w.get("/mail/addresses").await;
        let one = &v["inboxes"][0];
        (one["state"].clone(), one["why"].clone())
    };
    // News that came before the first mail counts too; another organization's and another connection's do not.
    news("c1", "expiring", "2020-01-02T10:00:00.000Z", ORG).await;
    news("c1", "failed", "2020-01-02T12:00:00.000Z", "other").await;
    news("c9", "failed", "2020-01-02T12:00:00.000Z", ORG).await;
    news("c1", "low-balance", "2020-01-02T13:00:00.000Z", ORG).await;
    w.told("m1", json!({})).await;
    assert_eq!(
        state().await,
        (json!("expiring"), json!("expiring: sign in again"))
    );
    news("c1", "failed", "2099-01-03T10:00:00.000Z", ORG).await;
    news("c1", "recovered", "2020-01-03T09:00:00.000Z", ORG).await;
    assert_eq!(
        state().await.0,
        "failed",
        "an older one that comes late changes nothing"
    );
    news("c1", "recovered", "2099-01-03T11:00:00.000Z", ORG).await;
    assert_eq!(state().await, (json!("connected"), Value::Null));
    // A mail that comes through says that it works again.
    w.h.records
        .db
        .collection::<Document>("_connections")
        .update_many(
            doc! {},
            doc! { "$set": { "kind": "failed", "at": "2020-01-01T00:00:00.000Z" } },
        )
        .await
        .unwrap();
    assert_eq!(state().await.0, "failed");
    w.told("m2", json!({})).await;
    assert_eq!(state().await.0, "connected");
    w.h.drop().await;
}
