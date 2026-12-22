//! Messages people send, from each provider's post to the event the portals get; the numbers they hear of; and
//! messages with buttons, lists and files.

use crate::adapters::{self, Choice, Outbound};
use crate::dispatch;
use crate::inbound::{Message, read};
use crate::mock_tests::{conn, mock, ok};
use crate::{Integrations, vault::Vault};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use http_body_util::BodyExt;
use mongodb::bson::{Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::Arc;

fn one(provider: &str, config: Value, post: Value) -> Message {
    let mut all = read(&conn(provider, config, json!({})), &post);
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

pub fn from_meta(message: Value) -> Value {
    json!({ "object": "whatsapp_business_account", "entry": [{ "changes": [{ "field": "messages", "value": {
        "metadata": { "display_phone_number": "91 98000 00000", "phone_number_id": "77" },
        "contacts": [{ "profile": { "name": "Asha" }, "wa_id": "919876543210" }],
        "messages": [message] } }] }] })
}

#[test]
fn reads_metas_messages() {
    let meta = |m: Value| {
        let mut m = m;
        m["from"] = json!("919876543210");
        m["id"] = json!("wamid.1");
        m["timestamp"] = json!("1760000000");
        one("meta-whatsapp", json!({}), from_meta(m))
    };
    assert_eq!(
        meta(json!({ "type": "text", "text": { "body": " Hi " } })),
        Message {
            number: "+919800000000".into(),
            from: "+919876543210".into(),
            name: "Asha".into(),
            id: "wamid.1".into(),
            kind: "text",
            text: "Hi".into(),
            at: Some(1_760_000_000),
            ..Message::default()
        }
    );
    let list = meta(
        json!({ "type": "interactive", "interactive": { "type": "list_reply", "list_reply": { "id": "r2", "title": "Pune" } } }),
    );
    assert_eq!(
        (list.kind, list.reply_id.as_str(), list.text.as_str()),
        ("list", "r2", "Pune")
    );
    let button = meta(
        json!({ "type": "interactive", "interactive": { "type": "button_reply", "button_reply": { "id": "yes", "title": "Yes" } } }),
    );
    assert_eq!((button.kind, button.reply_id.as_str()), ("button", "yes"));
    let quick =
        meta(json!({ "type": "button", "button": { "payload": "book", "text": "Book now" } }));
    assert_eq!(
        (quick.kind, quick.reply_id.as_str(), quick.text.as_str()),
        ("button", "book", "Book now")
    );
    let at = meta(
        json!({ "type": "location", "location": { "latitude": 18.52, "longitude": 73.85, "name": "Office" } }),
    );
    assert_eq!(
        (at.kind, at.text.as_str()),
        ("location", "Office (18.52, 73.85)")
    );
    let photo = meta(
        json!({ "type": "image", "image": { "id": "m1", "mime_type": "image/jpeg", "caption": "Menu" } }),
    );
    assert_eq!(
        (photo.kind, photo.media_type.as_str(), photo.text.as_str()),
        ("media", "image/jpeg", "Menu")
    );
    assert_eq!(meta(json!({ "type": "reaction" })).kind, "other");
    let status = json!({ "entry": [{ "changes": [{ "value": { "statuses": [{ "id": "wamid.1", "status": "read" }] } }] }] });
    assert!(read(&conn("wapi", json!({}), json!({})), &status).is_empty());
}

#[test]
fn reads_the_other_providers_messages() {
    let wati = |extra: Value| {
        let mut v = json!({ "eventType": "message", "waId": "919876543210", "senderName": "Asha", "id": "w1",
            "timestamp": "1760000000", "type": "text", "text": "Hi", "owner": false });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let m = one("wati", json!({}), wati(json!({})));
    assert_eq!(
        (m.kind, m.text.as_str(), m.number.as_str()),
        ("text", "Hi", "")
    );
    let m = one(
        "wati",
        json!({}),
        wati(json!({ "type": "interactive", "listReply": { "id": "3", "title": "Delhi" } })),
    );
    assert_eq!((m.kind, m.reply_id.as_str()), ("list", "3"));
    let m = one(
        "wati",
        json!({}),
        wati(json!({ "type": "image", "text": null, "data": "https://w.example/a.jpg" })),
    );
    assert_eq!(
        (m.kind, m.media_url.as_str()),
        ("media", "https://w.example/a.jpg")
    );
    assert!(
        read(
            &conn("wati", json!({}), json!({})),
            &wati(json!({ "owner": true }))
        )
        .is_empty(),
        "what the organization sent itself"
    );

    let gupshup = |payload: Value| json!({ "app": "Acme", "timestamp": 1_760_000_000_123_i64, "type": "message", "payload": payload });
    let source = json!({ "source_number": "919800000000" });
    let m = one(
        "gupshup",
        source.clone(),
        gupshup(
            json!({ "id": "g1", "type": "text", "payload": { "text": "Hi" }, "sender": { "phone": "919876543210", "name": "Asha" } }),
        ),
    );
    assert_eq!(
        (m.number.as_str(), m.at, m.kind),
        ("+919800000000", Some(1_760_000_000), "text")
    );
    let m = one(
        "gupshup",
        source.clone(),
        gupshup(
            json!({ "source": "919876543210", "type": "button_reply", "payload": { "title": "Yes", "postbackText": "yes" } }),
        ),
    );
    assert_eq!((m.kind, m.reply_id.as_str()), ("button", "yes"));
    let m = one(
        "gupshup",
        source.clone(),
        gupshup(
            json!({ "source": "919876543210", "type": "file", "payload": { "url": "https://g.example/a.pdf", "contentType": "application/pdf" } }),
        ),
    );
    assert_eq!(
        (m.kind, m.media_type.as_str()),
        ("media", "application/pdf")
    );
    let quiet = json!({ "type": "message-event", "payload": { "type": "delivered" } });
    assert!(read(&conn("gupshup", source, json!({})), &quiet).is_empty());

    let interakt = |message: Value| {
        json!({ "type": "message_received", "data": {
            "customer": { "channel_phone_number": "919876543210", "traits": { "name": "Asha" } }, "message": message } })
    };
    let m = one(
        "interakt",
        json!({}),
        interakt(json!({ "id": "i1", "message": "Hi", "message_content_type": "Text" })),
    );
    assert_eq!((m.kind, m.name.as_str()), ("text", "Asha"));
    let tapped = json!({ "type": "button_reply", "button_reply": { "id": "yes", "title": "Yes" } });
    let m = one(
        "interakt",
        json!({}),
        interakt(
            json!({ "id": "i2", "message": tapped.to_string(), "message_content_type": "InteractiveButtonReply" }),
        ),
    );
    assert_eq!(
        (m.kind, m.reply_id.as_str(), m.text.as_str()),
        ("button", "yes", "Yes")
    );

    let m = one(
        "aisensy",
        json!({}),
        json!({ "topic": "message.sender.user", "data": { "message": { "phone_number": "919876543210", "userName": "Asha",
            "messageId": "a1", "message_type": "TEXT", "message_content": { "text": "Hi" } } } }),
    );
    assert_eq!(
        (m.kind, m.text.as_str(), m.id.as_str()),
        ("text", "Hi", "a1")
    );
    assert!(
        read(
            &conn("aisensy", json!({}), json!({})),
            &json!({ "topic": "contact.created" })
        )
        .is_empty()
    );
}

pub async fn harness(ctx: crate::http::Ctx) -> Harness {
    harness_with(ctx).await.0
}

/// The portal and its parts, for tests that run a schedule themselves.
pub async fn harness_with(ctx: crate::http::Ctx) -> (Harness, Arc<Integrations>) {
    use base64::Engine;
    let vault =
        Vault::from_base64(&base64::engine::general_purpose::STANDARD.encode([3_u8; 32])).unwrap();
    let ext = Arc::new(Integrations {
        vault,
        ctx,
        asking: Arc::new(tokio::sync::Semaphore::new(2)),
        pushing: Arc::new(tokio::sync::Semaphore::new(1)),
        transit: portal_engine::seal::Sealer::from_base64(portal_engine::seal::DEV_KEY, "").ok(),
        origin: "https://integrations.example".into(),
    });
    let h = Harness::with_ext(crate::DEFINITION, false, true, Some(ext.clone())).await;
    (h, ext)
}

pub async fn sent(h: &Harness, kind: &str) -> Vec<Value> {
    let rows: Vec<Document> = h
        .records
        .db
        .collection::<Document>(OUTBOX)
        .find(doc! { "routingKey": kind })
        .sort(doc! { "createdAt": 1 })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    rows.iter()
        .map(|r| serde_json::from_str(r.get_str("body").unwrap()).unwrap())
        .collect()
}

/// Adds a Meta connection that passed its test.
pub async fn connect(h: &Harness, name: &str) -> String {
    let (s, c) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": "meta-whatsapp", "name": name, "values": {
                "access_token": "tok", "phone_number_id": "77", "app_secret": "shh" } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_owned();
    let (s, t) = h
        .post(&format!("/api/o/demo/connections/{id}/test"), json!({}))
        .await;
    assert_eq!((s, &t["ok"]), (StatusCode::OK, &json!(true)), "{t}");
    id
}

/// A post from outside: no session and no portal header.
pub async fn outside(
    h: &Harness,
    method: Method,
    path: &str,
    body: &str,
    signature: Option<&str>,
) -> (StatusCode, String) {
    use tower::ServiceExt;
    let mut req = axum::http::Request::builder().method(method).uri(path);
    if let Some(s) = signature {
        req = req.header("x-hub-signature-256", s);
    }
    let res = h
        .app
        .clone()
        .oneshot(req.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

pub fn sign(body: &str) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(b"shh").unwrap();
    mac.update(body.as_bytes());
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

const NUMBER: &str = "/v27.0/77";

pub fn number_reply() -> (&'static str, crate::mock_tests::Reply) {
    (
        NUMBER,
        ok(
            json!({ "verified_name": "Acme", "display_phone_number": "+91 98000 00000", "quality_rating": "GREEN" }),
        ),
    )
}

#[tokio::test]
async fn a_message_reaches_the_portals_once() {
    let (ctx, _) = mock(vec![number_reply()]).await;
    let h = harness(ctx).await;
    let id = connect(&h, "Main").await;
    let numbers = sent(&h, "integrations.numbers.updated").await;
    assert_eq!(
        numbers[0]["data"]["values"],
        json!({ "channel": "whatsapp", "number": "+919800000000", "label": "Main", "connection": id,
            "provider": "WhatsApp Cloud API (Meta)", "active": true })
    );
    assert_eq!(sent(&h, "integrations.numbers.created").await.len(), 1);

    let ask = format!("/api/o/demo/connections/{id}/inbound");
    let (s, a) = h.post(&ask, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!((&a["signed"], &a["lastAt"]), (&json!(true), &Value::Null));
    let token = a["verifyToken"].as_str().unwrap().to_owned();
    let path = format!("/api/inbound/{id}/{token}");
    assert!(a["url"].as_str().unwrap().ends_with(&path));
    let (_, again) = h.post(&ask, json!({})).await;
    assert_eq!(again["url"], a["url"], "the address stays");

    // Meta checks the address.
    let hub = format!("{path}?hub.mode=subscribe&hub.challenge=42&hub.verify_token=");
    let (s, body) = outside(&h, Method::GET, &format!("{hub}{token}"), "", None).await;
    assert_eq!((s, body.as_str()), (StatusCode::OK, "42"));
    let (s, _) = outside(&h, Method::GET, &format!("{hub}nope"), "", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = outside(&h, Method::GET, &path, "", None).await;
    assert_eq!(s, StatusCode::OK);

    let post = from_meta(
        json!({ "from": "919876543210", "id": "wamid.9", "timestamp": "1760000000", "type": "text", "text": { "body": "Hi" } }),
    )
    .to_string();
    for (path, signature, status) in [
        (
            format!("/api/inbound/{id}/wrong"),
            Some(sign(&post)),
            StatusCode::NOT_FOUND,
        ),
        (path.clone(), None, StatusCode::FORBIDDEN),
        (path.clone(), Some(sign("other")), StatusCode::FORBIDDEN),
        (path.clone(), Some(sign(&post)), StatusCode::OK),
        (path.clone(), Some(sign(&post)), StatusCode::OK),
    ] {
        let (s, body) = outside(&h, Method::POST, &path, &post, signature.as_deref()).await;
        assert_eq!(s, status, "{path} {body}");
    }
    let (s, _) = outside(&h, Method::POST, &path, "{", Some(&sign("{"))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let got = sent(&h, "integrations.inbound-messages.created").await;
    assert_eq!(got.len(), 1, "posted twice, told once");
    assert_eq!(got[0]["orgId"], json!("demo"));
    assert_eq!(got[0]["data"]["title"], json!("Asha"));
    assert_eq!(
        got[0]["data"]["values"],
        json!({ "channel": "whatsapp", "connection": id, "number": "+919800000000", "from": "+919876543210",
            "name": "Asha", "messageId": "wamid.9", "kind": "text", "text": "Hi", "replyId": null, "mediaUrl": null,
            "mediaType": null, "at": "2025-10-09T08:53:20Z" })
    );
    let (_, a) = h.post(&ask, json!({})).await;
    assert!(a["lastAt"].is_string());

    // Switched off it takes nothing in, and says so to the portals.
    let (s, _) = h
        .put(
            &format!("/api/o/demo/connections/{id}/active"),
            json!({ "active": false }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let off = post.replace("wamid.9", "wamid.10");
    let (s, _) = outside(&h, Method::POST, &path, &off, Some(&sign(&off))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        sent(&h, "integrations.inbound-messages.created")
            .await
            .len(),
        1
    );
    let last = sent(&h, "integrations.numbers.updated").await;
    assert_eq!(
        last.last().unwrap()["data"]["values"]["active"],
        json!(false)
    );

    // A new address ends the old one.
    let (_, fresh) = h.post(&ask, json!({ "renew": true })).await;
    assert_ne!(fresh["url"], a["url"]);
    let (s, _) = outside(&h, Method::POST, &path, &post, Some(&sign(&post))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // The Agents portal asks for every number when it starts; others do not get them.
    let mut before = last.len();
    for (portal, more) in [("hr", 0), ("agents", 1), ("ai", 1)] {
        let ev = Envelope::new(
            "platform.snapshot.requested",
            portal,
            "",
            "",
            0,
            json!({ "portal": portal }),
        );
        h.send(ev).await;
        let now = sent(&h, "integrations.numbers.updated").await.len();
        assert_eq!(now, before + more, "{portal}");
        before = now;
    }
    let (s, _) = h
        .call(
            Method::DELETE,
            &format!("/api/o/demo/connections/{id}"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(sent(&h, "integrations.numbers.deleted").await.len(), 1);
    h.drop().await;
}

/// Marketing and the AI portal keep copies: they hear their list again when they start.
#[tokio::test]
async fn a_portal_that_starts_hears_the_message_prices_again() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let values =
        json!({ "name": "India", "category": "marketing", "countryCode": "+91", "price": 0.8 });
    let path = "/api/o/demo/m/message-rates";
    let (s, _) = h.post(path, json!({ "values": values })).await;
    assert_eq!(s, StatusCode::CREATED);
    let kind = "integrations.message-rates.updated";
    for (portal, more) in [("hr", 0), ("communications", 0), ("marketing", 1)] {
        let before = sent(&h, kind).await.len();
        let ask = json!({ "portal": portal });
        h.send(Envelope::new(
            "platform.snapshot.requested",
            portal,
            "",
            "",
            0,
            ask,
        ))
        .await;
        let now = sent(&h, kind).await;
        assert_eq!(now.len(), before + more, "{portal}");
        if let Some(last) = now.last().filter(|_| more == 1) {
            assert_eq!(last["data"]["values"]["price"], 0.8);
        }
    }
    h.drop().await;
}

#[tokio::test]
async fn only_whatsapp_connections_receive() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let (_, c) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": "serper", "name": "Search", "values": { "api_key": "k" } }),
        )
        .await;
    let (s, e) = h
        .post(
            &format!(
                "/api/o/demo/connections/{}/inbound",
                c["id"].as_str().unwrap()
            ),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    assert!(sent(&h, "integrations.numbers.created").await.is_empty());
    h.drop().await;
}

fn choice(id: &str, title: &str, description: &str) -> Choice {
    Choice {
        id: id.into(),
        title: title.into(),
        description: description.into(),
    }
}

fn rich(buttons: Vec<Choice>, rows: Vec<Choice>, media: Option<&str>) -> Outbound {
    Outbound::Rich {
        to: "+919876543210".into(),
        body: "Pick one".into(),
        buttons,
        list_button: "Cities".into(),
        rows,
        media_url: media.map(str::to_owned),
    }
}

#[tokio::test]
async fn meta_gets_buttons_lists_and_files() {
    let reply = || {
        (
            "/v27.0/77/messages",
            ok(json!({ "messages": [{ "id": "wamid.1" }] })),
        )
    };
    let (ctx, seen) = mock(vec![reply()]).await;
    let mut c = conn(
        "meta-whatsapp",
        json!({ "phone_number_id": "77" }),
        json!({ "access_token": "tok" }),
    );
    let long = "A very long button title indeed";
    let all = [
        rich(
            vec![choice("yes", "Yes", ""), choice("no", long, "")],
            vec![],
            Some("https://a.example/menu.jpg?x=1"),
        ),
        rich(vec![], vec![choice("1", "Pune", "Maharashtra")], None),
        rich(vec![], vec![], Some("https://a.example/price list.pdf")),
        rich(vec![], vec![], Some("https://a.example/hi.mp3")),
    ];
    for out in &all {
        let s = adapters::send(&ctx, &mut c, out).await.unwrap();
        assert_eq!(s.reference, "wamid.1");
    }
    let body: Vec<Value> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|s| serde_json::from_str(&s.body).unwrap())
        .collect();
    let i = &body[0]["interactive"];
    assert_eq!(i["type"], "button");
    assert_eq!(
        i["header"],
        json!({ "type": "image", "image": { "link": "https://a.example/menu.jpg?x=1" } })
    );
    assert_eq!(
        i["action"]["buttons"][0]["reply"],
        json!({ "id": "yes", "title": "Yes" })
    );
    let cut = i["action"]["buttons"][1]["reply"]["title"]
        .as_str()
        .unwrap();
    assert!(cut.chars().count() <= 20 && cut.ends_with('…'));
    assert_eq!(
        body[1]["interactive"]["action"],
        json!({ "button": "Cities", "sections": [{ "title": "Cities",
            "rows": [{ "id": "1", "title": "Pune", "description": "Maharashtra" }] }] })
    );
    assert_eq!(
        body[2]["document"],
        json!({ "link": "https://a.example/price list.pdf", "caption": "Pick one", "filename": "price list.pdf" })
    );
    assert_eq!(
        body[3]["audio"],
        json!({ "link": "https://a.example/hi.mp3" })
    );
}

#[tokio::test]
async fn gupshup_gets_them_its_way_and_wati_as_numbered_lines() {
    let (ctx, seen) = mock(vec![
        ("/wa/api/v1/msg", ok(json!({ "messageId": "g1" }))),
        (
            "/api/ext/v3/conversations/messages/text",
            ok(json!({ "id": "w1" })),
        ),
    ])
    .await;
    let mut g = conn(
        "gupshup",
        json!({ "source_number": "919800000000", "app_name": "Acme" }),
        json!({ "api_key": "k" }),
    );
    for out in [
        rich(vec![choice("yes", "Yes", "")], vec![], None),
        rich(vec![], vec![choice("1", "Pune", "")], None),
        rich(vec![], vec![], Some("https://a.example/a.png")),
        rich(vec![], vec![], Some("https://a.example/a.pdf")),
        rich(vec![], vec![], Some("https://a.example/a.mp4")),
    ] {
        adapters::send(&ctx, &mut g, &out).await.unwrap();
    }
    let kinds: Vec<Value> = seen
        .lock()
        .unwrap()
        .drain(..)
        .map(|s| {
            let form: std::collections::HashMap<String, String> =
                url::form_urlencoded::parse(s.body.as_bytes())
                    .into_owned()
                    .collect();
            serde_json::from_str(&form["message"]).unwrap()
        })
        .collect();
    assert_eq!(kinds[0]["options"][0]["postbackText"], "yes");
    assert_eq!(kinds[1]["items"][0]["options"][0]["title"], "Pune");
    let types: Vec<&str> = kinds.iter().map(|k| k["type"].as_str().unwrap()).collect();
    assert_eq!(types, ["quick_reply", "list", "image", "file", "video"]);

    let mut w = conn(
        "wati",
        json!({ "api_host": "https://wati.example" }),
        json!({ "api_token": "t" }),
    );
    let out = rich(
        vec![choice("yes", "Yes", ""), choice("no", "No", "not today")],
        vec![],
        Some("https://a.example/a.png"),
    );
    adapters::send(&ctx, &mut w, &out).await.unwrap();
    let body: Value = serde_json::from_str(&seen.lock().unwrap()[0].body).unwrap();
    assert_eq!(
        body["text"],
        json!("Pick one\nhttps://a.example/a.png\n1. Yes\n2. No - not today")
    );
}

#[test]
fn plans_messages_with_choices() {
    let plan = |v: Value| {
        let mut values =
            json!({ "channel": "whatsapp", "recipient": "+919876543210", "body": "Pick one" });
        values
            .as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        dispatch::plan("agents", "messages", values.as_object().unwrap()).map(|p| p.outbound)
    };
    let yes = json!({ "id": "yes", "title": " Yes " });
    assert_eq!(
        plan(json!({ "buttons": [yes, { "id": "x", "title": "" }] })).unwrap(),
        Outbound::Rich {
            to: "+919876543210".into(),
            body: "Pick one".into(),
            buttons: vec![choice("yes", "Yes", "")],
            list_button: "Choose".into(),
            rows: vec![],
            media_url: None,
        }
    );
    assert!(
        matches!(plan(json!({ "list": { "button": "Cities", "rows": [yes] } })), Ok(Outbound::Rich { rows, list_button, .. }) if rows.len() == 1 && list_button == "Cities")
    );
    assert!(matches!(plan(json!({})), Ok(Outbound::Message { .. })));
    assert!(
        matches!(plan(json!({ "template": "hello", "buttons": [yes] })), Ok(Outbound::Message { template: Some(t), .. }) if t == "hello")
    );
    let why = |v: Value| plan(v).unwrap_err();
    assert!(why(json!({ "buttons": [yes, yes, yes, yes] })).contains("at most 3"));
    assert!(why(json!({ "list": { "rows": vec![yes.clone(); 11] } })).contains("at most 10"));
    assert!(why(json!({ "body": "", "buttons": [yes] })).contains("Write the text"));
}

#[tokio::test]
async fn an_answer_goes_out_from_the_number_it_was_written_to() {
    let (ctx, seen) = mock(vec![
        number_reply(),
        (
            "/v27.0/77/messages",
            ok(json!({ "messages": [{ "id": "wamid.1" }] })),
        ),
    ])
    .await;
    let h = harness(ctx).await;
    connect(&h, "Main").await;
    let second = connect(&h, "Second").await;
    let request = |id: &str, connection: &str| {
        Envelope::new(
            "agents.messages.created",
            "agents",
            "demo",
            "agents@events",
            1,
            json!({ "id": id, "title": "Reply", "changed": [], "source": null, "values": { "status": "queued",
                "channel": "whatsapp", "recipient": "+919876543210", "body": "Hello", "connection": connection } }),
        )
    };
    h.send(request("m1", &second)).await;
    h.send(request("m2", "gone")).await;
    h.send(request("m3", "")).await;
    let delivery = async |id: &str| {
        h.records
            .find_by_source("demo", "deliveries", &format!("agents.messages:{id}"))
            .await
            .unwrap()
            .unwrap()
            .values
    };
    let d = delivery("m1").await;
    assert_eq!(
        (&d["status"], &d["connection"], &d["requestedBy"]),
        (&json!("sent"), &json!("Second"), &json!("Agents"))
    );
    let d = delivery("m2").await;
    assert_eq!(d["status"], json!("failed"));
    assert!(
        d["error"]
            .as_str()
            .unwrap()
            .contains("no longer in Integrations")
    );
    assert_eq!(delivery("m3").await["connection"], json!("Main"));
    assert_eq!(
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path.ends_with("/messages"))
            .count(),
        2
    );
    h.drop().await;
}
