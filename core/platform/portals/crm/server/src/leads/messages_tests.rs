//! One message to one person: a file and an AI draft in the WhatsApp chat, an answer drafted for an email, and an SMS
//! to a lead and to a contact.

use super::support::{Crew, ORG};
use super::tests::cafe;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use serde_json::{Map, Value, json};

async fn outbox(w: &Crew) -> Vec<RecordView> {
    w.h.records
        .all(ORG, "broadcast-messages", &Map::new())
        .await
        .unwrap()
}

async fn heard(w: &Crew, text: &str) {
    let at = crate::store::now_iso();
    let values = json!({ "channel": "whatsapp", "connection": "c1", "from": "919876543210", "name": "Asha", "kind": "text", "text": text, "at": at });
    let data = json!({ "id": "m1", "title": "Asha", "values": values });
    let kind = "integrations.inbound-messages.created";
    w.h.send(Envelope::new(
        kind,
        "integrations",
        ORG,
        "integrations@events",
        0,
        data,
    ))
    .await;
}

#[tokio::test]
async fn a_chat_takes_an_uploaded_file_and_a_draft_from_the_talk() {
    let w = Crew::new(true, false).await;
    let id = w
        .create(cafe("Blue Cafe", "+91 98765 43210"), json!({}))
        .await;
    let draft = format!("/leads/{id}/draft");
    let refused = async |body: Value| w.call(&w.member, Method::POST, &draft, Some(body)).await.0;
    for bad in [
        json!({ "channel": "fax", "goal": "x" }),
        json!({ "channel": "whatsapp" }),
        json!({ "channel": "sms", "goal": "x".repeat(601) }),
    ] {
        assert_eq!(refused(bad).await, StatusCode::UNPROCESSABLE_ENTITY);
    }

    heard(&w, "Is the hall free?").await;
    let ask = w.call(
        &w.member,
        Method::POST,
        &draft,
        Some(json!({ "channel": "whatsapp" })),
    );
    let said = json!({ "message": " Yes, on Friday. " }).to_string();
    let ((s, made), _) = tokio::join!(ask, w.h.ai_reply(ORG, Ok(&said), 20));
    assert_eq!(
        (s, &made["message"]),
        (StatusCode::OK, &json!("Yes, on Friday."))
    );
    let talk = super::whatsapp::talk(&w.h.records, ORG, &id).await.unwrap();
    assert_eq!(talk, "Lead: Is the hall free?");
    let ask = w.call(
        &w.member,
        Method::POST,
        &draft,
        Some(json!({ "channel": "sms", "goal": "Say hello" })),
    );
    let ((s, _), _) = tokio::join!(ask, w.h.ai_reply(ORG, Ok(r#"{"message":" "}"#), 20));
    assert_eq!(s, StatusCode::BAD_GATEWAY);

    let up = format!("/api/o/{ORG}/files");
    let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];
    let (s, file) = w.h.upload(&up, "our hall.png", &png, Some(&w.member)).await;
    assert!(s.is_success(), "{file}");
    let chat = format!("/leads/{id}/whatsapp");
    let hall =
        json!({ "to": "9876543210", "mode": "text", "text": "Our hall", "file": file["id"] });
    w.ok(&w.member, Method::POST, &chat, Some(hall.clone()))
        .await;
    let sent = outbox(&w).await;
    let url = sent[0].values["mediaUrl"].as_str().unwrap().to_owned();
    assert!(
        url.contains("/api/crm-mail-files/") && url.ends_with("/our_hall.png"),
        "{url}"
    );
    let at = &url[url.find("/api/").unwrap()..];
    let got =
        w.h.raw(Method::GET, at, axum::body::Body::empty(), None, None)
            .await;
    assert_eq!(got.status(), StatusCode::OK);
    let mut gone = hall;
    gone["file"] = json!("none");
    let (s, _) = w.call(&w.member, Method::POST, &chat, Some(gone)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // The same file for many leads.
    let values = json!({ "name": "Hall", "channel": "whatsapp", "message": "Hi {{ first_name }}", "file": file });
    let b = w
        .raw_ok(
            &w.member,
            Method::POST,
            "/m/broadcasts",
            Some(json!({ "values": values })),
        )
        .await;
    let b = b["id"].as_str().or(b["record"]["id"].as_str()).unwrap();
    let go = json!({ "action": "start", "agree": true });
    w.ok(
        &w.member,
        Method::POST,
        &format!("/broadcasts/{b}/status"),
        Some(go),
    )
    .await;
    let waiting = crate::store::coll(&w.h.records.db, portal_engine::sender::QUEUE)
        .find_one(mongodb::bson::doc! { "batch": b })
        .await
        .unwrap()
        .unwrap();
    assert!(
        format!("{waiting:?}").contains("/our_hall.png"),
        "{waiting:?}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn one_sms_goes_to_a_lead_or_a_contact_and_stays_in_their_history() {
    let w = Crew::new(false, false).await;
    let id = w
        .create(cafe("Blue Cafe", "+91 98765 43210"), json!({}))
        .await;
    let to = format!("/leads/{id}/sms");
    let hello = json!({ "to": "+91 98765 43210", "text": "See you at 5" });
    w.ok(&w.member, Method::POST, &to, Some(hello.clone()))
        .await;
    let sent = outbox(&w).await;
    assert_eq!(
        (
            &sent[0].values["channel"],
            &sent[0].values["recipient"],
            &sent[0].values["body"]
        ),
        (
            &json!("sms"),
            &json!("919876543210"),
            &json!("See you at 5")
        )
    );
    for (key, value) in [
        ("to", json!("+91 11111 22222")),
        ("text", json!(" ")),
        ("text", json!("x".repeat(481))),
    ] {
        let mut bad = hello.clone();
        bad[key] = value;
        let (s, _) = w.call(&w.member, Method::POST, &to, Some(bad)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{key}");
    }
    let quiet = w
        .create(
            cafe("Red Cafe", "+91 98765 43211"),
            json!({ "doNotContact": true }),
        )
        .await;
    let body = json!({ "to": "+91 98765 43211", "text": "Hi" });
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{quiet}/sms"),
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let contact = async |values: Value| {
        let made = w
            .raw_ok(
                &w.member,
                Method::POST,
                "/m/contacts",
                Some(json!({ "values": values })),
            )
            .await;
        made["id"]
            .as_str()
            .or(made["record"]["id"].as_str())
            .unwrap()
            .to_owned()
    };
    let asha = contact(json!({ "name": "Asha", "phone": "+91 98765 43210" })).await;
    w.ok(
        &w.member,
        Method::POST,
        &format!("/contacts/{asha}/sms"),
        Some(hello.clone()),
    )
    .await;
    let page = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/contacts/{asha}/page"),
            None,
        )
        .await;
    assert_eq!(page["activities"][0]["values"]["notes"], "See you at 5");
    let red = contact(json!({ "name": "Red", "phone": "+91 98765 43211", "lead": quiet })).await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/contacts/{red}/sms"),
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = w
        .call(&w.member, Method::POST, "/contacts/none/sms", Some(hello))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}
