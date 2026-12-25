//! Calls beyond click-to-call against MongoDB (`TEST_MONGODB_URI`): caller ID, phone (SIM) calls logged once,
//! incoming calls matched to their lead, calling from the browser, AI calls through Integrations' voice agent with
//! their transcript and summary, and call workflows with their preview. Integrations is played by
//! `portal_engine::asks::serve`.

use super::support::{Crew, ORG};
use crate::leads::calling::LINE;
use axum::http::{Method, StatusCode};
use portal_engine::asks::serve;
use portal_engine::events::Envelope;
use serde_json::{Value, json};

type World = Crew;

trait Lead {
    async fn lead(&self, name: &str, phone: &str, extra: Value) -> String;
}

impl Lead for World {
    async fn lead(&self, name: &str, phone: &str, extra: Value) -> String {
        self.create(
            json!({
                "name": name, "category": "Cafe", "city": "Lucknow", "leadType": "creator",
                "contacts": [{ "name": "Asha", "role": "Owner", "phone": phone, "whatsapp": "", "email": "" }],
            }),
            extra,
        )
        .await
    }
}

impl World {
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
    Crew::new(events, true).await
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

    let mut start = json!({ "lead": id, "to": "+91 98765 43210", "goal": "Book a visit", "firstMessage": "Hello!" });
    start["voice"] = json!("two words");
    let (s, e) = w
        .call(&w.member, Method::POST, "/ai-calls", Some(start.clone()))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["voice"].is_string());
    start["voice"] = json!(" asha-hi ");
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
    assert_eq!(args["voice"], "asha-hi");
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

#[tokio::test]
async fn the_nearest_leads_are_measured_by_road() {
    let w = world(true).await;
    let pin = |lat: f64, lng: f64| json!({ "mapLink": format!("https://www.google.com/maps/@{lat},{lng},17z") });
    let id = w
        .lead("Centre Cafe", "+91 98765 40001", pin(26.85, 80.949))
        .await;
    w.lead("Near Bakery", "+91 98765 40002", pin(26.86, 80.95))
        .await;
    w.lead("Island Gym", "+91 98765 40003", pin(26.87, 80.95))
        .await;
    let roads = format!("/leads/{id}/nearby/roads");
    let ask = Some(json!({ "radiusKm": 5 }));
    let ((s, v), asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(&w.member, Method::POST, &roads, ask),
        |_| {
            Ok(json!({ "items": [{ "meters": 1234, "seconds": 301 }, null], "provider": "Mapbox" }))
        },
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked[0]["kind"], "maps.distance");
    let near = &v["items"][0];
    assert_eq!(
        (
            &near["name"],
            near["roadKm"].as_f64(),
            near["minutes"].as_f64()
        ),
        (&json!("Near Bakery"), Some(1.23), Some(6.0))
    );
    assert!(v["items"][1]["roadKm"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn a_typed_address_becomes_a_point_on_the_map() {
    let w = world(true).await;
    let spot = json!({ "items": [{ "name": "12 Baner Road", "lat": 18.55, "lng": 73.78 }], "provider": "HERE" });
    let ask = Some(json!({ "address": " 12 Baner Road " }));
    let ((s, v), asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(&w.member, Method::POST, "/places/find", ask),
        |_| Ok(spot.clone()),
    )
    .await;
    assert_eq!((s, &v), (StatusCode::OK, &spot));
    assert_eq!(
        (&asked[0]["kind"], &asked[0]["args"]["address"]),
        (&json!("maps.geocode"), &json!("12 Baner Road"))
    );
    let short = Some(json!({ "address": "ab" }));
    let (s, _) = w.call(&w.member, Method::POST, "/places/find", short).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_call_runs_the_steps_of_its_workflow_while_it_talks() {
    let w = world(true).await;
    let id = w.lead("Blue Cafe", "+91 98765 43210", json!({})).await;
    let made = w
        .ok(
            &w.owner,
            Method::POST,
            "/call-workflows",
            Some(json!({ "name": "Booking", "entry": "They want to book", "steps": [
                { "id": "ask", "kind": "ask", "text": "Which day?", "next": [{ "to": "call", "when": "" }] },
                { "id": "call", "kind": "action", "action": "schedule_callback", "next": [{ "to": "note", "when": "" }] },
                { "id": "note", "kind": "action", "action": "add_note", "next": [{ "to": "move", "when": "" }] },
                { "id": "move", "kind": "action", "action": "set_lead_stage", "stage": "contacted", "next": [{ "to": "odd", "when": "" }] },
                { "id": "odd", "kind": "action", "action": "set_lead_stage", "stage": "Nowhere", "next": [] },
            ] })),
        )
        .await;
    let flow = made["id"].as_str().unwrap().to_owned();
    let start = json!({ "lead": id, "to": "+91 98765 43210", "goal": "Book a visit" });
    let (started, asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.call(&w.member, Method::POST, "/ai-calls", Some(start)),
        |_| Ok(json!({ "id": "ai-1", "status": "in-progress" })),
    )
    .await;
    assert_eq!(started.0, StatusCode::OK, "{}", started.1);
    let log = started.1["id"].as_str().unwrap().to_owned();
    let args = &asked[0]["args"];
    assert!(
        args["instructions"]
            .as_str()
            .unwrap()
            .contains(&format!("[workflow {flow}]"))
    );
    assert_eq!(args["steps"]["tools"][0]["name"], "run_workflow_step");
    let url = args["steps"]["url"].as_str().unwrap();
    let path = &url[url.find("/api/").unwrap()..];
    assert!(
        !started.1.to_string().contains(path),
        "the page never sees it"
    );
    let run = async |step: &str, more: Value| {
        let mut a = json!({ "workflow": flow, "step": step });
        a.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let body = json!({ "message": { "type": "tool-calls", "toolCallList": [{ "id": "t1", "name": "run_workflow_step", "arguments": a }] } });
        let headers = [("content-type", "application/json")];
        let (s, v) =
            w.h.with_headers(Method::POST, path, body.to_string().into(), &headers)
                .await;
        let v: Value = serde_json::from_slice(&v).unwrap_or_default();
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["results"][0]["toolCallId"], "t1");
        v["results"][0]["result"].as_str().unwrap().to_owned()
    };
    assert_eq!(run("ask", json!({ "note": "Friday" })).await, "Go on.");
    assert!(
        run("call", json!({ "day": "2020-01-01", "time": "10:00" }))
            .await
            .contains("still to come")
    );
    assert!(
        run(
            "call",
            json!({ "day": "2099-01-02", "time": "10:00", "note": "Wants a menu" })
        )
        .await
        .contains("planned for 2099-01-02 at 10:00")
    );
    assert!(run("note", json!({})).await.contains("Give the note"));
    run("note", json!({ "note": "Likes <b>veg</b>" })).await;
    let moved = run("move", json!({})).await;
    assert!(moved.contains("was moved to"), "{moved}");
    assert!(run("move", json!({})).await.contains("already"));
    assert!(run("odd", json!({})).await.contains("no stage"));
    assert!(run("gone", json!({})).await.contains("no such step"));

    let lead = w.h.records.get(ORG, "leads", &id).await.unwrap().unwrap();
    assert_eq!(lead.values["pipelineStage"], "contacted");
    let due = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/reminders?lead={id}"),
            None,
        )
        .await
        .to_string();
    assert!(
        due.contains("2099-01-02T04:30:00Z") && due.contains("Wants a menu"),
        "{due}"
    );
    let notes = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/notes"), None)
        .await
        .to_string();
    assert!(notes.contains("Likes &lt;b&gt;veg"), "{notes}");
    let row = w
        .ok(&w.member, Method::GET, &format!("/comms/{log}"), None)
        .await;
    let steps = row["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 8, "{row}");
    assert_eq!(
        (
            &steps[0]["step"],
            &steps[0]["note"],
            &steps[1]["ok"],
            &steps[2]["ok"]
        ),
        (&json!("ask"), &json!("Friday"), &json!(false), &json!(true))
    );

    // Over: the address answers no more.
    serve(
        &LINE,
        &w.h,
        ORG,
        w.call(
            &w.member,
            Method::POST,
            &format!("/ai-calls/{log}/refresh"),
            None,
        ),
        |_| Ok(json!({ "status": "completed" })),
    )
    .await;
    let late = json!({ "message": { "toolCallList": [{ "id": "t2", "name": "run_workflow_step", "arguments": {} }] } });
    let (s, _) = w.h.post(path, late).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn an_incoming_call_rings_who_spoke_last_then_who_looks_after_the_lead() {
    let w = world(true).await;
    let care = json!({ "assignee": "sam@acme.com", "owner": "gone@acme.com" });
    let id = w.lead("Blue Cafe", "+91 98765 43210", care).await;
    // Both have called from their own phone; Ravi spoke to the lead last.
    for (who, phone) in [
        (&w.member, "+91 98111 11111"),
        (&w.other, "+91 98222 22222"),
    ] {
        let call = json!({ "lead": id, "to": "+91 98765 43210", "agentPhone": phone });
        w.ok(who, Method::POST, "/calls", Some(call)).await;
    }
    let spoke = json!({ "clientCallId": "c-9", "number": "9876543210", "direction": "OUTBOUND", "outcome": "COMPLETED", "durationSeconds": 60 });
    w.ok(&w.other, Method::POST, "/calls/device", Some(spoke))
        .await;

    let mut ev = ring("CA9", "+919876543210");
    ev.data["values"]["ringsPeople"] = json!(true);
    ev.data["values"]["connection"] = json!("tw1");
    let status = async |status: &str| {
        for _ in 0..100 {
            let logs = w.logs(&id).await;
            if let Some(l) = logs
                .iter()
                .find(|l| l["direction"] == "INBOUND" && l["status"] == status)
            {
                return l.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("no incoming call is {status}");
    };
    let (_, asked) = serve(
        &LINE,
        &w.h,
        ORG,
        async {
            w.h.send(ev).await;
            status("RINGING").await;
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        },
        |_| Ok(json!({ "phones": 2 })),
    )
    .await;
    let route = asked
        .iter()
        .find(|a| a["kind"] == "call.route")
        .expect("a route");
    assert_eq!(route["connection"], "tw1");
    assert_eq!(
        route["args"],
        json!({ "reference": "CA9", "phones": ["+91 98222 22222", "+91 98111 11111"] })
    );

    let ended = |reference: &str, how: &str| {
        let values = json!({ "reference": reference, "status": how, "phone": "+91 98111 11111", "seconds": 42 });
        let mut ev = ring(reference, "+919876543210");
        ev.kind = crate::leads::call_routing::ENDED.into();
        ev.data["values"] = values;
        ev
    };
    w.h.send(ended("CA9", "answered")).await;
    let log = status("COMPLETED").await;
    assert_eq!(
        (&log["talkSeconds"], &log["createdBy"]),
        (&json!(42), &json!("sam@acme.com"))
    );

    w.h.send(ring("CA10", "+919876543210")).await;
    w.h.send(ended("CA10", "missed")).await;
    status("NO_ANSWER").await;
    w.h.drop().await;
}
