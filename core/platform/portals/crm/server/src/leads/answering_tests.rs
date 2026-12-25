//! The AI agent that takes incoming calls: the settings, whose phones ring then, and the calls it took. Integrations is
//! played by the test.

use super::answering::{Choice, When, collect, save, sweep};
use super::calling::LINE;
use super::support::{Crew, ORG};
use crate::store;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::asks::serve;
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const PATH: &str = "/settings/ai-answering";
const AGENT: &str = "+14155550100";

fn choice(when: When) -> Choice {
    Choice {
        when,
        instructions: "Take a message".into(),
        new_leads: true,
        ..Choice::default()
    }
}

/// Switches the agent on, or off, as the owner.
async fn chosen(c: &Crew, when: When, revision: i64) -> Vec<Value> {
    let mut to = choice(when);
    to.revision = revision;
    let done = save(&c.h.records, ORG, &to, "owner@acme.com");
    let (v, asked) = serve(&LINE, &c.h, ORG, done, |_| {
        Ok(json!({ "assistant": "as-1", "number": AGENT }))
    })
    .await;
    assert_eq!(v.unwrap()["revision"], revision + 1);
    asked
}

fn event(kind: &str, reference: &str, from: &str, more: Value) -> Envelope {
    let mut values = json!({ "from": from, "to": "+911140000000", "reference": reference, "provider": "twilio-voice", "connection": "tw1" });
    for (k, v) in more.as_object().unwrap() {
        values[k] = v.clone();
    }
    let data =
        json!({ "id": reference, "title": from, "changed": [], "source": null, "values": values });
    let kind = format!("integrations.inbound-calls.{kind}");
    Envelope::new(&kind, "integrations", ORG, "integrations@events", 0, data)
}

fn took(id: &str, from: &str) -> Value {
    let ended = DateTime::now().try_to_rfc3339_string().unwrap();
    json!({ "id": id, "status": "completed", "seconds": 40, "cost": null, "currency": null, "recordingUrl": "https://rec.example/a.wav",
        "transcript": "", "error": "", "from": from, "at": ended, "endedAt": ended })
}

async fn collected(c: &Crew, calls: Value) {
    let (done, asked) = serve(&LINE, &c.h, ORG, collect(&c.h.records, ORG), |_| {
        Ok(json!({ "calls": calls }))
    })
    .await;
    done.unwrap();
    assert_eq!(asked[0]["kind"], "voice-agent.answered");
}

async fn logs(c: &Crew, lead: &str) -> Vec<Value> {
    let v = c
        .ok(&c.member, Method::GET, &format!("/comms?lead={lead}"), None)
        .await;
    let list = v["items"].as_array().or_else(|| v["logs"].as_array());
    list.cloned().unwrap()
}

#[tokio::test]
async fn an_owner_chooses_when_the_agent_answers() {
    let c = Crew::new(true, false).await;
    let v = c.ok(&c.member, Method::GET, PATH, None).await;
    assert_eq!(
        (&v["when"], &v["newLeads"], &v["canManage"], &v["number"]),
        (&json!("never"), &json!(true), &json!(false), &json!(""))
    );
    let body = json!({ "when": "always", "instructions": "", "firstMessage": "x".repeat(301) });
    let (s, _) = c
        .call(&c.member, Method::PUT, PATH, Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = c.call(&c.owner, Method::PUT, PATH, Some(body)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        e["fields"]["instructions"].is_string() && e["fields"]["firstMessage"].is_string(),
        "{e}"
    );
    // Off from the start: nothing is asked of the provider.
    let off = json!({ "when": "never" });
    let v = c.ok(&c.owner, Method::PUT, PATH, Some(off.clone())).await;
    assert_eq!((&v["revision"], &v["canManage"]), (&json!(1), &json!(true)));
    let (s, _) = c.call(&c.owner, Method::PUT, PATH, Some(off)).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let script = json!({ "values": { "name": "Desk", "script": "We open at nine.", "language": "auto", "active": true } });
    let script = c
        .raw_ok(&c.owner, Method::POST, "/m/call-scripts", Some(script))
        .await;
    let on = json!({ "when": "unanswered", "prompt": script["id"], "firstMessage": " Hello ", "newLeads": true, "revision": 1 });
    let (done, asked) = serve(
        &LINE,
        &c.h,
        ORG,
        c.call(&c.owner, Method::PUT, PATH, Some(on)),
        |_| Ok(json!({ "assistant": "as-1", "number": AGENT })),
    )
    .await;
    assert_eq!(done.1["number"], AGENT, "{}", done.1);
    let args = &asked[0]["args"];
    let said = args["instructions"].as_str().unwrap();
    assert!(
        said.contains("calls of Acme") && said.contains("SCRIPT\nWe open at nine."),
        "{said}"
    );
    assert_eq!(args["firstMessage"], "Hello");
    // Switching it off takes it from the number.
    let asked = chosen(&c, When::Never, 2).await;
    assert_eq!(asked[0]["args"], json!({ "on": false }));
    let mut mcp = c.h.mcp().await;
    let v = mcp
        .call("crm_get_ai_answering", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(v["when"], "never");
    c.h.drop().await;
}

#[tokio::test]
async fn calls_go_on_to_the_agent_and_land_on_the_lead() {
    let c = Crew::new(true, false).await;
    chosen(&c, When::Always, 0).await;
    let contact = json!([{ "name": "Asha", "phone": "+91 98765 43210" }]);
    let lead = c
        .create(
            json!({ "name": "Blue Cafe", "leadType": "business", "contacts": contact }),
            json!({}),
        )
        .await;
    let routed = async |reference: &str| -> Value {
        let ev = event(
            "created",
            reference,
            "+919876543210",
            json!({ "ringsPeople": true }),
        );
        let wait = async {
            c.h.send(ev).await;
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        };
        let (_, asked) = serve(&LINE, &c.h, ORG, wait, |_| Ok(json!({ "phones": 1 }))).await;
        asked[0]["args"].clone()
    };
    assert_eq!(
        routed("R1").await,
        json!({ "reference": "R1", "phones": [AGENT], "only": true })
    );
    let end = |reference: &str, from: &str| {
        let how = json!({ "status": "answered", "phone": AGENT, "seconds": 40, "callerId": "+911140000000" });
        event("updated", reference, from, how)
    };
    c.h.send(end("R1", "+919876543210")).await;
    let log = &logs(&c, &lead).await[0];
    assert_eq!(
        (&log["status"], &log["mode"]),
        (&json!("COMPLETED"), &json!("AI")),
        "{log}"
    );

    // The provider saw the organization's own number: it is the call that was just sent on. A second one nobody told
    // of yet waits.
    collected(
        &c,
        json!([
            took("v1", "+911140000000"),
            took("v2", "+911140000000"),
            json!({})
        ]),
    )
    .await;
    let list = logs(&c, &lead).await;
    assert_eq!(list.len(), 1);
    assert_eq!(
        (&list[0]["talkSeconds"], &list[0]["recordingUrl"]),
        (&json!(40), &json!("https://rec.example/a.wav"))
    );

    // Somebody new was sent on, and somebody known rang the agent's own number.
    c.h.send(end("R2", "+919811111111")).await;
    collected(
        &c,
        json!([
            took("v1", "+911140000000"),
            took("v2", "+911140000000"),
            took("v3", "+919876543210")
        ]),
    )
    .await;
    assert_eq!(logs(&c, &lead).await.len(), 2);
    let found = c
        .ok(
            &c.member,
            Method::GET,
            "/calls/lookup?number=9811111111",
            None,
        )
        .await;
    let new = found["leads"][0]["id"].as_str().expect("a new lead");
    assert_eq!(logs(&c, new).await[0]["mode"], "AI");

    // Only calls nobody took: the people ring first. Unknown callers make no lead when that is off.
    let mut to = choice(When::Unanswered);
    (to.new_leads, to.revision) = (false, 1);
    let saved = save(&c.h.records, ORG, &to, "owner@acme.com");
    serve(&LINE, &c.h, ORG, saved, |_| {
        Ok(json!({ "assistant": "as-1", "number": AGENT }))
    })
    .await
    .0
    .unwrap();
    assert_eq!(
        routed("R3").await,
        json!({ "reference": "R3", "phones": [], "last": AGENT })
    );
    collected(
        &c,
        json!([took("v4", "+919822222222"), took("v5", "anonymous")]),
    )
    .await;
    let found = c
        .ok(
            &c.member,
            Method::GET,
            "/calls/lookup?number=9822222222",
            None,
        )
        .await;
    assert_eq!(found["leads"].as_array().map(Vec::len), Some(0), "{found}");

    // Every minute the same is done for each organization with the agent on.
    let (done, asked) = serve(&LINE, &c.h, ORG, sweep(&c.h.records), |_| {
        Err("Vapi is down.".into())
    })
    .await;
    assert!(done.is_err());
    assert_eq!(asked.len(), 1);
    let kept = store::coll(&c.h.records.db, "crm_ai_answered");
    assert_eq!(
        kept.count_documents(doc! { "call": "v2" }).await.unwrap(),
        1
    );
    c.h.drop().await;
}
