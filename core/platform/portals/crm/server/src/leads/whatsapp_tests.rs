//! A lead's WhatsApp chat end to end against MongoDB: what people write to the number lands on the lead with it, what
//! the team writes waits in the outbox, and WhatsApp's rules (24-hour window, templates, STOP) hold.

use super::tab_tests::{Lead, ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

fn said(id: &str, from: &str, text: &str, at: &str) -> Envelope {
    let values = json!({ "channel": "whatsapp", "connection": "c1", "from": from, "name": "Asha", "kind": "text", "text": text, "at": at });
    Envelope::new(
        "integrations.inbound-messages.created",
        "integrations",
        ORG,
        "integrations@events",
        0,
        json!({ "id": id, "title": "Asha", "values": values }),
    )
}

fn template(id: &str, name: &str, status: &str, variables: i64) -> Envelope {
    let values = json!({ "name": name, "language": "en", "status": status, "body": "Hi {{1}}, your table is booked for {{2}}.", "variables": variables, "category": "utility" });
    Envelope::new(
        "integrations.templates.updated",
        "integrations",
        ORG,
        "integrations@events",
        0,
        json!({ "id": id, "title": name, "values": values }),
    )
}

fn ago(hours: i64) -> String {
    let at = mongodb::bson::DateTime::from_millis(
        mongodb::bson::DateTime::now().timestamp_millis() - hours * 3_600_000,
    );
    at.try_to_rfc3339_string().unwrap()
}

async fn chat(w: &World, lead: &str) -> Value {
    w.ok(
        &w.member,
        Method::GET,
        &format!("/leads/{lead}/whatsapp"),
        None,
    )
    .await
}

async fn send(w: &World, lead: &str, body: Value) -> (StatusCode, Value) {
    w.call(
        &w.member,
        Method::POST,
        &format!("/leads/{lead}/whatsapp"),
        Some(body),
    )
    .await
}

#[tokio::test]
async fn a_message_lands_on_the_lead_with_the_number_and_opens_the_window() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let other = w.lead(json!({ "name": "Green Cafe", "contacts": [{ "name": "Bo", "phone": "+91 11111 22222", "email": "bo@green.in" }] })).await;
    let start = chat(&w, &lead).await;
    assert_eq!(start["numbers"][0]["tail"], "9876543210");
    assert_eq!(
        (
            start["numbers"][0]["windowOpen"].clone(),
            start["messages"].as_array().unwrap().len()
        ),
        (json!(false), 0)
    );

    let hello = said("m1", "919876543210", "Is the hall free?", &ago(1));
    w.h.send(hello.clone()).await;
    w.h.send(hello).await;
    w.h.send(said("m2", "+49 170 0000000", "Stranger", &ago(1)))
        .await;
    let got = chat(&w, &lead).await;
    assert_eq!(
        got["messages"].as_array().unwrap().len(),
        1,
        "once, and only on its lead: {got}"
    );
    assert_eq!(
        (
            got["messages"][0]["direction"].as_str(),
            got["messages"][0]["text"].as_str()
        ),
        (Some("IN"), Some("Is the hall free?"))
    );
    assert_eq!(got["numbers"][0]["windowOpen"], true);
    assert!(got["numbers"][0]["closesAt"].is_string());
    assert_eq!(
        chat(&w, &other).await["messages"].as_array().unwrap().len(),
        0
    );
    // The page counts it.
    assert_eq!(
        w.ok(&w.member, Method::GET, &format!("/leads/{lead}/view"), None)
            .await["counts"]["whatsapp"],
        1
    );
    w.h.drop().await;
}

#[tokio::test]
async fn free_text_goes_only_inside_the_window_and_waits_in_the_outbox() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let write = |text: &str| json!({ "to": "+91 98765 43210", "mode": "text", "text": text });
    let (s, v) = send(&w, &lead, write("Yes, it is free")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        v["fields"]["mode"].as_str().unwrap().contains("24-hour"),
        "{v}"
    );

    w.h.send(said("old", "919876543210", "Hello", &ago(30)))
        .await;
    assert_eq!(
        send(&w, &lead, write("Too late")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    w.h.send(said("new", "919876543210", "Hello again", &ago(2)))
        .await;
    for (body, field) in [
        (json!({ "to": "", "mode": "text", "text": "x" }), "to"),
        (
            json!({ "to": "+1 202 555 0100", "mode": "text", "text": "x" }),
            "to",
        ),
        (write("  "), "text"),
        (write(&"a".repeat(1001)), "text"),
        (
            json!({ "to": "9876543210", "mode": "carrier-pigeon" }),
            "mode",
        ),
    ] {
        let (s, v) = send(&w, &lead, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let mut with_media = write("Here is the menu");
    with_media["mediaUrl"] = json!("ftp://x");
    assert_eq!(
        send(&w, &lead, with_media.clone()).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    with_media["mediaUrl"] = json!("https://files.example/menu.pdf");
    let (s, v) = send(&w, &lead, with_media).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let rows =
        w.h.records
            .all(ORG, "broadcast-messages", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(rows.len(), 1);
    let m = &rows[0].values;
    assert_eq!(
        (
            m["channel"].as_str(),
            m["status"].as_str(),
            m["recipient"].as_str(),
            m["lead"].as_str()
        ),
        (
            Some("whatsapp"),
            Some("queued"),
            Some("919876543210"),
            Some(lead.as_str())
        )
    );
    assert_eq!(m["mediaUrl"], "https://files.example/menu.pdf");
    let got = chat(&w, &lead).await;
    let last = got["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (
            last["direction"].as_str(),
            last["status"].as_str(),
            last["text"].as_str()
        ),
        (Some("OUT"), Some("queued"), Some("Here is the menu"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_template_works_outside_the_window_when_it_is_approved() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let ask = |name: &str, values: Value| json!({ "to": "9876543210", "mode": "template", "template": name, "variables": values });
    // Nothing is known yet: the name is taken as typed, and Integrations refuses what the provider would.
    assert_eq!(
        send(
            &w,
            &lead,
            json!({ "to": "9876543210", "mode": "template", "template": " " })
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (s, _) = send(&w, &lead, json!({ "to": "9876543210", "mode": "template", "template": "booking", "language": "en", "variables": vec!["x"; 21] })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        send(&w, &lead, ask("welcome", json!(["Asha"]))).await.0,
        StatusCode::OK
    );

    w.h.send(template("t1", "booking", "approved", 2)).await;
    w.h.send(template("t2", "promo", "rejected", 0)).await;
    let known = chat(&w, &lead).await["templates"].clone();
    assert_eq!(known.as_array().unwrap().len(), 2);
    assert_eq!(known[0]["name"], "booking");
    for (body, field) in [
        (ask("welcome", json!([])), "template"),
        (ask("promo", json!([])), "template"),
        (ask("booking", json!(["Asha"])), "variables"),
    ] {
        let (s, v) = send(&w, &lead, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let (s, v) = send(&w, &lead, ask("Booking", json!(["Asha", "8 pm"]))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let rows =
        w.h.records
            .all(ORG, "broadcast-messages", &serde_json::Map::new())
            .await
            .unwrap();
    let m = &rows
        .iter()
        .find(|r| r.values["template"] == "booking")
        .unwrap()
        .values;
    assert_eq!(m["body"], "Hi Asha, your table is booked for 8 pm.");
    assert_eq!(
        (m["templateLanguage"].as_str(), m["variables"].as_str()),
        (Some("en"), Some("[\"Asha\",\"8 pm\"]"))
    );
    // A template that is taken back is forgotten.
    w.h.send(Envelope::new(
        "integrations.templates.deleted",
        "integrations",
        ORG,
        "integrations@events",
        0,
        json!({ "id": "t2", "values": {} }),
    ))
    .await;
    assert_eq!(
        chat(&w, &lead).await["templates"].as_array().unwrap().len(),
        1
    );
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_is_written_to_who_said_stop_or_asked_not_to_be_contacted() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    let text = json!({ "to": "9876543210", "mode": "text", "text": "Hi" });
    w.h.send(said("s1", "919876543210", "STOP", &ago(1))).await;
    assert_eq!(chat(&w, &lead).await["numbers"][0]["optedOut"], true);
    let (s, v) = send(&w, &lead, text.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("STOP"));
    w.h.send(said("s2", "919876543210", "start", &ago(0))).await;
    assert_eq!(send(&w, &lead, text.clone()).await.0, StatusCode::OK);

    let quiet = w.lead(json!({ "name": "Quiet", "doNotContact": true, "contacts": [{ "name": "Q", "phone": "+91 22222 33333", "email": "q@q.in" }] })).await;
    let (s, _) = send(
        &w,
        &quiet,
        json!({ "to": "2222233333", "mode": "template", "template": "x" }),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(chat(&w, &quiet).await["doNotContact"], true);
    assert_eq!(
        w.call(&w.member, Method::GET, "/leads/nope/whatsapp", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_reads_and_writes_the_chat_with_a_yes() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    w.h.send(said("m1", "919876543210", "Hello", &ago(1))).await;
    let mut mcp = w.h.mcp().await;
    let read = mcp
        .call("crm_lead_whatsapp", json!({ "org": ORG, "lead": lead }))
        .await
        .unwrap();
    assert_eq!(read["messages"][0]["text"], "Hello");
    let ask = json!({ "org": ORG, "reason": "Asked to", "lead": lead, "to": "9876543210", "mode": "text", "text": "Hi Asha" });
    assert!(
        mcp.call("crm_send_lead_whatsapp", ask.clone())
            .await
            .is_err(),
        "it must ask the user first"
    );
    let mut yes = ask;
    yes["confirm"] = json!(true);
    assert_eq!(
        mcp.call("crm_send_lead_whatsapp", yes).await.unwrap()["ok"],
        true
    );
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_sees_nothing() {
    let w = world(false).await;
    let lead = w.lead(json!({})).await;
    w.h.send(said("m1", "919876543210", "Hello", &ago(1))).await;
    let url = format!("/api/o/other/crm/leads/{lead}/whatsapp");
    let (s, _) = w.h.call(Method::GET, &url, None, Some(&w.member)).await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_phone_reads_the_chat_and_answers_it() {
    let w = world(false).await;
    let sam = &w.member;
    let lead = w.lead(json!({})).await;
    let url = format!("/phone/leads/{lead}/whatsapp");
    let read = || w.ok(sam, Method::GET, &url, None);
    assert_eq!(read().await, json!({ "messages": [], "canSend": false }));
    let (status, _) = w
        .call(sam, Method::POST, &url, Some(json!({ "body": "Hi" })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    w.h.send(template("t1", "table_ready", "approved", 2)).await;
    let page = w
        .ok(
            sam,
            Method::GET,
            &format!("/screens/lead/{lead}/whatsapp"),
            None,
        )
        .await;
    assert!(page.to_string().contains("table_ready"), "{page}");
    let form = w
        .ok(
            sam,
            Method::GET,
            &format!("/screens/lead/{lead}/whatsapp/table_ready/en"),
            None,
        )
        .await;
    let typed = json!({ "template.v0": "Asha", "template.v1": "8 pm" });
    let (_, to, body) = dashapp_sdui::testing::submit(&form, "Send", &typed);
    let (status, v) = w.h.call(Method::POST, &to, Some(body), Some(sam)).await;
    assert!(status.is_success(), "{v}");

    w.h.send(said("m1", "919876543210", "Is the hall free?", &ago(1)))
        .await;
    let got = read().await;
    assert_eq!(got["canSend"], true);
    let bodies: Vec<&str> = got["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["body"].as_str())
        .collect();
    assert!(
        bodies.contains(&"Is the hall free?")
            && bodies.contains(&"Hi Asha, your table is booked for 8 pm."),
        "{bodies:?}"
    );
    w.ok(sam, Method::POST, &url, Some(json!({ "body": "It is." })))
        .await;
    let got = read().await;
    let last = got["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["body"] == "It is.")
        .unwrap();
    assert_eq!(
        (&last["mine"], &last["role"]),
        (&json!(true), &json!("team"))
    );
}
