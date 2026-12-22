//! A yes for a ticket, the playbook, and alerts about surveys, bookings and new partners.

use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    /// All that the last event of a kind says.
    async fn news(&self, kind: &str) -> Value {
        let outbox = self.h.records.db.collection::<Document>("_outbox");
        let last = outbox
            .find_one(doc! { "routingKey": kind })
            .sort(doc! { "createdAt": -1, "_id": -1 });
        let last = last.await.unwrap().expect("an event");
        let e: Value = serde_json::from_str(last.get_str("body").unwrap()).unwrap();
        e["data"].clone()
    }

    async fn hear(&self, kind: &str, org: &str, data: Value) {
        let from = kind.split('.').next().unwrap();
        self.h
            .send(Envelope::new(kind, from, org, "", 0, data))
            .await;
    }

    async fn decide(&self, org: &str, source: &Value, status: &str) {
        let values = json!({ "status": status, "reviewedBy": "owner@acme.com", "reviewNotes": "Only this once" });
        let data = json!({ "id": "a1", "values": values, "source": source });
        self.hear("admin.approvals.updated", org, data).await;
    }

    async fn said(&self, id: &str) -> (Value, Vec<String>) {
        let (_, v) = self.get(&format!("/tickets/{id}")).await;
        let lines = v["replies"].as_array().unwrap().iter();
        let lines = lines.map(|r| r["values"]["body"].as_str().unwrap().to_owned());
        (v["ticket"]["values"]["approval"].clone(), lines.collect())
    }
}

fn source(asked: &Value) -> Value {
    json!(format!("support:{}", asked["ref"].as_str().unwrap()))
}

#[tokio::test]
async fn a_ticket_gets_its_yes_from_admin() {
    let w = world_with(true).await;
    let id = w.ticket(json!({})).await;
    let path = format!("/tickets/{id}/approval");
    let ask = json!({ "what": "Give 20 back", "why": "We charged twice", "kind": "refund" });
    let (s, v) = w
        .post(
            &path,
            json!({ "what": " ", "why": "x".repeat(2001), "kind": "gift" }),
        )
        .await;
    assert_eq!(s, WRONG);
    for key in ["what", "why", "kind"] {
        assert!(v["fields"][key].is_string(), "{key} {v}");
    }
    let (s, _) = w.call(&w.agent, Method::DELETE, &path, None).await;
    assert_eq!(s, WRONG, "nothing to take back");
    let (s, v) = w.post(&path, ask.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["ticket"]["values"]["approval"], "pending");
    assert_eq!(w.post(&path, ask).await.0, WRONG, "one at a time");
    let asked = w.news("support.approval-requests.asked").await;
    assert_eq!(asked["requestedBy"], "agent@acme.com");
    assert_eq!(asked["type"], "refund");
    assert_eq!(asked["link"], format!("/o/{ORG}/tickets?ticket={id}"));
    assert!(asked["title"].as_str().unwrap().contains("Give 20 back"));

    let mine = source(&asked);
    for (org, source, status) in [
        (ORG, &json!("hr:1"), "approved"),
        (ORG, &json!(null), "approved"),
        (ORG, &json!("support:nobody"), "approved"),
        ("other", &mine, "approved"),
        (ORG, &mine, "pending"),
    ] {
        w.decide(org, source, status).await;
        assert_eq!(w.said(&id).await.0, "pending");
    }
    w.decide(ORG, &mine, "approved").await;
    w.decide(ORG, &mine, "denied").await;
    let (state, lines) = w.said(&id).await;
    assert_eq!(state, "approved", "the first answer counts");
    let last = lines.last().unwrap();
    assert_eq!(
        last,
        "Approved by owner@acme.com: Give 20 back. Only this once"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_request_goes_with_its_ticket() {
    let w = world_with(true).await;
    let id = w.ticket(json!({})).await;
    let path = format!("/tickets/{id}/approval");
    let ask = json!({ "what": "Free month", "why": "Long wait", "kind": "other" });
    w.call(
        &w.agent,
        Method::PUT,
        &format!("/tickets/{id}/payment"),
        Some(json!({ "reference": "PAY-1" })),
    )
    .await;
    w.post(&path, ask.clone()).await;
    let asked = w.news("support.approval-requests.asked").await;
    assert!(asked["details"].as_str().unwrap().contains("PAY-1"));
    let (s, v) = w.call(&w.agent, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let closed = w.news("support.approval-requests.closed").await;
    assert_eq!(closed["ref"], asked["ref"]);

    // A no without a word of who and why still says no.
    w.post(&path, ask.clone()).await;
    let asked = w.news("support.approval-requests.asked").await;
    let data = json!({ "values": { "status": "denied" }, "source": source(&asked) });
    w.hear("admin.approvals.updated", ORG, data).await;
    let (state, lines) = w.said(&id).await;
    assert_eq!(state, "denied");
    assert_eq!(lines.last().unwrap(), "Denied by Admin: Free month.");

    // A resolved ticket needs no answer.
    w.post(&path, ask).await;
    let asked = w.news("support.approval-requests.asked").await;
    w.post(
        &format!("/tickets/{id}/status"),
        json!({ "status": "resolved" }),
    )
    .await;
    let closed = w.news("support.approval-requests.closed").await;
    assert_eq!(closed["ref"], asked["ref"]);
    assert_eq!(w.said(&id).await.0, "withdrawn");

    let mut mcp = w.h.mcp().await;
    let id = w.ticket(json!({})).await;
    let mut args = json!({ "org": ORG, "reason": "Asked by the team", "ticket": id, "what": "A gift", "why": "Loyal", "kind": "expense" });
    let v = mcp
        .call("support_ask_approval", args.clone())
        .await
        .unwrap();
    assert_eq!(v["ticket"]["values"]["approval"], "pending");
    for k in ["what", "why", "kind"] {
        args.as_object_mut().unwrap().remove(k);
    }
    let v = mcp.call("support_withdraw_approval", args).await.unwrap();
    assert_eq!(v["ticket"]["values"]["approval"], "withdrawn");
    w.h.drop().await;
}

#[tokio::test]
async fn the_playbook_answers_the_team_and_says_when_it_cannot() {
    let w = world_with(true).await;
    let entry = async |question: &str, answer: &str, more: Value| {
        let mut v = json!({ "question": question, "answer": answer, "category": "pricing" });
        let more = more.as_object().unwrap().clone();
        v.as_object_mut().unwrap().extend(more);
        w.seed("playbook", v).await
    };
    let price = entry(
        "What does it cost?",
        "Nothing for the first month.",
        json!({ "tags": ["price", "fee"] }),
    )
    .await;
    entry("Old price", "Ten a month.", json!({ "active": false })).await;
    let ask = |q: &str| w.post("/playbook/ask", json!({ "question": q }));
    for bad in [String::new(), "x".repeat(501)] {
        assert_eq!(ask(&bad).await.0, WRONG);
    }
    let unknown = json!({ "known": false, "answer": crate::playbook::UNKNOWN, "sources": [] });
    // Nothing fits: nobody asks AI.
    assert_eq!(ask("Where are you from?").await.1, unknown);

    let good =
        json!({ "known": true, "answer": " The first month is free. ", "sources": [1, 1, 9, 0] })
            .to_string();
    let ((s, v), _) = tokio::join!(ask("Which fee is there?"), w.h.ai_reply(ORG, Ok(&good), 10));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        json!({ "known": true, "answer": "The first month is free.", "sources": [{ "id": price, "question": "What does it cost?" }] })
    );
    for made in [
        json!({ "known": false, "answer": "Maybe", "sources": [1] }),
        json!({ "known": true, "answer": "Made up", "sources": [] }),
        json!({ "known": true, "answer": " ", "sources": [1] }),
    ] {
        let made = made.to_string();
        let ((_, v), _) = tokio::join!(ask("the price"), w.h.ai_reply(ORG, Ok(&made), 10));
        assert_eq!(v, unknown, "{made}");
    }
    let ((s, _), _) = tokio::join!(ask("the price"), w.h.ai_reply(ORG, Err("No credit"), 0));
    assert!(!s.is_success());

    // Only the team: nobody from outside.
    let stranger = portal_engine::testing::sso("x@other.com", false);
    let (s, _) = w
        .call(
            &stranger,
            Method::POST,
            "/playbook/ask",
            Some(json!({ "question": "price" })),
        )
        .await;
    assert!(s.is_client_error());
    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call(
            "support_ask_playbook",
            json!({ "org": ORG, "question": "Are you hiring?" }),
        )
        .await
        .unwrap();
    assert_eq!(v["known"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn a_survey_answer_reaches_the_channel_and_the_log() {
    let w = world_with(true).await;
    let rule = |to: &str, on: bool| json!({ "name": to, "event": "survey-answered", "channel": "slack", "destination": to, "active": on });
    w.seed("alert-rules", rule("#answers", true)).await;
    w.seed("alert-rules", rule("#quiet", false)).await;
    let mail = |kind: &str| json!({ "id": "m1", "values": { "kind": kind, "survey": "How was it?", "email": "asha@example.com", "body": "<p>Secret words</p>" } });
    w.hear("crm.survey-mails.created", ORG, mail("code")).await;
    assert!(w.all("outbox").await.is_empty(), "a code is no answer");
    w.hear("crm.survey-mails.created", ORG, mail("copy")).await;
    let log = w.all("outbox").await;
    assert_eq!(log.len(), 1);
    let v = &log[0]["values"];
    assert_eq!(
        (&v["to"], &v["event"], &v["subject"]),
        (
            &json!("#answers"),
            &json!("survey-answered"),
            &json!("Survey answered: How was it?")
        )
    );
    let body = v["body"].as_str().unwrap();
    assert!(body.contains("asha@example.com") && !body.contains("Secret words"));
    // Slack says no: the log keeps why.
    let data = json!({ "id": "s1", "source": format!("support.outbox:{}", log[0]["id"].as_str().unwrap()), "values": { "status": "failed", "error": "channel_not_found" } });
    w.hear("communications.slack-messages.updated", ORG, data)
        .await;
    assert_eq!(w.all("outbox").await[0]["values"]["status"], "failed");
    w.h.drop().await;
}

#[tokio::test]
async fn bookings_and_new_partners_reach_the_channel() {
    let w = world_with(true).await;
    for (event, to) in [
        ("booking-made", "#new"),
        ("booking-cancelled", "#off"),
        ("booking-result", "#met"),
        ("partner-joined", "#partners"),
        ("application-sent", "#applied"),
    ] {
        let rule = json!({ "name": to, "event": event, "channel": "slack", "destination": to, "active": true });
        w.seed("alert-rules", rule).await;
    }
    let booking = json!({ "id": "b1", "values": { "what": "Intro call", "name": "Asha", "number": "B-1", "guests": 2, "startsAt": "2027-03-01T10:00:00Z", "status": "confirmed", "email": "asha@example.com" }, "changed": [] });
    w.hear("bookings.bookings.created", ORG, booking.clone())
        .await;
    w.hear("bookings.bookings.created", "other", booking.clone())
        .await;
    // A change of the time is no news; the status turning to cancelled is, and only once it changes.
    let mut moved = booking.clone();
    moved["changed"] = json!(["startsAt"]);
    w.hear("bookings.bookings.updated", ORG, moved).await;
    let mut off = booking.clone();
    off["changed"] = json!(["status"]);
    off["values"]["status"] = json!("cancelled");
    w.hear("bookings.bookings.updated", ORG, off).await;
    let result = json!({ "id": "o1", "values": { "what": "Intro call", "name": "Asha", "result": "denied", "decidedBy": "boss@acme.com", "note": "Private words" } });
    w.hear("bookings.outcomes.created", ORG, result).await;
    let partner = json!({ "id": "p1", "values": { "name": "Blue Cafe", "contactName": "Asha" } });
    w.hear("admin.partner-joined.created", ORG, partner).await;
    let applied = json!({ "id": "a1", "values": { "name": "Rao Foods", "contactName": "Gita", "kind": "supplier", "email": "gita@rao.test", "phone": "+91 98" } });
    w.hear("admin.partner-applications.created", ORG, applied.clone())
        .await;
    w.hear("admin.partner-applications.created", "other", applied)
        .await;
    w.hear("bookings.waitlist.created", ORG, booking).await;
    let log = w.all("outbox").await;
    let line = |at: &str| {
        let hit = log.iter().find(|m| m["values"]["to"] == at);
        hit.map(|m| {
            (
                m["values"]["subject"].clone(),
                m["values"]["body"].as_str().unwrap().to_owned(),
            )
        })
    };
    assert_eq!(log.len(), 5, "{log:?}");
    let (subject, body) = line("#new").unwrap();
    assert_eq!(subject, json!("New booking: Intro call"));
    assert!(body.contains("B-1") && body.contains("Asha") && !body.contains("asha@example.com"));
    assert_eq!(
        line("#off").unwrap().0,
        json!("Booking cancelled: Intro call")
    );
    let (subject, body) = line("#met").unwrap();
    assert_eq!(subject, json!("Meeting result: Intro call"));
    assert!(body.contains("denied") && !body.contains("Private words"));
    assert_eq!(
        line("#partners").unwrap().0,
        json!("New partner: Blue Cafe")
    );
    let (subject, body) = line("#applied").unwrap();
    assert_eq!(subject, json!("New application: Rao Foods"));
    assert!(body.contains("Gita") && body.contains("supplier"));
    assert!(!body.contains("gita@rao.test") && !body.contains("+91 98"));
    w.h.drop().await;
}

fn workspace() -> Value {
    json!({ "team": "Acme", "channels": [
        { "id": "C01SUPPORT", "name": "support", "private": false, "member": true },
        { "id": "C02URGENT", "name": "urgent", "private": true, "member": false } ] })
}

fn slack(asked: &Value) -> Result<Value, String> {
    match asked["kind"].as_str().unwrap_or_default() {
        "slack.channels" => Ok(workspace()),
        other => Err(format!("not asked: {other}")),
    }
}

#[tokio::test]
async fn an_admin_chooses_the_slack_channel_of_a_rule() {
    use portal_engine::asks::serve;
    let w = world_with(true).await;
    let path = "/alert-rules/channels";
    // The workspace is for owners and admins; nothing is asked for anybody else.
    let ((s, _), asked) = serve(
        &crate::slack::LINE,
        &w.h,
        ORG,
        w.call(&w.agent, Method::GET, path, None),
        slack,
    )
    .await;
    assert_eq!((s, asked.len()), (StatusCode::FORBIDDEN, 0));
    let ((s, v), asked) = serve(
        &crate::slack::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, Method::GET, path, None),
        slack,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["team"].as_str(), v["channels"][1]["name"].as_str()),
        (Some("Acme"), Some("urgent"))
    );
    assert_eq!(
        (asked[0]["kind"].as_str(), asked[0]["connection"].as_str()),
        (Some("slack.channels"), Some(""))
    );
    // The id of the channel is a destination a rule accepts.
    let rule = json!({ "name": "Urgent", "event": "sos-raised", "channel": "slack", "destination": "C02URGENT", "active": true });
    let (s, v) =
        w.h.call(
            Method::POST,
            &format!("/api/o/{ORG}/m/alert-rules"),
            Some(json!({ "values": rule })),
            Some(&w.owner),
        )
        .await;
    assert!(s.is_success(), "{v}");
    // What Integrations or Slack says is passed on.
    let gone = |_: &Value| Err("Slack is not connected.".to_owned());
    let ((s, v), _) = serve(
        &crate::slack::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, Method::GET, path, None),
        gone,
    )
    .await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("Slack is not connected.")),
        "{v}"
    );
    // The same for an AI client of an owner (the people who may use AI apps are owners and admins).
    let mut mcp = w.h.mcp_as(ORG, "owner@acme.com", true).await;
    let (said, _) = serve(
        &crate::slack::LINE,
        &w.h,
        ORG,
        mcp.call("support_slack_channels", json!({ "org": ORG })),
        slack,
    )
    .await;
    assert_eq!(said.unwrap()["channels"][0]["id"], "C01SUPPORT");
    w.h.drop().await;
}

#[tokio::test]
async fn nothing_is_asked_without_events_and_a_stranger_answer_changes_nothing() {
    let w = world_with(false).await;
    let (s, v) = w
        .call(&w.owner, Method::GET, "/alert-rules/channels", None)
        .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("without events"));
    for source in [
        "tech.connection-requests:x1",
        "support.connection-requests:x1",
        "support",
    ] {
        let data = json!({ "id": "e1", "title": "Answer", "values": { "status": "completed", "data": {} }, "changed": [], "source": source });
        let ev = Envelope::new(
            portal_engine::asks::HEARD,
            "integrations",
            ORG,
            "i@events",
            1,
            data,
        );
        crate::slack::LINE.heard(&w.h.records, &ev).await.unwrap();
    }
    w.h.drop().await;
}
