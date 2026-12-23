//! Calls beyond click-to-call against MongoDB (`TEST_MONGODB_URI`): caller ID, phone (SIM) calls logged once,
//! incoming calls matched to their lead, calling from the browser, AI calls through Integrations' voice agent with
//! their transcript and summary, and call workflows with their preview. Integrations is played by
//! `portal_engine::asks::serve`.

use crate::Crm;
use crate::leads::calling::LINE;
use axum::http::{Method, StatusCode};
use portal_engine::asks::serve;
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../../portal.json");
const ORG: &str = "acme";

struct World {
    h: Harness,
    owner: String,
    member: String,
    other: String,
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
            .call(method, &format!("/api/o/{ORG}/crm{path}"), body, Some(who))
            .await
    }

    async fn ok(&self, who: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(who, method, path, body).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    async fn lead(&self, name: &str, phone: &str, extra: Value) -> String {
        let mut values = json!({
            "name": name, "category": "Cafe", "city": "Lucknow", "leadType": "creator",
            "contacts": [{ "name": "Asha", "role": "Owner", "phone": phone, "whatsapp": "", "email": "" }],
        });
        for (k, v) in extra.as_object().unwrap() {
            values[k] = v.clone();
        }
        let v = self
            .ok(
                &self.member,
                Method::POST,
                "/leads",
                Some(json!({ "values": values })),
            )
            .await;
        v["lead"]["id"].as_str().unwrap().to_owned()
    }

    async fn logs(&self, lead: &str) -> Vec<Value> {
        let v = self
            .ok(
                &self.member,
                Method::GET,
                &format!("/comms?lead={lead}"),
                None,
            )
            .await;
        v["items"]
            .as_array()
            .or_else(|| v["logs"].as_array())
            .cloned()
            .unwrap_or_default()
    }
}

async fn world(events: bool) -> World {
    let ext = Crm::new("http://127.0.0.1:9/dns-query");
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(ext))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "owner@acme.com", "owner", &["crm"], 1))
        .await;
    h.send(member_event(ORG, "sam@acme.com", "member", &["crm"], 2))
        .await;
    h.send(member_event(ORG, "ravi@acme.com", "member", &["crm"], 3))
        .await;
    World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("sam@acme.com", false),
        other: sso("ravi@acme.com", false),
    }
}

#[tokio::test]
async fn caller_id_and_phone_calls_are_logged_once_on_the_right_lead() {
    let w = world(false).await;
    let id = w
        .lead(
            "Blue Cafe",
            "+91 98765 43210",
            json!({ "assignee": "sam@acme.com" }),
        )
        .await;
    let found = w
        .ok(
            &w.member,
            Method::GET,
            "/calls/lookup?number=9876543210",
            None,
        )
        .await;
    assert_eq!(found["leads"][0]["id"], id);
    assert_eq!(found["leads"][0]["name"], "Blue Cafe");
    assert_eq!(found["leads"][0]["assignee"], "sam@acme.com");
    let none = w
        .ok(&w.member, Method::GET, "/calls/lookup?number=12", None)
        .await;
    assert_eq!(none["leads"], json!([]));

    let call = json!({ "clientCallId": "c-1", "number": "098765-43210", "direction": "OUTBOUND", "outcome": "COMPLETED", "durationSeconds": 134, "note": "Wants a menu" });
    let log = w
        .ok(&w.member, Method::POST, "/calls/device", Some(call.clone()))
        .await;
    assert_eq!(
        (
            &log["lead"],
            &log["mode"],
            &log["status"],
            &log["talkSeconds"]
        ),
        (
            &json!(id),
            &json!("DEVICE"),
            &json!("COMPLETED"),
            &json!(134)
        )
    );
    assert_eq!(log["body"], "Talked for 2m 14s. Wants a menu");
    assert_eq!(log["live"], false);
    // The phone sends again what it is unsure the server took: the same log comes back.
    let again = w
        .ok(&w.member, Method::POST, "/calls/device", Some(call))
        .await;
    assert_eq!(again["id"], log["id"]);
    let missed = w.ok(&w.member, Method::POST, "/calls/device", Some(json!({ "clientCallId": "c-2", "number": "+919876543210", "direction": "INBOUND", "outcome": "NO_ANSWER", "lead": id }))).await;
    assert_eq!(
        (&missed["direction"], &missed["talkSeconds"]),
        (&json!("INBOUND"), &Value::Null)
    );
    assert_eq!(w.logs(&id).await.len(), 2);

    // Personal numbers are never logged, and a wrong report is said field by field.
    let (s, _) = w.call(&w.member, Method::POST, "/calls/device", Some(json!({ "clientCallId": "c-3", "number": "+91 90000 11111", "direction": "OUTBOUND", "outcome": "BUSY" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            "/calls/device",
            Some(json!({ "number": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        e["fields"]["clientCallId"].is_string() && e["fields"]["outcome"].is_string(),
        "{e}"
    );

    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call(
            "crm_caller_lookup",
            json!({ "org": ORG, "number": "+91 98765 43210" }),
        )
        .await
        .unwrap();
    assert_eq!(v["leads"][0]["id"], id);
    w.h.drop().await;
}

fn ring(reference: &str, from: &str) -> Envelope {
    let data = json!({ "id": reference, "title": from, "changed": [], "source": null, "values": {
        "from": from, "to": "+911140000000", "reference": reference, "provider": "twilio-voice", "connection": "c1", "contact": null,
    } });
    Envelope::new(
        "integrations.inbound-calls.created",
        "integrations",
        ORG,
        "integrations@events",
        0,
        data,
    )
}

#[tokio::test]
async fn an_incoming_call_is_written_on_its_lead_once_and_handled() {
    let w = world(false).await;
    let id = w.lead("Blue Cafe", "+91 98765 43210", json!({})).await;
    let mut live = w.h.records.live().subscribe();
    w.h.send(ring("CA1", "+919876543210")).await;
    w.h.send(ring("CA1", "+919876543210")).await;
    let news = loop {
        let n = live.recv().await.unwrap();
        if n.name.ends_with("incoming-call") {
            break n;
        }
    };
    assert_eq!(
        (&news.data["lead"], &news.data["from"]),
        (&json!(id), &json!("+919876543210"))
    );
    let logs = w.logs(&id).await;
    assert_eq!(logs.len(), 1, "{logs:?}");
    let log = logs[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (&logs[0]["direction"], &logs[0]["status"], &logs[0]["live"]),
        (&json!("INBOUND"), &json!("RINGING"), &json!(true))
    );
    // An unknown caller only opens the window; a ring from another portal is ignored.
    w.h.send(ring("CA2", "+91 90000 11111")).await;
    let mut other = ring("CA3", "+919876543210");
    other.source = "marketing".into();
    w.h.send(other).await;
    assert_eq!(w.logs(&id).await.len(), 1);

    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/calls/{log}/incoming"),
            Some(json!({ "outcome": "MAYBE" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let done = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/calls/{log}/incoming"),
            Some(json!({ "outcome": "answered" })),
        )
        .await;
    assert_eq!(
        (&done["status"], &done["live"]),
        (&json!("COMPLETED"), &json!(false))
    );
    let (s, _) = w
        .call(
            &w.other,
            Method::POST,
            &format!("/calls/{log}/incoming"),
            Some(json!({ "outcome": "MISSED" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let device = w.ok(&w.member, Method::POST, "/calls/device", Some(json!({ "clientCallId": "x", "number": "+919876543210", "direction": "OUTBOUND", "outcome": "BUSY" }))).await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/calls/{}/incoming", device["id"].as_str().unwrap()),
            Some(json!({ "outcome": "MISSED" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn the_browser_gets_a_token_from_integrations_and_reports_its_call() {
    let w = world(true).await;
    let id = w.lead("Blue Cafe", "+91 98765 43210", json!({})).await;
    let (token, asked) = serve(&LINE, &w.h, ORG, w.call(&w.member, Method::GET, "/calls/browser/token", None), |q| match q["kind"].as_str() {
        Some("vobiz.browser-token") => Ok(json!({ "token": "jwt-1", "expiresAt": "2030-01-01T00:00:00Z", "identity": "abc_A1", "callerId": "+919800000000" })),
        _ => Err("unexpected".into()),
    })
    .await;
    assert_eq!(token.1["available"], true, "{:?}", token.1);
    assert_eq!(token.1["token"], "jwt-1");
    assert_eq!(asked[0]["kind"], "vobiz.browser-token");
    let (refused, _) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(&w.other, Method::GET, "/calls/browser/token", None),
        |_| Err("Calling is not switched on for you.".into()),
    )
    .await;
    assert_eq!(
        (&refused.1["available"], &refused.1["reason"]),
        (&json!(false), &json!("Calling is not switched on for you."))
    );
    let (said, asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(
            &w.member,
            Method::POST,
            "/calls/browser/presence",
            Some(json!({ "registered": true })),
        ),
        |_| Ok(json!({ "ok": true })),
    )
    .await;
    assert_eq!(said.1["ok"], true);
    assert_eq!(
        asked[0]["args"],
        json!({ "platform": "web", "registered": true, "error": "" })
    );

    let started = w
        .ok(
            &w.member,
            Method::POST,
            "/calls",
            Some(json!({ "lead": id, "to": "+91 98765 43210", "talkFrom": "BROWSER" })),
        )
        .await;
    assert_eq!(started["dial"], "919876543210");
    let log = started["log"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (&started["log"]["mode"], &started["log"]["status"]),
        (&json!("BROWSER"), &json!("INITIATED"))
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/calls",
            Some(json!({ "lead": id, "to": "+91 98765 43210", "talkFrom": "BROWSER" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let path = format!("/calls/{log}/browser");
    let (s, _) = w
        .call(
            &w.other,
            Method::POST,
            &path,
            Some(json!({ "status": "RINGING" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "status": "DANCING" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.ok(
        &w.member,
        Method::POST,
        &path,
        Some(json!({ "status": "ringing" })),
    )
    .await;
    w.ok(
        &w.member,
        Method::POST,
        &path,
        Some(json!({ "status": "IN_PROGRESS" })),
    )
    .await;
    let ended = w
        .ok(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "status": "COMPLETED" })),
        )
        .await;
    assert_eq!(
        (&ended["status"], &ended["live"]),
        (&json!("COMPLETED"), &json!(false))
    );
    assert!(ended["talkSeconds"].is_i64(), "{ended}");
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "status": "FAILED" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let device = w.ok(&w.member, Method::POST, "/calls/device", Some(json!({ "clientCallId": "d", "number": "+919876543210", "direction": "OUTBOUND", "outcome": "BUSY" }))).await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/calls/{}/browser", device["id"].as_str().unwrap()),
            Some(json!({ "status": "RINGING" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

fn workflow() -> Value {
    json!({ "name": "Booking", "entry": "They want to book a visit", "steps": [
        { "id": "start", "kind": "start", "next": [{ "to": "ask", "when": "" }] },
        { "id": "ask", "kind": "ask", "text": "Which day suits you?", "next": [{ "to": "save", "when": "they gave a day" }, { "to": "bye", "when": "" }] },
        { "id": "save", "kind": "action", "action": "schedule_callback", "next": [{ "to": "bye", "when": "" }] },
        { "id": "bye", "kind": "end", "text": "Thank you" },
    ] })
}

#[tokio::test]
async fn workflows_are_kept_checked_and_previewed_for_a_lead() {
    let w = world(false).await;
    let id = w.lead("Blue Cafe", "+91 98765 43210", json!({})).await;
    let (s, _) = w
        .call(&w.member, Method::POST, "/call-workflows", Some(workflow()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            "/call-workflows",
            Some(json!({ "name": "x", "steps": [] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["entry"].is_string(), "{e}");
    let made = w
        .ok(&w.owner, Method::POST, "/call-workflows", Some(workflow()))
        .await;
    let wid = made["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            &made["version"],
            &made["active"],
            &made["steps"][2]["source"]
        ),
        (&json!(1), &json!(true), &json!(""))
    );
    let mut changed = workflow();
    changed["name"] = json!("Booking v2");
    changed["version"] = json!(1);
    let v2 = w
        .ok(
            &w.owner,
            Method::PUT,
            &format!("/call-workflows/{wid}"),
            Some(changed.clone()),
        )
        .await;
    assert_eq!(
        (&v2["name"], &v2["version"]),
        (&json!("Booking v2"), &json!(2))
    );
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/call-workflows/{wid}"),
            Some(changed),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let list = w.ok(&w.member, Method::GET, "/call-workflows", None).await;
    assert_eq!(list["workflows"].as_array().unwrap().len(), 1);
    let one = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/call-workflows/{wid}"),
            None,
        )
        .await;
    assert_eq!(one["steps"].as_array().unwrap().len(), 4);
    let p = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/call-workflows/{wid}/preview?lead={id}"),
            None,
        )
        .await;
    let text = p["instructions"].as_str().unwrap();
    assert!(text.contains("Workflow \"Booking v2\""), "{text}");
    assert!(
        text.contains("- [ask] ask \"Which day suits you?\" -> save if \"they gave a day\"; bye"),
        "{text}"
    );
    assert!(text.contains("\"name\":\"Blue Cafe\""), "{text}");
    let (s, _) = w
        .call(&w.member, Method::GET, "/call-workflows/nope", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call("crm_call_workflows", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(v["workflows"][0]["id"], wid);
    let v = mcp
        .call(
            "crm_preview_call_workflow",
            json!({ "org": ORG, "id": wid, "lead": id }),
        )
        .await
        .unwrap();
    assert!(v["instructions"].as_str().unwrap().contains("Booking v2"));
    w.ok(
        &w.owner,
        Method::DELETE,
        &format!("/call-workflows/{wid}"),
        None,
    )
    .await;
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/call-workflows/{wid}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_call_is_placed_followed_and_summarised() {
    let w = world(true).await;
    let id = w.lead("Blue Cafe", "+91 98765 43210", json!({})).await;
    w.ok(&w.owner, Method::POST, "/call-workflows", Some(workflow()))
        .await;
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            "/ai-calls",
            Some(json!({ "lead": id, "to": "+91 98765 43210" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["goal"].is_string());
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/ai-calls",
            Some(json!({ "lead": id, "to": "12", "goal": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let start = json!({ "lead": id, "to": "+91 98765 43210", "goal": "Book a visit", "firstMessage": "Hello!" });
    let (started, asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(&w.member, Method::POST, "/ai-calls", Some(start.clone())),
        |_| Ok(json!({ "id": "ai-1", "status": "ringing" })),
    )
    .await;
    assert_eq!(started.0, StatusCode::OK, "{}", started.1);
    let log = started.1["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (&started.1["mode"], &started.1["status"]),
        (&json!("AI"), &json!("RINGING"))
    );
    let args = &asked[0]["args"];
    assert_eq!(
        (
            &asked[0]["kind"],
            &args["to"],
            &args["firstMessage"],
            &args["reference"]
        ),
        (
            &json!("voice-agent.call"),
            &json!("+91 98765 43210"),
            &json!("Hello!"),
            &json!(log)
        )
    );
    let words = args["instructions"].as_str().unwrap();
    assert!(
        words.contains("GOAL OF THE CALL\nBook a visit") && words.contains("Workflow \"Booking\""),
        "{words}"
    );

    // Still talking: only the status moves.
    let (going, _) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(
            &w.member,
            Method::POST,
            &format!("/ai-calls/{log}/refresh"),
            None,
        ),
        |_| Ok(json!({ "status": "in-progress" })),
    )
    .await;
    assert_eq!(going.1["status"], "IN_PROGRESS");
    // Over: the transcript, recording, length and cost land, and the summary is asked of the AI portal.
    let again = format!("/ai-calls/{log}/refresh");
    let refresh = w.call(&w.member, Method::POST, &again, None);
    let over = serve(&LINE, &w.h, ORG, refresh, |_| {
        Ok(
            json!({ "status": "completed", "seconds": 61, "recordingUrl": "https://rec.example/a.mp3", "cost": 0.42, "currency": "USD",
            "transcript": "Agent: Which day suits you?\nLead: Friday" }),
        )
    });
    let reply = w.h.ai_reply(ORG, Ok(r#"{ "summary": "Booked Friday.", "key_points": [], "sentiment": "POSITIVE", "outcome": "Booked", "follow_ups": [], "follow_up_reminder": null }"#), 30);
    let ((done, _), _) = tokio::join!(over, reply);
    assert_eq!(done.0, StatusCode::OK, "{}", done.1);
    let v = &done.1;
    assert_eq!(
        (
            &v["status"],
            &v["talkSeconds"],
            &v["recordingUrl"],
            &v["costAmount"]
        ),
        (
            &json!("COMPLETED"),
            &json!(61),
            &json!("https://rec.example/a.mp3"),
            &json!(0.42)
        )
    );
    assert_eq!(
        (&v["transcriptStatus"], &v["summary"]["text"]),
        (&json!("READY"), &json!("Booked Friday."))
    );
    // A finished call is not asked about again.
    let same = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/ai-calls/{log}/refresh"),
            None,
        )
        .await;
    assert_eq!(same["status"], "COMPLETED");

    // A refusal of Integrations fails the log with its reason.
    let (failed, _) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(&w.member, Method::POST, "/ai-calls", Some(start)),
        |_| Err("No default AI voice agent connection.".into()),
    )
    .await;
    assert_eq!(
        (&failed.1["status"], &failed.1["errorMessage"]),
        (
            &json!("FAILED"),
            &json!("No default AI voice agent connection.")
        )
    );
    let device = w.ok(&w.member, Method::POST, "/calls/device", Some(json!({ "clientCallId": "d", "number": "+919876543210", "direction": "OUTBOUND", "outcome": "BUSY" }))).await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/ai-calls/{}/refresh", device["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let mut dnc = json!({ "lead": w.lead("Quiet", "+91 90000 22222", json!({ "doNotContact": true })).await, "to": "+91 90000 22222", "goal": "x" });
    let (s, _) = w
        .call(&w.member, Method::POST, "/ai-calls", Some(dnc.take()))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}
