//! WhatsApp templates: each provider's list, what the portals hear of it, and messages that use one.

use crate::adapters::{self, Options, Outbound};
use crate::inbound_tests::{harness_with, number_reply, outside, sent, sign};
use crate::mock_tests::{Reply, answer, conn, mock, mock_live, ok};
use crate::templates::{self, fetch};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};

const LIST: &str = "/v27.0/900/message_templates";
const MESSAGES: &str = "/v27.0/77/messages";

/// (provider, settings, secrets, path, answer, header with the key, its value)
type Case = (
    &'static str,
    Value,
    Value,
    &'static str,
    Value,
    &'static str,
    &'static str,
);

#[tokio::test]
async fn reads_each_providers_list() {
    let one = |name: &str| json!({ "id": "t1", "name": name, "language": "en", "status": "APPROVED", "category": "UTILITY", "body": "Hi {{1}}" });
    let gupshup = json!({ "id": "t1", "elementName": "a", "languageCode": "en", "status": "APPROVED", "data": "Hi {{1}}" });
    let cases: Vec<Case> = vec![
        (
            "wati",
            json!({ "api_host": "https://live.wati.example" }),
            json!({ "api_token": "k" }),
            "/api/ext/v3/messageTemplates",
            json!({ "message_templates": [one("a")] }),
            "authorization",
            "Bearer k",
        ),
        (
            "gupshup",
            json!({ "app_id": "app1" }),
            json!({ "api_key": "k" }),
            "/wa/app/app1/template",
            json!({ "status": "success", "templates": [gupshup] }),
            "apikey",
            "k",
        ),
        (
            "interakt",
            json!({}),
            json!({ "api_key": "k" }),
            "/v1/public/track/organization/templates",
            json!({ "results": { "templates": [one("a")] } }),
            "authorization",
            "Basic k",
        ),
        (
            "aisensy",
            json!({ "project_id": "p1" }),
            json!({ "api_key": "x", "project_key": "k" }),
            "/project-apis/v1/project/p1/wa_template/",
            json!({ "template": [one("a")] }),
            "x-aisensy-project-api-pwd",
            "k",
        ),
        (
            "wapi",
            json!({ "business_account_id": "900" }),
            json!({ "access_token": "k" }),
            LIST,
            json!({ "data": [one("a")] }),
            "authorization",
            "Bearer k",
        ),
    ];
    for (provider, config, secrets, path, reply, header, key) in cases {
        let (ctx, seen) = mock(vec![(path, ok(reply))]).await;
        let c = conn(provider, config, secrets);
        let list = fetch(&ctx, &c).await.unwrap();
        assert_eq!(list.len(), 1, "{provider}");
        let t = &list[0];
        assert_eq!(
            (&t["name"], &t["status"], &t["variables"]),
            (&json!("a"), &json!("approved"), &json!(1)),
            "{provider}"
        );
        assert_eq!(seen.lock().unwrap()[0].header(header), key, "{provider}");
    }
    // A provider that always sends the same full page does not keep us busy.
    let full: Vec<Value> = (0..100).map(|i| one(&format!("t{i}"))).collect();
    let (ctx, seen) = mock(vec![(
        "/api/ext/v3/messageTemplates",
        ok(json!({ "data": full })),
    )])
    .await;
    let c = conn(
        "wati",
        json!({ "api_host": "https://live.wati.example" }),
        json!({ "api_token": "k" }),
    );
    assert_eq!(fetch(&ctx, &c).await.unwrap().len(), 100);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

fn template(name: &str, language: &str, status: &str, components: Value) -> Value {
    json!({ "id": format!("{name}-{language}"), "name": name, "language": language, "category": "MARKETING",
        "status": status, "components": components })
}

fn offer(body: &str) -> Value {
    let parts = json!([{ "type": "HEADER", "format": "IMAGE" }, { "type": "BODY", "text": body }]);
    template("offer", "hi", "APPROVED", parts)
}

fn list(rows: &[Value]) -> Reply {
    ok(json!({ "data": rows, "paging": { "cursors": { "after": "x" } } }))
}

async fn connect(h: &Harness) -> String {
    let (s, c) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": "meta-whatsapp", "name": "Main", "values": {
                "access_token": "tok", "phone_number_id": "77", "app_secret": "shh", "business_account_id": "900" } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_owned();
    h.post(&format!("/api/o/demo/connections/{id}/test"), json!({}))
        .await;
    id
}

#[tokio::test]
async fn portals_hear_what_changed() {
    let code = template(
        "code",
        "en",
        "APPROVED",
        json!([{ "type": "BODY", "text": "{{1}} is your code" }]),
    );
    let first = list(&[offer("Hi {{1}}"), code]);
    let (ctx, _, replies) = mock_live(vec![number_reply(), (LIST, first)]).await;
    let (h, ext) = harness_with(ctx).await;
    let id = connect(&h).await;
    let sync = format!("/api/o/demo/connections/{id}/templates/sync");
    let (s, v) = h.post(&sync, json!({})).await;
    assert_eq!((s, &v["count"]), (StatusCode::OK, &json!(2)), "{v}");
    let made = sent(&h, "integrations.templates.created").await;
    assert_eq!(made.len(), 2);
    let t = made
        .iter()
        .map(|e| &e["data"]["values"])
        .find(|v| v["name"] == "offer")
        .unwrap();
    for (k, v) in [
        ("language", json!("hi")),
        ("category", json!("marketing")),
        ("status", json!("approved")),
        ("header", json!("image")),
        ("body", json!("Hi {{1}}")),
        ("connection", json!(id)),
        ("connectionName", json!("Main")),
        ("templateId", json!("offer-hi")),
    ] {
        assert_eq!(t[k], v, "{k}");
    }
    // The same list again is no news.
    h.post(&sync, json!({})).await;
    assert!(sent(&h, "integrations.templates.updated").await.is_empty());
    // One changed, one gone; the schedule sees it when the list is due.
    answer(&replies, LIST, list(&[offer("Hello {{1}}")]));
    templates::due(&h.records, &id).await;
    templates::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(sent(&h, "integrations.templates.updated").await.len(), 1);
    assert_eq!(sent(&h, "integrations.templates.deleted").await.len(), 1);
    let (_, all) = h.get("/api/o/demo/connections").await;
    let kept = &all["connections"][0]["templates"];
    assert_eq!(
        (&kept["count"], &kept["error"], kept["at"].is_i64()),
        (&json!(1), &json!(""), true),
        "{kept}"
    );

    // Meta says it paused one: known at once.
    let (_, a) = h
        .post(&format!("/api/o/demo/connections/{id}/inbound"), json!({}))
        .await;
    let url = a["url"].as_str().unwrap();
    let news = json!({ "entry": [{ "changes": [{ "field": "message_template_status_update", "value": {
        "event": "PAUSED", "message_template_name": "offer", "message_template_language": "hi", "reason": "Low quality" } }] }] })
    .to_string();
    let path = &url[url.find("/api/").unwrap()..];
    let (s, _) = outside(&h, Method::POST, path, &news, Some(&sign(&news))).await;
    assert_eq!(s, StatusCode::OK);
    let told = sent(&h, "integrations.templates.updated").await;
    let last = &told.last().unwrap()["data"]["values"];
    assert_eq!(
        (&last["status"], &last["reason"]),
        (&json!("paused"), &json!("Low quality"))
    );
    let (_, log) = h.get("/api/o/demo/webhooks").await;
    assert_eq!(log["webhooks"][0]["kind"], "templates");

    // A portal that starts hears all of them; one that keeps none does not.
    for (portal, more) in [("hr", 0), ("communications", 1), ("ai", 1), ("crm", 1)] {
        let before = sent(&h, "integrations.templates.updated").await.len();
        let ev = Envelope::new(
            "platform.snapshot.requested",
            portal,
            "",
            "",
            0,
            json!({ "portal": portal }),
        );
        h.send(ev).await;
        let now = sent(&h, "integrations.templates.updated").await.len();
        assert_eq!(now, before + more, "{portal}");
    }

    // Meta's refusal is shown and the list stays.
    let refused = (
        403,
        json!({ "error": { "message": "No permission" } }),
        vec![],
    );
    answer(&replies, LIST, refused);
    let (s, e) = h.post(&sync, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e.to_string().contains("No permission"), "{e}");
    let (_, need) = h.get("/api/o/demo/attention").await;
    assert_eq!(need["items"][0]["reason"], "templates", "{need}");
    // Removed with its connection.
    let path = format!("/api/o/demo/connections/{id}");
    h.call(Method::DELETE, &path, None, None).await;
    assert_eq!(sent(&h, "integrations.templates.deleted").await.len(), 2);
    h.drop().await;
}

fn event(id: &str, more: Value) -> Envelope {
    let mut values = json!({ "status": "queued", "channel": "whatsapp", "recipient": "+919876543210", "body": "", "template": "offer" });
    values
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    Envelope::new(
        "communications.messages.created",
        "communications",
        "demo",
        "asha@example.com",
        0,
        json!({ "id": id, "title": "Hello", "changed": [], "source": null, "values": values }),
    )
}

#[tokio::test]
async fn messages_use_what_is_known_of_a_template() {
    let code = json!({ "id": "9", "name": "code", "language": "en", "category": "AUTHENTICATION", "status": "APPROVED",
        "components": [{ "type": "BODY", "text": "{{1}} is your code" }] });
    let named = template(
        "ship",
        "en",
        "APPROVED",
        json!([{ "type": "BODY", "text": "Hi {{name}}, order {{order}}" }]),
    );
    let waiting = template(
        "new",
        "en",
        "PENDING",
        json!([{ "type": "BODY", "text": "Hi" }]),
    );
    let (ctx, seen, _) = mock_live(vec![
        number_reply(),
        (LIST, list(&[offer("Hi {{1}}"), code, named, waiting])),
        (MESSAGES, ok(json!({ "messages": [{ "id": "wamid.1" }] }))),
    ])
    .await;
    let (h, _) = harness_with(ctx).await;
    let id = connect(&h).await;
    h.post(
        &format!("/api/o/demo/connections/{id}/templates/sync"),
        json!({}),
    )
    .await;
    // What each is billed as: of the template, else what the portal says, else not known.
    let more_kind = |n: &str| match n {
        "m1" => Some(json!("marketing")),
        "m3" => Some(json!("authentication")),
        "m4" => Some(Value::Null),
        "m5" => Some(json!("utility")),
        "m6" => Some(json!("service")),
        _ => None,
    };
    let send = async |n: &str, more: Value| -> Result<Value, String> {
        h.send(event(n, more)).await;
        let d = h
            .records
            .find_by_source(
                "demo",
                "deliveries",
                &format!("communications.messages:{n}"),
            )
            .await
            .unwrap()
            .unwrap();
        if d.values["status"] == json!("sent") {
            if let Some(kind) = more_kind(n) {
                assert_eq!(json!(d.values)["category"], kind, "{n}");
            }
            let seen = seen.lock().unwrap();
            let last = seen.iter().rfind(|s| s.path == MESSAGES).unwrap();
            Ok(last.json()["template"].clone())
        } else {
            Err(d.values["error"].as_str().unwrap().to_owned())
        }
    };
    let photo = "https://x.example/a.jpg";
    let t = send("m1", json!({ "variables": ["Asha"], "mediaUrl": photo }))
        .await
        .unwrap();
    assert_eq!(t["language"]["code"], "hi", "the language it has");
    assert_eq!(
        t["components"],
        json!([
            { "type": "header", "parameters": [{ "type": "image", "image": { "link": photo } }] },
            { "type": "body", "parameters": [{ "type": "text", "text": "Asha" }] }])
    );
    let values = "{\"order\":\"#7\",\"name\":\"Asha\"}";
    let t = send(
        "m2",
        json!({ "template": "ship", "variables": values, "mediaUrl": photo }),
    )
    .await
    .unwrap();
    assert_eq!(
        t["components"],
        json!([{ "type": "body", "parameters": [
            { "type": "text", "parameter_name": "name", "text": "Asha" },
            { "type": "text", "parameter_name": "order", "text": "#7" }] }])
    );
    let t = send("m3", json!({ "template": "code", "variables": ["482913"] }))
        .await
        .unwrap();
    assert_eq!(
        t["components"][1]["sub_type"], "url",
        "the code is on the button too"
    );
    // Not in the list: sent as it is.
    let t = send(
        "m4",
        json!({ "template": "brand_new", "templateLanguage": "fr", "variables": ["x"] }),
    )
    .await
    .unwrap();
    assert_eq!(
        (&t["name"], &t["language"]["code"]),
        (&json!("brand_new"), &json!("fr"))
    );
    let known = json!({ "template": "brand_new", "templateLanguage": "fr", "variables": ["x"], "category": "utility" });
    send("m5", known).await.unwrap();
    send("m6", json!({ "template": "", "body": "Hi" }))
        .await
        .unwrap();

    for (n, more, why) in [
        (
            "e1",
            json!({ "variables": ["Asha"] }),
            "starts with a file (image)",
        ),
        (
            "e2",
            json!({ "mediaUrl": photo }),
            "needs 1 value, the message has 0",
        ),
        (
            "e3",
            json!({ "variables": [" "], "mediaUrl": photo }),
            "Value 1 of the template",
        ),
        (
            "e4",
            json!({ "templateLanguage": "en", "variables": ["x"] }),
            "has no language \"en\", only hi",
        ),
        ("e5", json!({ "template": "new" }), "has not approved"),
        (
            "e6",
            json!({ "template": "ship", "variables": { "name": "Asha" } }),
            "needs a value for order",
        ),
    ] {
        let e = send(n, more).await.unwrap_err();
        assert!(e.contains(why), "{n}: {e}");
    }
    h.drop().await;
}

#[tokio::test]
async fn every_provider_gets_language_and_file() {
    let out = |named: bool| Outbound::Message {
        to: "+919876543210".into(),
        subject: String::new(),
        body: String::new(),
        template: Some("offer".into()),
        params: vec!["Asha".into()],
        options: Box::new(Options {
            language: "hi".into(),
            media_url: Some("https://x.example/price.pdf".into()),
            named: if named {
                vec![("name".into(), "Asha".into())]
            } else {
                vec![]
            },
            ..Options::default()
        }),
    };
    let (ctx, seen) = mock(vec![
        (
            "/campaign/t1/api/v2",
            ok(json!({ "success": "true", "submitted_message_id": "a1" })),
        ),
        (
            "/api/ext/v3/messageTemplates/send",
            ok(json!({ "recipients": [{ "local_message_id": "l1" }], "broadcast_id": "b" })),
        ),
        ("/wa/api/v1/template/msg", ok(json!({ "messageId": "g1" }))),
        (
            "/v1/public/message/",
            ok(json!({ "result": true, "id": "i1" })),
        ),
    ])
    .await;
    let send = async |provider: &str, config: Value, secrets: Value, named: bool| {
        let mut c = conn(provider, config, secrets);
        let s = adapters::send(&ctx, &mut c, &out(named)).await.unwrap();
        let body = seen.lock().unwrap().last().unwrap().clone();
        (s.reference, body)
    };
    let key = || json!({ "api_key": "k", "api_token": "t" });
    let (id, b) = send("aisensy", json!({ "campaign_name": "c" }), key(), false).await;
    assert_eq!(id, "a1");
    assert_eq!(b.json()["media"]["filename"], "price.pdf");
    let (id, b) = send(
        "wati",
        json!({ "api_host": "https://w.example" }),
        key(),
        true,
    )
    .await;
    assert_eq!(id, "l1");
    assert_eq!(
        b.json()["recipients"][0]["custom_params"],
        json!([{ "name": "name", "value": "Asha" }])
    );
    let acme = json!({ "source_number": "919800000000", "app_name": "Acme" });
    let (id, b) = send("gupshup", acme, key(), false).await;
    let form: std::collections::HashMap<String, String> =
        url::form_urlencoded::parse(b.body.as_bytes())
            .into_owned()
            .collect();
    let file: Value = serde_json::from_str(&form["message"]).unwrap();
    assert_eq!(id, "g1");
    assert_eq!(
        file,
        json!({ "type": "document", "document": { "filename": "price.pdf", "link": "https://x.example/price.pdf" } })
    );
    let (id, b) = send("interakt", json!({}), key(), false).await;
    let t = &b.json()["template"];
    assert_eq!(
        (id.as_str(), &t["languageCode"], &t["fileName"]),
        ("i1", &json!("hi"), &json!("price.pdf"))
    );
}

#[tokio::test]
async fn a_connection_without_the_account_id_says_so() {
    let (ctx, _) = mock(vec![number_reply()]).await;
    let (h, ext) = harness_with(ctx).await;
    let id = crate::inbound_tests::connect(&h, "Main").await;
    let (s, e) = h
        .post(
            &format!("/api/o/demo/connections/{id}/templates/sync"),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        e.to_string().contains("WhatsApp Business account id"),
        "{e}"
    );
    templates::sweep(&ext, &h.records).await.unwrap();
    let d = crate::store::coll(&h.records.db)
        .find_one(doc! { "_id": &id })
        .await
        .unwrap()
        .unwrap();
    let next = d
        .get_document("templates")
        .unwrap()
        .get_datetime("nextAt")
        .unwrap();
    let now = mongodb::bson::DateTime::now().timestamp_millis();
    assert!(next.timestamp_millis() > now + 3_000_000);
    h.drop().await;
}
