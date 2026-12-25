//! What the CRM asks for its calls: a browser calling token and the browser's presence on the Vobiz connection, and
//! AI voice calls through the Vapi connection.

use crate::health_tests::{MEMBER, OWNER, by, company};
use crate::mock_tests::{Seen, mock_live, ok};
use crate::ops_tests::{answered, please};
use axum::http::{Method, StatusCode};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const ORG: &str = "acme";

async fn connect(h: &Harness, provider: &str, values: Value) {
    let body = json!({ "provider": provider, "name": provider, "values": values });
    let (s, v) = by(
        h,
        OWNER,
        Method::POST,
        "/api/o/acme/connections",
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
}

/// The CRM asks for `who`.
async fn ask(h: &Harness, id: &str, who: &str, kind: &str, args: Value) -> Value {
    let mut ev = please("crm", id, ORG, kind, &args, "");
    ev.actor = who.to_owned();
    h.send(ev).await;
    answered(h, "crm", ORG, id).await
}

fn bodies(seen: &Arc<Mutex<Vec<Seen>>>, path: &str) -> Vec<Value> {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|s| s.path == path)
        .map(Seen::json)
        .collect()
}

#[tokio::test]
async fn a_member_with_calling_on_gets_a_browser_token_and_reports_presence() {
    let (ctx, seen, _) = mock_live(vec![(
        "/api/v1/Account/A1/JWT/Token/",
        ok(json!({ "token": "jwt-abc" })),
    )])
    .await;
    let h = company(ctx).await;
    connect(
        &h,
        "vobiz",
        json!({ "auth_id": "A1", "auth_token": "tk-secret", "from": "+919800000000" }),
    )
    .await;
    let v = ask(&h, "t1", MEMBER, "vobiz.browser-token", json!({})).await;
    assert!(
        v["error"].as_str().unwrap().contains("not switched on"),
        "{v}"
    );
    crate::vobiz::set_agent_setting(&h.records, ORG, MEMBER, true, "", OWNER)
        .await
        .unwrap();
    let v = ask(&h, "t2", MEMBER, "vobiz.browser-token", json!({})).await;
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("application browser calls go through"),
        "{v}"
    );
    let (s, _) = by(&h, OWNER, Method::POST, "/api/o/acme/connections", Some(json!({ "provider": "vobiz", "name": "Browser",
        "values": { "auth_id": "A1", "auth_token": "tk-secret", "from": "+919800000000", "browser_app": "app-9" } }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, list) = by(&h, OWNER, Method::GET, "/api/o/acme/connections", None).await;
    let browser = list["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Browser")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut ev = please(
        "crm",
        "t3",
        ORG,
        "vobiz.browser-token",
        &json!({}),
        &browser,
    );
    ev.actor = MEMBER.into();
    h.send(ev).await;
    let v = answered(&h, "crm", ORG, "t3").await;
    assert_eq!(v["status"], "completed", "{v}");
    assert_eq!(v["data"]["token"], "jwt-abc");
    assert_eq!(v["data"]["callerId"], "+919800000000");
    assert_eq!(
        v["data"]["identity"],
        json!(crate::vobiz::identity(ORG, MEMBER, "A1"))
    );
    let sent = bodies(&seen, "/api/v1/Account/A1/JWT/Token/");
    assert_eq!(
        (&sent[0]["app"], &sent[0]["per"]["voice"]["incoming_allow"]),
        (&json!("app-9"), &json!(false))
    );
    assert!(sent[0]["exp"].as_i64().unwrap() - sent[0]["nbf"].as_i64().unwrap() > 3600);
    assert!(!v.to_string().contains("tk-secret"));

    let v = ask(
        &h,
        "p1",
        MEMBER,
        "vobiz.presence",
        json!({ "platform": "fax", "registered": true }),
    )
    .await;
    assert!(
        v["error"].as_str().unwrap().contains("web, android or ios"),
        "{v}"
    );
    let v = ask(
        &h,
        "p2",
        MEMBER,
        "vobiz.presence",
        json!({ "platform": "web", "registered": true }),
    )
    .await;
    assert_eq!(v["data"]["ok"], true, "{v}");
    let agents = crate::vobiz::agent_list(&h.records, ORG).await.unwrap();
    let me = agents.iter().find(|a| a["email"] == MEMBER).unwrap();
    assert_eq!(me["clients"][0]["registered"], true, "{me}");
    // Another portal may not ask for a person's token.
    let mut ev = please(
        "marketing",
        "m1",
        ORG,
        "vobiz.browser-token",
        &json!({}),
        "",
    );
    ev.actor = MEMBER.into();
    h.send(ev).await;
    let v = answered(&h, "marketing", ORG, "m1").await;
    assert!(v["error"].as_str().unwrap().contains("may not ask"), "{v}");
    h.drop().await;
}

#[tokio::test]
async fn an_ai_agent_places_a_call_and_says_how_it_went() {
    let ended = json!({ "id": "call-1", "status": "ended", "endedReason": "customer-ended-call", "cost": 0.12,
        "startedAt": "2026-01-01T10:00:00Z", "endedAt": "2026-01-01T10:00:45Z",
        "artifact": { "transcript": "AI: Hello\nUser: Hi", "recordingUrl": "https://storage.vapi.ai/r.wav" } });
    let (ctx, seen, _) = mock_live(vec![
        (
            "/phone-number/pn-1",
            ok(json!({ "number": "+14155550100" })),
        ),
        ("/call/call-1", ok(ended)),
        ("/call", ok(json!({ "id": "call-1", "status": "queued" }))),
    ])
    .await;
    let h = company(ctx).await;
    let v = ask(
        &h,
        "a0",
        MEMBER,
        "voice-agent.call",
        json!({ "to": "+919876543210", "instructions": "x" }),
    )
    .await;
    assert!(
        v["error"].as_str().unwrap().contains("AI voice agent"),
        "{v}"
    );
    connect(
        &h,
        "vapi",
        json!({ "api_key": "vapi-secret-key", "phone_number_id": "pn-1", "voice_id": "v1" }),
    )
    .await;
    let v = ask(
        &h,
        "a1",
        MEMBER,
        "voice-agent.call",
        json!({ "to": "12", "instructions": "x" }),
    )
    .await;
    assert!(v["error"].as_str().unwrap().contains("country code"), "{v}");
    let v = ask(
        &h,
        "a2",
        MEMBER,
        "voice-agent.call",
        json!({ "to": "+919876543210" }),
    )
    .await;
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("what the agent should do"),
        "{v}"
    );
    let args = json!({ "to": "+91 98765 43210", "instructions": "Book a visit", "firstMessage": "Hi!", "language": "Hindi", "reference": "log-1",
        "steps": { "url": "https://crm.example/api/ai-call-steps/k", "tools": [{ "name": "run_workflow_step", "description": "Runs a step", "parameters": { "type": "object" } }] } });
    let mut open = args.clone();
    open["steps"]["url"] = json!("http://crm.example/x");
    let v = ask(&h, "a2b", MEMBER, "voice-agent.call", open).await;
    assert!(v["error"].as_str().unwrap().contains("https"), "{v}");
    let v = ask(&h, "a3", MEMBER, "voice-agent.call", args.clone()).await;
    assert_eq!(
        (&v["data"]["id"], &v["data"]["status"]),
        (&json!("call-1"), &json!("queued")),
        "{v}"
    );
    let body = &bodies(&seen, "/call")[0];
    assert_eq!(
        (
            &body["phoneNumberId"],
            &body["customer"]["number"],
            &body["metadata"]["reference"]
        ),
        (&json!("pn-1"), &json!("+919876543210"), &json!("log-1"))
    );
    let tool = &body["assistant"]["model"]["tools"][0];
    assert_eq!(
        (
            &tool["type"],
            &tool["function"]["name"],
            &tool["server"]["url"]
        ),
        (
            &json!("function"),
            &json!("run_workflow_step"),
            &json!("https://crm.example/api/ai-call-steps/k")
        )
    );
    assert_eq!(body["assistant"]["firstMessage"], "Hi!");
    assert_eq!(
        body["assistant"]["voice"],
        json!({ "provider": "vapi", "voiceId": "v1" })
    );
    assert_eq!(
        body["assistant"]["model"]["messages"][0]["content"],
        "Book a visit\n\nSpeak Hindi."
    );
    let calls = seen.lock().unwrap().clone();
    let call = calls.iter().find(|s| s.path == "/call").unwrap();
    assert_eq!(call.header("authorization"), "Bearer vapi-secret-key");

    // One call with a voice of its own.
    let mut other = args;
    other["voice"] = json!("v2");
    ask(&h, "a4", MEMBER, "voice-agent.call", other).await;
    let voice = &bodies(&seen, "/call")[1]["assistant"]["voice"];
    assert_eq!(voice["voiceId"], "v2");

    let v = ask(
        &h,
        "r1",
        MEMBER,
        "voice-agent.result",
        json!({ "id": "call-1" }),
    )
    .await;
    let d = &v["data"];
    assert_eq!(
        (&d["status"], &d["seconds"], &d["cost"]),
        (&json!("completed"), &json!(45), &json!(0.12)),
        "{v}"
    );
    assert_eq!(d["transcript"], "AI: Hello\nUser: Hi");
    let v = ask(
        &h,
        "r2",
        MEMBER,
        "voice-agent.result",
        json!({ "id": "../x" }),
    )
    .await;
    assert!(v["error"].as_str().unwrap().contains("call's id"), "{v}");
    let v = ask(&h, "r3", MEMBER, "voice-agent.hangup", json!({})).await;
    assert!(v["error"].as_str().unwrap().contains("may not ask"), "{v}");
    let (_, list) = by(&h, OWNER, Method::GET, "/api/o/acme/connections", None).await;
    let vapi = list["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["provider"] == "vapi")
        .unwrap()
        .clone();
    assert!(!vapi.to_string().contains("vapi-secret-key"));
    h.drop().await;
}

#[tokio::test]
async fn an_ai_agent_picks_up_and_says_which_calls_it_took() {
    let call = |id: &str, kind: &str, status: &str| {
        json!({ "id": id, "type": kind, "status": status, "endedReason": "customer-ended-call",
            "customer": { "number": "+919876543210" }, "createdAt": "2026-01-01T10:00:00Z",
            "startedAt": "2026-01-01T10:00:00Z", "endedAt": "2026-01-01T10:00:30Z", "artifact": { "transcript": "User: Hi" } })
    };
    let (ctx, seen, live) = mock_live(vec![
        ("/assistant", ok(json!({ "id": "as-1" }))),
        (
            "/phone-number/pn-1",
            ok(json!({ "number": "+14155550100" })),
        ),
        (
            "/call",
            ok(json!([
                call("c1", "inboundPhoneCall", "ended"),
                call("c2", "inboundPhoneCall", "in-progress"),
                call("c3", "outboundPhoneCall", "ended"),
            ])),
        ),
    ])
    .await;
    let h = company(ctx).await;
    connect(
        &h,
        "vapi",
        json!({ "api_key": "k", "phone_number_id": "pn-1" }),
    )
    .await;
    let on = json!({ "on": true, "assistant": "", "instructions": "Take messages", "firstMessage": "Hello" });
    let v = ask(&h, "n1", OWNER, "voice-agent.answer", on.clone()).await;
    assert_eq!(
        v["data"],
        json!({ "assistant": "as-1", "number": "+14155550100" }),
        "{v}"
    );
    assert_eq!(
        bodies(&seen, "/phone-number/pn-1").last().unwrap()["assistantId"],
        "as-1"
    );
    // The assistant it knows is gone at the provider: a new one is made.
    let mut again = on;
    again["assistant"] = json!("as-0");
    let v = ask(&h, "n2", OWNER, "voice-agent.answer", again).await;
    assert_eq!(v["data"]["assistant"], "as-1", "{v}");
    assert_eq!(bodies(&seen, "/assistant/as-0").len(), 1);
    assert_eq!(bodies(&seen, "/assistant").len(), 2);
    let v = ask(
        &h,
        "n3",
        OWNER,
        "voice-agent.answer",
        json!({ "on": false }),
    )
    .await;
    assert_eq!(v["data"]["number"], "", "{v}");
    let off = bodies(&seen, "/phone-number/pn-1");
    assert!(off.last().unwrap()["assistantId"].is_null());

    let since = json!({ "since": "2026-01-01T09:00:00Z" });
    let v = ask(&h, "n4", OWNER, "voice-agent.answered", since).await;
    let calls = v["data"]["calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1, "{v}");
    assert_eq!(
        (&calls[0]["id"], &calls[0]["from"], &calls[0]["seconds"]),
        (&json!("c1"), &json!("+919876543210"), &json!(30))
    );
    let v = ask(&h, "n5", OWNER, "voice-agent.answered", json!({})).await;
    assert!(v["error"].as_str().unwrap().contains("since when"), "{v}");
    // Without a number nobody can be sent on to the agent, and an answer without an id is no assistant.
    live.lock().unwrap()[1].1 = ok(json!({}));
    let on = json!({ "on": true, "instructions": "Take messages" });
    let v = ask(&h, "n6", OWNER, "voice-agent.answer", on.clone()).await;
    assert!(
        v["error"].as_str().unwrap().contains("no phone number"),
        "{v}"
    );
    live.lock().unwrap()[0].1 = ok(json!({}));
    let v = ask(&h, "n7", OWNER, "voice-agent.answer", on).await;
    assert!(v["error"].as_str().unwrap().contains("did not make"), "{v}");
    h.drop().await;
}
