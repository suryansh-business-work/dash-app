//! Notes sent by standing rules; Communications and Integrations are played by the test.

use super::*;
use crate::notetaker::send_deliveries;
use portal_engine::events::OUTBOX;

const RULE: &str = "/m/meeting-rules";

impl World {
    /// A finished meeting of Asha's, from words given by hand, with the notes the model wrote.
    async fn noted(&self) -> String {
        let body =
            json!({ "title": "Weekly sync", "transcript": { "text": "Asha: We ship on Friday." } });
        let (made, _) = tokio::join!(
            self.book(&self.asha, body),
            self.h.ai_reply(ORG, Ok(NOTES), 400)
        );
        assert_eq!(made.0, StatusCode::CREATED, "{}", made.1);
        made.1["id"].as_str().unwrap().to_owned()
    }

    async fn rule(&self, more: Value) -> (StatusCode, Value) {
        let mut values = json!({ "name": "To the team", "channel": "email", "recipients": ["Team@acme.com"], "parts": ["all"],
            "when": "ready", "timing": "now" });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        self.post(&self.admin, RULE, json!({ "values": values }))
            .await
    }

    async fn sending(&self, all: &[Value]) {
        for more in all {
            let (s, v) = self.rule(more.clone()).await;
            assert_eq!(s, StatusCode::CREATED, "{v}");
        }
    }

    async fn deliveries(&self, id: &str) -> Vec<Value> {
        let path = nt(&format!("/meetings/{id}/deliveries"));
        let (s, v) = self.get(&self.asha, &path).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["items"].as_array().unwrap().clone()
    }

    async fn change(
        &self,
        who: &str,
        id: &str,
        delivery: &Value,
        action: &str,
    ) -> (StatusCode, Value) {
        let path = nt(&format!("/meetings/{id}/deliveries"));
        self.post(
            who,
            &path,
            json!({ "delivery": delivery, "action": action }),
        )
        .await
    }

    async fn sends(&self) {
        send_deliveries(self.h.records.clone()).await.unwrap();
    }

    /// The deliveries Communications was asked to send.
    async fn letters(&self) -> Vec<Envelope> {
        let said = doc! { "routingKey": "ai.meeting-deliveries.created" };
        let outbox = self.h.records.db.collection::<Document>(OUTBOX);
        let mut rows = outbox.find(said).sort(doc! { "_id": 1 }).await.unwrap();
        let mut all = Vec::new();
        while rows.advance().await.unwrap() {
            let row = rows.deserialize_current().unwrap();
            all.push(serde_json::from_str(row.get_str("body").unwrap()).unwrap());
        }
        all
    }

    /// Communications says how the message of a letter goes.
    async fn message(&self, letter: &Envelope, values: Value) {
        let source = format!(
            "ai.meeting-deliveries:{}",
            letter.data["id"].as_str().unwrap()
        );
        let data = json!({ "id": "m1", "title": "", "values": values, "changed": ["status"], "source": source });
        let kind = "communications.messages.updated";
        self.h
            .send(Envelope::new(kind, "communications", ORG, "", 0, data))
            .await;
    }
}

#[tokio::test]
async fn sends_the_notes_by_email_and_shows_how_it_went() {
    let w = world_with_events().await;
    w.sending(&[
        json!({ "toOwner": true, "parts": ["summary", "decisions"] }),
        json!({ "name": "Off", "enabled": false }),
        json!({ "name": "Sales only", "kinds": ["sales"] }),
    ])
    .await;
    let id = w.noted().await;
    let planned = w.deliveries(&id).await;
    let to: Vec<&str> = planned.iter().map(|d| d["to"].as_str().unwrap()).collect();
    assert_eq!(to, ["asha@acme.com", "team@acme.com"], "{planned:?}");
    assert_eq!(
        (&planned[0]["status"], &planned[0]["canCancel"]),
        (&json!("waiting"), &json!(true))
    );

    w.sends().await;
    let letters = w.letters().await;
    assert_eq!(letters.len(), 2);
    let v = &letters[0].data["values"];
    assert_eq!(
        (&v["channel"], &v["subject"], &v["status"]),
        (
            &json!("email"),
            &json!("Meeting notes: Weekly sync"),
            &json!("queued")
        )
    );
    let body = v["body"].as_str().unwrap();
    assert!(
        body.contains("ship on Friday") && body.contains("DECISIONS"),
        "{body}"
    );
    assert!(
        !body.contains("Send the plan"),
        "only the chosen parts: {body}"
    );
    // The row and the trail keep no word of the meeting.
    let mut rows =
        w.h.records
            .db
            .collection::<Document>("_notetaker_deliveries")
            .find(doc! {})
            .await
            .unwrap();
    while rows.advance().await.unwrap() {
        assert!(!format!("{:?}", rows.deserialize_current().unwrap()).contains("Friday"));
    }

    w.message(
        &letters[0],
        json!({ "status": "sent", "sentAt": "2026-12-20T10:00:00.000Z" }),
    )
    .await;
    w.message(&letters[1], json!({ "status": "queued" })).await;
    w.message(
        &letters[1],
        json!({ "status": "failed", "error": "Mailbox full" }),
    )
    .await;
    let mut now = w.deliveries(&id).await;
    now.sort_by_key(|d| d["status"].to_string());
    let failed = &now[0];
    assert_eq!(
        (&failed["error"], &failed["canRetry"]),
        (&json!("Mailbox full"), &json!(true))
    );
    assert_eq!(now[1]["sentAt"], "2026-12-20T10:00:00.000Z");
    assert_eq!(
        w.change(&w.asha, &id, &now[1]["id"], "retry").await.0,
        StatusCode::CONFLICT
    );

    // Again, as a new message. What is still said about the first one changes nothing.
    let (s, v) = w.change(&w.asha, &id, &failed["id"], "retry").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.sends().await;
    let again = w.letters().await;
    assert_eq!(again.len(), 3);
    w.message(&letters[1], json!({ "status": "skipped" })).await;
    let second = again
        .iter()
        .find(|l| l.data["id"].as_str().unwrap().ends_with("-2"))
        .unwrap();
    w.message(second, json!({ "status": "delivered" })).await;
    let now = w.deliveries(&id).await;
    let one = now.iter().find(|d| d["id"] == failed["id"]).unwrap();
    assert_eq!(
        (&one["status"], &one["attempts"]),
        (&json!("delivered"), &json!(2))
    );

    // Writing the notes again sends nothing twice.
    let (again, _) = tokio::join!(
        w.act(&w.asha, &id, "regenerate"),
        w.h.ai_reply(ORG, Ok(NOTES), 400)
    );
    assert_eq!(again.0, StatusCode::OK, "{}", again.1);
    w.sends().await;
    assert_eq!(w.letters().await.len(), 3);
}

#[tokio::test]
async fn waits_for_the_review_and_for_its_time_and_can_be_cancelled() {
    let w = world_with_events().await;
    w.sending(&[
        json!({ "name": "Reviewed", "when": "reviewed", "timing": "delay", "delayMinutes": 5, "channel": "whatsapp",
            "recipients": ["+91 98765 43210"], "template": "meeting_notes", "templateLanguage": "en" }),
        json!({ "name": "Blockers", "parts": ["follow-ups"], "recipients": ["x@acme.com"] }),
    ])
    .await;
    let id = w.noted().await;
    assert_eq!(w.deliveries(&id).await.len(), 1, "not reviewed yet");
    assert_eq!(w.act(&w.asha, &id, "review").await.0, StatusCode::OK);
    let all = w.deliveries(&id).await;
    let later = all
        .iter()
        .find(|d| d["rule"] == "Reviewed")
        .unwrap()
        .clone();
    assert!(
        later["due"].as_str().unwrap() > iso(now_ms()).as_str(),
        "{later}"
    );
    w.sends().await;
    assert_eq!(w.letters().await.len(), 1, "the other one waits");

    // Cancelled, then asked for after all.
    let (s, _) = w.change(&w.asha, &id, &later["id"], "cancel").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        w.change(&w.asha, &id, &later["id"], "cancel").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.change(&w.asha, &id, &later["id"], "retry").await.0,
        StatusCode::OK
    );

    // Changed after the review: it waits until somebody reads the notes again.
    let edited = json!({ "summary": "", "decisions": ["Ship on Monday"] });
    let path = nt(&format!("/meetings/{id}/notes"));
    let (s, v) = w.call(&w.asha, Method::PUT, &path, Some(edited)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.sends().await;
    assert_eq!(w.letters().await.len(), 1);
    assert_eq!(w.act(&w.asha, &id, "review").await.0, StatusCode::OK);
    w.sends().await;
    let sent = w.letters().await;
    let (late, early): (Vec<_>, Vec<_>) = sent
        .iter()
        .partition(|l| l.data["values"]["template"].is_string());
    let v = &late[0].data["values"];
    assert_eq!(
        (&v["template"], &v["templateLanguage"]),
        (&json!("meeting_notes"), &json!("en"))
    );
    assert_eq!(v["body"], "Weekly sync\nDECISIONS - Ship on Monday");

    // Nothing of what the rule sends is in the notes any more; then the rule is gone.
    let blockers = all.iter().find(|d| d["rule"] == "Blockers").unwrap();
    w.message(early[0], json!({ "status": "failed" })).await;
    for (action, status) in [("skipped", "skipped"), ("off", "cancelled")] {
        if action == "off" {
            for r in
                w.h.records
                    .all(ORG, "meeting-rules", &Map::new())
                    .await
                    .unwrap()
            {
                let gone = w
                    .call(&w.admin, Method::DELETE, &format!("{RULE}/{}", r.id), None)
                    .await;
                assert_eq!(gone.0, StatusCode::NO_CONTENT, "{}", gone.1);
            }
        }
        assert_eq!(
            w.change(&w.asha, &id, &blockers["id"], "retry").await.0,
            StatusCode::OK
        );
        w.sends().await;
        let now = w.deliveries(&id).await;
        assert_eq!(
            now.iter().find(|d| d["id"] == blockers["id"]).unwrap()["status"],
            status
        );
    }
}

#[tokio::test]
async fn posts_to_slack_and_keeps_no_words_of_it() {
    let w = world_with_events().await;
    w.sending(&[json!({ "channel": "slack", "recipients": ["#team"] })])
        .await;
    let id = w.noted().await;
    let answer = |kind: &str, _: &str| {
        assert_eq!(kind, "slack.post");
        Ok(json!({ "link": "https://acme.slack.com/p1" }))
    };
    tokio::join!(w.sends(), w.integrations(1, answer));
    let now = w.deliveries(&id).await;
    assert_eq!(
        (&now[0]["status"], &now[0]["link"]),
        (&json!("sent"), &json!("https://acme.slack.com/p1"))
    );
    let asks = w.h.records.db.collection::<Document>("_asks");
    let row = asks
        .find_one(doc! { "kind": "slack.post" })
        .await
        .unwrap()
        .unwrap();
    assert!(!row.contains_key("asked"), "{row}");

    let second = w.noted().await;
    let refuse = |_: &str, _: &str| Err("Slack: no channel by that name.".to_owned());
    tokio::join!(w.sends(), w.integrations(1, refuse));
    let now = w.deliveries(&second).await;
    assert_eq!(now[0]["error"], "Slack: no channel by that name.");

    // Deleting the meeting forgets where it was sent.
    let path = nt(&format!("/meetings/{second}"));
    assert_eq!(
        w.call(&w.asha, Method::DELETE, &path, None).await.0,
        StatusCode::OK
    );
    let rows =
        w.h.records
            .db
            .collection::<Document>("_notetaker_deliveries");
    assert_eq!(
        rows.count_documents(doc! { "meeting": &second })
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn only_managers_make_rules_and_only_who_may_change_a_meeting_sees_its_deliveries() {
    let w = world().await;
    let (s, bad) = w
        .rule(json!({ "recipients": ["nobody"], "timing": "at", "atTime": "9" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad["fields"]["atTime"], "Enter a time such as 18:30.");
    let values = json!({ "name": "Mine", "channel": "email", "recipients": ["me@x.com"], "parts": ["all"], "when": "ready", "timing": "now" });
    let (s, _) = w.post(&w.asha, RULE, json!({ "values": values })).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Without events nothing can go out, and the delivery says so.
    w.sending(&[json!({})]).await;
    let id = w.seed("meetings", json!({ "title": "Old", "status": "completed", "owner": "asha@acme.com", "notesStatus": "ready" })).await;
    let m =
        w.h.records
            .get(ORG, "meetings", &id)
            .await
            .unwrap()
            .unwrap();
    let notes = crate::notetaker::Notes {
        summary: "Done.".into(),
        ..Default::default()
    };
    crate::notetaker::plan_for_test(&w.h.records, ORG, &m, &notes).await;
    w.sends().await;
    let now = w.deliveries(&id).await;
    assert_eq!(now[0]["error"], "Communications is not reachable here.");

    let ravi = w.other_member("ravi@acme.com").await;
    let path = nt(&format!("/meetings/{id}/deliveries"));
    assert_eq!(w.get(&ravi, &path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.change(&ravi, &id, &now[0]["id"], "retry").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.change(&w.asha, &id, &now[0]["id"], "shout").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.change(&w.asha, &id, &json!("nope"), "retry").await.0,
        StatusCode::NOT_FOUND
    );

    // Nobody answered for an hour.
    let rows =
        w.h.records
            .db
            .collection::<Document>("_notetaker_deliveries");
    let old = doc! { "$set": { "status": "sending", "at": now_ms() - 2 * HOUR } };
    rows.update_one(doc! { "meeting": &id }, old).await.unwrap();
    w.sends().await;
    assert_eq!(
        w.deliveries(&id).await[0]["error"],
        "No answer came whether it was sent."
    );

    // The same through an AI app.
    w.opens_mcp().await;
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    let read = asha
        .call("get_meeting_deliveries", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(read["items"][0]["status"], "failed");
    let args = json!({ "org": ORG, "id": id, "delivery": now[0]["id"], "action": "retry", "reason": "It did not arrive" });
    let again = asha.call("change_meeting_delivery", args).await.unwrap();
    assert_eq!(again["items"][0]["status"], "waiting");
}
