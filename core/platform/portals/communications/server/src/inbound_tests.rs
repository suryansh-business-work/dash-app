//! Incoming calls and workflow lines in a call's timeline.

use crate::inbound::{self, route};
use crate::tests::{ORG, world};
use axum::http::StatusCode;
use portal_engine::events::Envelope;
use serde_json::{Value, json};

fn ring(reference: &str, from: &str, to: &str) -> Envelope {
    Envelope::new(
        inbound::EVENT,
        "integrations",
        ORG,
        "integrations@events",
        1,
        json!({ "id": reference, "title": "Call", "values": { "from": from, "to": to, "reference": reference, "provider": "Twilio" } }),
    )
}

fn run(id: &str, status: &str, call: &str) -> Envelope {
    Envelope::new(
        "workflows.runs.updated",
        "workflows",
        ORG,
        "someone@acme.com",
        1,
        json!({ "id": id, "title": "Follow up", "values": { "name": "Follow up", "status": status, "workflow": "wf1", "steps": 2, "error": "No agent free", "call": call } }),
    )
}

async fn rows(w: &crate::tests::World, path: &str) -> Vec<Value> {
    let (_, r) = w.get(path).await;
    r["items"].as_array().cloned().unwrap_or_default()
}

#[tokio::test]
async fn an_incoming_call_is_routed_by_the_most_specific_rule() {
    let (w, _, _) = world().await;
    w.seed(
        "call-numbers",
        json!({ "label": "Help line", "number": "+91 98765 00001", "purpose": "support" }),
    )
    .await;
    w.seed(
        "call-routes",
        json!({ "name": "Anyone", "strategy": "fixed", "agents": "Meera" }),
    )
    .await;
    w.seed("call-routes", json!({ "name": "Help line", "number": "098765-00001", "strategy": "round-robin", "agents": "Asha\nRavi", "fallback": "Meera" })).await;
    w.h.send(ring("r1", "+91 90000 11111", "+919876500001"))
        .await;
    w.h.send(ring("r1", "+91 90000 11111", "+919876500001"))
        .await;
    w.h.send(ring("r2", "+91 90000 22222", "+919876500001"))
        .await;
    w.h.send(ring("r3", "+91 90000 33333", "+919876500001"))
        .await;
    w.h.send(ring("r4", "+91 90000 44444", "+919876500002"))
        .await;
    let calls = rows(&w, "/logs/calls?sort=createdAt&dir=asc").await;
    let agents: Vec<&str> = calls
        .iter()
        .map(|c| c["values"]["agent"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        agents,
        ["Asha", "Ravi", "Asha", "Meera"],
        "one call for each reference; each agent in turn; the rule for any number takes the rest"
    );
    let first = &calls[0]["values"];
    assert_eq!(first["direction"], "inbound");
    assert_eq!(first["purpose"], "support");
    assert_eq!(first["status"], "ringing");
    assert_eq!(first["fromNumber"], "+919876500001");
    assert!(
        calls[3]["values"]["purpose"].is_null(),
        "a number that is not listed has no purpose"
    );
    let lines = rows(&w, "/logs/call-events?sort=createdAt&dir=asc").await;
    assert_eq!(
        lines[0]["values"]["message"],
        "Incoming call routed to Asha by “Help line”"
    );
    assert_eq!(lines.len(), 4);
    w.h.drop().await;
}

#[tokio::test]
async fn the_agent_who_last_spoke_to_a_caller_takes_the_next_call() {
    let (w, _, _) = world().await;
    w.seed("call-routes", json!({ "name": "Regulars", "strategy": "last-agent", "agents": "Asha, Ravi", "fallback": "Ravi" })).await;
    w.seed("calls", json!({ "contact": "Neha", "phone": "+91 90000 55555", "direction": "inbound", "status": "completed", "agent": "Meera" })).await;
    w.h.send(ring("a1", "+91 90000 55555", "+919876500001"))
        .await;
    w.h.send(ring("a2", "+91 90000 66666", "+919876500001"))
        .await;
    let calls = rows(&w, "/logs/calls?sort=createdAt&dir=asc").await;
    let by: Vec<&str> = calls
        .iter()
        .filter(|c| c["values"]["status"] == "ringing")
        .map(|c| c["values"]["agent"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        by,
        ["Meera", "Ravi"],
        "a known caller goes back to their agent, a new one to the fallback"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_call_nobody_can_take_says_so() {
    let (w, _, _) = world().await;
    let records = &w.h.records;
    let none = route(records, ORG, "+919876500001", "+91 90000 11111")
        .await
        .unwrap();
    assert_eq!((none.agent, none.route), (None, None));
    assert_eq!(none.why, "Incoming call: no routing rule matched");
    w.seed(
        "call-routes",
        json!({ "name": "Empty", "strategy": "round-robin" }),
    )
    .await;
    let empty = route(records, ORG, "+919876500001", "x").await.unwrap();
    assert_eq!(empty.why, "Incoming call: “Empty” has nobody to take it");
    w.seed(
        "call-routes",
        json!({ "name": "Off", "number": "+919876500009", "agents": "Asha", "active": false }),
    )
    .await;
    assert_eq!(
        route(records, ORG, "+919876500009", "x")
            .await
            .unwrap()
            .route
            .unwrap()
            .1,
        "Empty",
        "a rule that is not in use is left out"
    );
    // Calls with no caller or reference are not calls.
    w.h.send(ring("", "+91 90000 11111", "+919876500001")).await;
    w.h.send(ring("z", "", "+919876500001")).await;
    let calls = rows(&w, "/logs/calls").await;
    assert!(calls.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn a_workflow_writes_its_outcome_into_the_calls_timeline() {
    let (w, _, _) = world().await;
    let id = w.seed("calls", json!({ "contact": "Neha", "phone": "+91 90000 55555", "status": "completed", "reference": "CA123" })).await;
    w.h.send(run("run1", "running", &id)).await;
    w.h.send(run("run1", "succeeded", &id)).await;
    w.h.send(run("run1", "succeeded", &id)).await;
    let mut failed = run("run2", "failed", "CA123");
    failed.data["values"]["path"] = json!([
        { "key": "start", "title": "A call ended", "status": "succeeded", "error": "" },
        { "key": "wait", "title": "", "status": "waiting", "error": "" },
        { "key": "ask", "title": "", "status": "failed", "error": "Nobody there" },
        { "key": "tell", "title": "Tell", "status": "failed", "error": "" },
    ]);
    w.h.send(failed).await;
    w.h.send(run("run3", "failed", "nothing like it")).await;
    w.h.send(run("run4", "failed", "")).await;
    let lines = rows(&w, "/logs/call-events?sort=createdAt&dir=asc").await;
    let said: Vec<(&str, &str, &str)> = lines
        .iter()
        .map(|l| {
            (
                l["values"]["kind"].as_str().unwrap(),
                l["values"]["level"].as_str().unwrap(),
                l["values"]["message"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (
                "workflow",
                "info",
                "Workflow “Follow up” finished (2 steps)"
            ),
            ("workflow", "info", "Step “A call ended” done"),
            ("workflow", "warn", "Step “ask” failed: Nobody there"),
            ("workflow", "warn", "Step “Tell” failed"),
            (
                "workflow",
                "error",
                "Workflow “Follow up” failed: No agent free"
            ),
        ],
        "an ended run once, found by the call's id or the carrier's reference; the rest nothing"
    );
    assert_eq!(lines[0]["values"]["workflow"], "wf1");
    assert_eq!(lines[0]["values"]["run"], "run1");
    w.h.drop().await;
}

#[tokio::test]
async fn a_call_placed_here_is_followed_to_its_price_and_recording() {
    let (w, _, _) = world().await;
    let base = json!({ "summary": "Asha", "recipient": "+919876543210", "channel": "call", "provider": "Vobiz", "requestedBy": "crm",
        "sentAt": "2026-12-19T10:00:00Z", "reference": "r1", "status": "initiated", "fromNumber": "+919800000000", "durationMs": 312 });
    let told = |made: bool, more: Value| {
        let mut values = base.clone();
        let more = more.as_object().unwrap().clone();
        values.as_object_mut().unwrap().extend(more);
        let kind = format!(
            "integrations.deliveries.{}",
            if made { "created" } else { "updated" }
        );
        let data =
            json!({ "id": "d1", "title": "Asha", "values": values, "source": "crm.calls:c1" });
        Envelope::new(&kind, "integrations", ORG, "integrations@events", 1, data)
    };
    let call = async || {
        let (s, page) = w.get("/m/calls").await;
        assert_eq!((s, &page["total"]), (StatusCode::OK, &json!(1)), "{page}");
        page["items"][0]["values"].clone()
    };
    w.h.send(told(true, json!({}))).await;
    let c = call().await;
    assert_eq!(
        (&c["status"], &c["fromNumber"], &c["durationSeconds"]),
        (&json!("initiated"), &json!("+919800000000"), &Value::Null)
    );
    for (phase, status) in [
        ("agent-ringing", "ringing"),
        ("customer-ringing", "ringing"),
        ("talking", "in-progress"),
    ] {
        w.h.send(told(false, json!({ "phase": phase }))).await;
        assert_eq!(call().await["status"], status);
    }
    let end = json!({ "phase": "talking", "status": "completed", "durationMs": 42_000 });
    w.h.send(told(false, end.clone())).await;
    let c = call().await;
    assert_eq!(
        (&c["status"], c["durationSeconds"].as_f64()),
        (&json!("completed"), Some(42.0))
    );
    let mut priced = end;
    priced["cost"] = json!(1.25);
    priced["currency"] = json!("INR");
    w.h.send(told(false, priced.clone())).await;
    w.h.send(told(false, priced.clone())).await;
    priced["recordingUrl"] = json!("https://rec.example/a.mp3");
    w.h.send(told(false, priced.clone())).await;
    w.h.send(told(false, priced)).await;
    let c = call().await;
    assert_eq!(c["recordingUrl"], "https://rec.example/a.mp3");
    assert_eq!(
        (&c["cost"], &c["costCurrency"]),
        (&json!(1.25), &json!("inr"))
    );
    let (_, lines) = w.get("/m/call-events?pageSize=50").await;
    assert_eq!(lines["total"], 7, "{lines}");
    assert!(lines.to_string().contains("The recording is ready"));
    assert!(lines.to_string().contains("The call cost 1.25 INR"));
    w.h.drop().await;
}
