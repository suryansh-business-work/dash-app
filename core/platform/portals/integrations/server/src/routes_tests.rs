//! The portal's own API: who may change a connection, what a slot sends through, test sends, uploads, the map for
//! browsers, requests for providers, and connections kept from older versions.

use crate::health_tests::{MEMBER, OWNER, STRANGER, by, company};
use crate::inbound_tests::{harness, outside, sent};
use crate::mock_tests::{Reply, mock, ok};
use crate::store;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};

pub const LIST: &str = "/api/o/demo/connections";

pub async fn add(h: &Harness, provider: &str, name: &str, values: Value) -> String {
    let body = json!({ "provider": provider, "name": name, "values": values });
    let (s, c) = h.post(LIST, body).await;
    assert_eq!(s, StatusCode::CREATED, "{provider}: {c}");
    c["id"].as_str().unwrap().to_owned()
}

pub async fn resend(h: &Harness, name: &str) -> String {
    let values = json!({ "api_key": "re_secret", "from_email": "a@x.example" });
    add(h, "resend", name, values).await
}

/// The names of the connections and which of them is the default.
pub async fn defaults(h: &Harness) -> Vec<(String, bool)> {
    let (_, v) = h.get(LIST).await;
    let all = v["connections"].as_array().unwrap();
    all.iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_owned(),
                c["isDefault"] == true,
            )
        })
        .collect()
}

pub fn of(names: &[(&str, bool)]) -> Vec<(String, bool)> {
    names.iter().map(|(n, d)| ((*n).to_owned(), *d)).collect()
}

async fn deliveries(h: &Harness) -> Vec<Value> {
    let rows: Vec<Document> = {
        use futures::TryStreamExt;
        let coll = h.records.coll("deliveries");
        let all = coll.find(doc! {}).sort(doc! { "createdAt": 1, "_id": 1 });
        let all = all.await.unwrap();
        all.try_collect().await.unwrap()
    };
    rows.iter()
        .map(|d| json!(d.get_document("values").unwrap()))
        .collect()
}

#[tokio::test]
async fn a_slot_always_has_one_default() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let a = resend(&h, "A").await;
    let b = resend(&h, "B").await;
    assert_eq!(defaults(&h).await, of(&[("A", true), ("B", false)]));
    let put =
        async |id: &str, what: &str, body: Value| h.put(&format!("{LIST}/{id}/{what}"), body).await;
    let (s, v) = put(&b, "default", json!({})).await;
    assert_eq!((s, &v["canManage"]), (StatusCode::OK, &json!(true)));
    assert_eq!(defaults(&h).await, of(&[("A", false), ("B", true)]));
    // Switched off it stays the default and sends nothing; another switched on does not take its place.
    let (_, v) = put(&b, "active", json!({ "active": false })).await;
    let of_b = &v["connections"][1];
    assert_eq!(
        (&of_b["isDefault"], &of_b["active"], &of_b["inUse"]),
        (&json!(true), &json!(false), &json!(false))
    );
    // Made the default by an edit.
    let values = json!({ "from_email": "b@x.example" });
    let edit = json!({ "name": "A", "version": 1, "isDefault": true, "values": values });
    let (s, c) = h.put(&format!("{LIST}/{a}"), edit).await;
    assert_eq!((s, &c["isDefault"]), (StatusCode::OK, &json!(true)), "{c}");
    assert_eq!(c["config"]["from_email"], "b@x.example");
    assert!(
        !c.to_string().contains("re_secret") && c["secretKeys"] == json!(["api_key"]),
        "the key was kept, and is not shown"
    );
    // Removed, the oldest that is switched on takes over.
    resend(&h, "C").await;
    let one = format!("{LIST}/{a}");
    let (s, _) = h.call(Method::DELETE, &one, None, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(defaults(&h).await, of(&[("B", false), ("C", true)]));
    for (method, path) in [
        (Method::PUT, format!("{one}/default")),
        (Method::PUT, format!("{one}/active")),
        (Method::DELETE, one.clone()),
        (Method::POST, format!("{one}/test")),
    ] {
        let body = Some(json!({ "active": true }));
        let (s, _) = h.call(method, &path, body, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    h.drop().await;
}

#[tokio::test]
async fn a_connection_is_checked_before_it_is_saved() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let body = |more: Value| {
        let values = json!({ "api_key": "k", "from_email": "a@x.example" });
        let mut b = json!({ "provider": "resend", "name": "Mail", "values": values });
        let o = b.as_object_mut().unwrap();
        o.extend(more.as_object().unwrap().clone());
        b
    };
    let (s, e) = h.post(LIST, body(json!({ "provider": "fax" }))).await;
    assert_eq!(
        (s, &e["error"]),
        (StatusCode::BAD_REQUEST, &json!("Unknown provider."))
    );
    let wrong = json!({ "name": " ", "portals": ["nope"], "values": {} });
    let (s, e) = h.post(LIST, body(wrong)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // Everything that is wrong at once.
    for field in ["name", "portals", "api_key", "from_email"] {
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    let off = json!({ "portals": ["crm"], "active": false });
    let (s, c) = h.post(LIST, body(off)).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        json!([c["active"], c["isDefault"], c["portals"]]),
        json!([false, false, ["crm"]]),
        "switched off, it is not what the slot sends through"
    );
    // Somebody else saved it first: their version comes back.
    let path = format!("{LIST}/{}", c["id"].as_str().unwrap());
    let theirs = body(json!({ "name": "Theirs", "version": 1 }));
    assert_eq!(h.put(&path, theirs).await.0, StatusCode::OK);
    let mine = body(json!({ "name": "Mine", "version": 1 }));
    let (s, e) = h.put(&path, mine).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(e.to_string().contains("Theirs"), "{e}");
    let wrong = json!({ "name": "", "version": 2, "values": { "from_email": "nobody" } });
    let (s, e) = h.put(&path, body(wrong)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["name"].is_string() && e["fields"]["from_email"].is_string());
    h.drop().await;
}

#[tokio::test]
async fn only_owners_and_admins_change_connections() {
    let (ctx, seen) = mock(vec![("/domains", ok(json!({ "data": [] })))]).await;
    let h = company(ctx).await;
    let list = "/api/o/acme/connections";
    let values = json!({ "api_key": "re_secret", "from_email": "a@x.example" });
    let body = json!({ "provider": "resend", "name": "Mail", "values": values });
    let (s, c) = by(&h, OWNER, Method::POST, list, Some(body.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_owned();
    let one = format!("{list}/{id}");
    let mut full = body;
    full["active"] = json!(true);
    full["fileId"] = json!("f");
    for (method, path) in [
        (Method::POST, list.to_owned()),
        (Method::PUT, one.clone()),
        (Method::DELETE, one.clone()),
        (Method::PUT, format!("{one}/default")),
        (Method::PUT, format!("{one}/active")),
        (Method::POST, format!("{one}/test")),
        (Method::POST, format!("{one}/send")),
        (Method::POST, format!("{one}/upload")),
        (Method::POST, format!("{one}/authorize")),
        (Method::POST, format!("{list}/export")),
        (Method::POST, format!("{list}/import")),
    ] {
        let body = || Some(full.clone());
        for who in [MEMBER, STRANGER] {
            let (s, e) = by(&h, who, method.clone(), &path, body()).await;
            let refused = matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND);
            assert!(refused, "{who} {method} {path}: {s} {e}");
        }
        let (s, _) = h.call(method.clone(), &path, body(), None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{method} {path}");
        // Another organization's owner, through their own organization.
        if path.contains(&id) {
            let path = path.replace("/acme/", "/other/");
            let (s, e) = by(&h, STRANGER, method, &path, body()).await;
            assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {e}");
        }
    }
    assert!(seen.lock().unwrap().is_empty(), "no provider was asked");
    // A member sees what is connected, not the keys.
    let (s, v) = by(&h, MEMBER, Method::GET, list, None).await;
    assert_eq!((s, &v["canManage"]), (StatusCode::OK, &json!(false)));
    assert!(v["connections"][0]["name"] == "Mail" && !v.to_string().contains("re_secret"));
    let theirs = "/api/o/other/connections";
    let (s, v) = by(&h, STRANGER, Method::GET, theirs, None).await;
    assert_eq!((s, &v["connections"]), (StatusCode::OK, &json!([])));
    h.drop().await;
}

#[tokio::test]
async fn every_test_is_in_the_test_log() {
    let no = json!({ "ok": false, "error": "invalid_auth" });
    let (ctx, _) = mock(vec![
        ("/domains", ok(json!({ "data": [{ "name": "x.example" }] }))),
        ("/api/auth.test", ok(no)),
    ])
    .await;
    let h = harness(ctx).await;
    let mail = resend(&h, "Mail").await;
    let chat = add(&h, "slack", "Chat", json!({ "bot_token": "xoxb" })).await;
    let test = async |id: &str| h.post(&format!("{LIST}/{id}/test"), json!({})).await.1;
    assert_eq!(test(&mail).await["ok"], true);
    let failed = test(&chat).await;
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(failed["connection"]["status"], "error");
    let log = async |query: &str| {
        let (s, v) = h.get(&format!("/api/o/demo/tests{query}")).await;
        assert_eq!(s, StatusCode::OK);
        let rows = v["tests"].as_array().unwrap().clone();
        let what = |t: &Value| json!([t["values"]["connection"], t["values"]["result"]]);
        rows.iter().map(what).collect::<Vec<_>>()
    };
    let (m, c) = (json!(["Mail", "passed"]), json!(["Chat", "failed"]));
    assert_eq!(log("").await, vec![c.clone(), m.clone()], "newest first");
    assert_eq!(log("?limit=1").await, vec![c]);
    assert_eq!(log(&format!("?connection={mail}")).await, vec![m]);
    h.drop().await;
}

/// The "Send a test" of each kind of connection, as its channel and person in the delivery log.
#[tokio::test]
async fn a_test_send_is_a_delivery_like_any_other() {
    let chat = ok(json!({ "ok": true, "channel": "C1", "ts": "1.2" }));
    let link = ok(json!({ "ok": true, "permalink": "https://acme.slack.example/1" }));
    let part = json!({ "type": "output_text", "text": "Hello!" });
    let said = ok(json!({ "model": "gpt-6", "status": "completed",
        "output": [{ "type": "message", "content": [part] }],
        "choices": [{ "message": { "content": "Hello!" }, "finish_reason": "stop" }],
        "usage": { "input_tokens": 3, "output_tokens": 2, "prompt_tokens": 3, "completion_tokens": 2 } }));
    let no: Reply = (401, json!({ "message": "Authenticate" }), vec![]);
    let wa = ok(json!({ "messages": [{ "id": "wamid.1" }] }));
    let (ctx, seen) = mock(vec![
        ("/emails", ok(json!({ "id": "em-1" }))),
        ("/api/chat.postMessage", chat),
        ("/api/chat.getPermalink", link),
        ("/v1/responses", said.clone()),
        ("/v1/chat/completions", said),
        ("/2010-04-01/Accounts/AC1/Calls.json", no),
        ("/v27.0/77/messages", wa),
    ])
    .await;
    let h = harness(ctx).await;
    let send = async |id: &str, body: Value| h.post(&format!("{LIST}/{id}/send"), body).await;

    let mail = resend(&h, "Mail").await;
    let hello = json!({ "to": "r@x.example", "subject": "Hi", "body": "Hello" });
    let (_, v) = send(&mail, hello).await;
    assert_eq!((&v["ok"], &v["reference"]), (&json!(true), &json!("em-1")));
    let slack = json!({ "bot_token": "xoxb", "default_channel": "#ops" });
    let slack = add(&h, "slack", "Chat", slack).await;
    // No channel: the connection's own.
    let (_, v) = send(&slack, json!({ "body": "Hello" })).await;
    assert_eq!(v["link"], "https://acme.slack.example/1", "{v}");
    let meta = json!({ "access_token": "t", "phone_number_id": "77" });
    let meta = add(&h, "meta-whatsapp", "Number", meta).await;
    let offer = json!({ "to": "+919876543210", "template": "offer", "language": "hi",
        "body": "Asha\n\n 20% \n", "mediaUrl": " " });
    let (_, v) = send(&meta, offer).await;
    assert_eq!(v["ok"], true, "{v}");
    let model = add(&h, "openai", "Model", json!({ "api_key": "sk-secret" })).await;
    let (_, v) = send(&model, json!({ "body": " Say hello " })).await;
    assert_eq!(
        json!([v["ok"], v["answer"]]),
        json!([true, "Hello!"]),
        "{v}"
    );
    let voice = json!({ "account_sid": "AC1", "auth_token": "t", "from": "+14155550100" });
    let voice = add(&h, "twilio-voice", "Phone", voice).await;
    let both = json!({ "to": "+919876543210", "agent": "+919876500000" });
    let (s, v) = send(&voice, both).await;
    assert_eq!((s, &v["ok"]), (StatusCode::OK, &json!(false)));
    assert!(v["message"].as_str().unwrap().contains("Authenticate"));

    let call_to = |p: &str| {
        let seen = seen.lock().unwrap();
        seen.iter().find(|s| s.path == p).unwrap().clone()
    };
    let chat = call_to("/api/chat.postMessage").body;
    assert!(chat.contains("channel=%23ops"), "{chat}");
    let template = call_to("/v27.0/77/messages").json()["template"].clone();
    assert_eq!(template["language"]["code"], "hi");
    let words = template["components"][0]["parameters"].as_array().unwrap();
    assert_eq!(
        words.len(),
        2,
        "each line fills one, not a blank: {words:?}"
    );

    let rows = deliveries(&h).await;
    let found: Vec<Value> = rows
        .iter()
        .map(|r| json!([r["channel"], r["recipient"], r["status"], r["requestedBy"]]))
        .collect();
    let expected = [
        ("email", "r@x.example", "sent"),
        ("whatsapp", "+919876543210", "sent"),
        ("ai", "OpenAI", "completed"),
        ("call", "+919876543210", "failed"),
    ];
    for (channel, who, status) in expected {
        let row = json!([channel, who, status, "Integrations"]);
        assert!(found.contains(&row), "{row}: {found:?}");
    }
    assert!(found.iter().any(|r| r[0] == "slack" && r[2] == "sent"));
    let ai = rows.iter().find(|r| r["channel"] == "ai").unwrap();
    assert_eq!(
        (&ai["summary"], &ai["answer"]),
        (&json!("Say hello"), &json!("Hello!"))
    );
    assert!(!json!(rows).to_string().contains("sk-secret"));

    // What is missing is said before anybody is asked.
    let asked = seen.lock().unwrap().len();
    let bunny = json!({ "storage_zone": "media", "password": "p" });
    let files = add(&h, "bunny-storage", "Files", bunny).await;
    let dns = add(&h, "cloudflare", "DNS", json!({ "api_token": "t" })).await;
    let to = |who: &str| json!({ "to": who });
    for (id, body, says) in [
        (
            &mail,
            json!({ "body": "Hello" }),
            "Enter who to send it to.",
        ),
        (&voice, to("+919876543210"), "Enter both phone numbers."),
        (&model, json!({ "body": "  " }), "Write a prompt to send."),
        (
            &files,
            to("x"),
            "Storage connections take a file: use Upload.",
        ),
        (
            &dns,
            to("x"),
            "This connection does not send anything: use Test.",
        ),
    ] {
        let (s, e) = send(id, body).await;
        assert_eq!((s, &e["error"]), (StatusCode::BAD_REQUEST, &json!(says)));
    }
    assert_eq!(seen.lock().unwrap().len(), asked);
    h.drop().await;
}

/// Test sends to a social network, a device and a code widget.
#[tokio::test]
async fn posts_notifications_and_codes_are_tried_too() {
    let no: Reply = (403, json!({ "detail": "Not permitted" }), vec![]);
    let sent = ok(json!({ "type": "success", "message": "req-1" }));
    let (ctx, _) = mock(vec![("/2/tweets", no), ("/api/v5/widget/sendOtp", sent)]).await;
    let h = harness(ctx).await;
    let send = async |id: &str, body: Value| h.post(&format!("{LIST}/{id}/send"), body).await;
    let code = json!({ "widget_id": "w", "authkey": "a" });
    let code = add(&h, "msg91-otp", "Codes", code).await;
    let (_, v) = send(&code, json!({ "to": "+919876543210" })).await;
    assert_eq!(
        json!([v["ok"], v["reference"]]),
        json!([true, "req-1"]),
        "{v}"
    );
    let x = json!({ "client_id": "c", "client_secret": "s" });
    let x = add(&h, "x", "Posts", x).await;
    let (_, v) = send(
        &x,
        json!({ "body": "We are open", "link": "https://x.example" }),
    )
    .await;
    assert_eq!(v["ok"], false, "nobody signed in yet: {v}");
    let push = json!({ "public_key": "p", "private_key": "k", "contact": "mailto:a@x.example" });
    let push = add(&h, "web-push", "Browsers", push).await;
    let token = "{\"endpoint\":\"https://push.example/abcdefghij\"}";
    let (_, v) = send(&push, json!({ "to": token, "title": "Hi" })).await;
    assert_eq!(v["ok"], false, "{v}");
    let rows = deliveries(&h).await;
    let channels: Vec<&str> = rows
        .iter()
        .map(|r| r["channel"].as_str().unwrap())
        .collect();
    assert_eq!(channels.len(), 3);
    for c in ["otp", "post", "push"] {
        assert!(channels.contains(&c), "{c}: {channels:?}");
    }
    let log = json!(rows).to_string();
    assert!(
        !log.contains("push.example/abcdefghij"),
        "a device is not shown: {log}"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_file_goes_to_the_storage_and_into_the_log() {
    let png: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
    let no: Reply = (401, json!({ "Message": "Unauthorized" }), vec![]);
    let (ctx, seen) = mock(vec![
        ("/media/menus/summer.png", (201, json!({}), vec![])),
        ("/media/summer.png", no),
    ])
    .await;
    let h = harness(ctx).await;
    let values =
        json!({ "storage_zone": "media", "password": "p", "public_url": "https://cdn.x.example" });
    let files = add(&h, "bunny-storage", "Files", values).await;
    let mail = resend(&h, "Mail").await;
    let (s, kept) = h.upload("/api/o/demo/files", "summer.png", png, None).await;
    assert!(s.is_success(), "{kept}");
    let file = kept["id"].as_str().unwrap().to_owned();
    let put = async |to: &str, body: Value| h.post(&format!("{LIST}/{to}/upload"), body).await;
    let (_, v) = put(&files, json!({ "fileId": file, "folder": "/menus/" })).await;
    assert_eq!(
        json!([v["ok"], v["url"]]),
        json!([true, "https://cdn.x.example/menus/summer.png"])
    );
    assert_eq!(seen.lock().unwrap()[0].method, "PUT");
    let (s, v) = put(&files, json!({ "fileId": file })).await;
    assert_eq!((s, &v["ok"]), (StatusCode::OK, &json!(false)), "{v}");
    let rows = deliveries(&h).await;
    assert_eq!(rows.len(), 2);
    let uploaded = rows.iter().find(|r| r["status"] == "uploaded").unwrap();
    assert_eq!(
        json!([uploaded["recipient"], uploaded["channel"]]),
        json!(["menus/summer.png", "upload"])
    );
    assert!(rows.iter().any(|r| r["status"] == "failed"));
    let (s, _) = put(&files, json!({ "fileId": "gone" })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, e) = put(&mail, json!({ "fileId": file })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("Only storage"));
    h.drop().await;
}

#[tokio::test]
async fn portals_get_the_map_in_use_without_its_server_key() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let map = async || h.get("/api/o/demo/maps").await.1["map"].clone();
    assert_eq!(map().await, Value::Null);
    let values = json!({ "browser_api_key": "AIza-browser", "server_api_key": "AIza-server", "map_id": "m1" });
    let id = add(&h, "google-maps", "Maps", values).await;
    assert_eq!(
        map().await,
        json!({ "kind": "google", "key": "AIza-browser", "mapId": "m1" })
    );
    let off = json!({ "active": false });
    h.put(&format!("{LIST}/{id}/active"), off).await;
    assert_eq!(map().await, Value::Null, "switched off");
    h.drop().await;
}

#[tokio::test]
async fn a_call_is_connected_only_by_its_own_link() {
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let url = crate::voice::answer_url(&crate::voice::Dial {
        from: "911140000000".into(),
        to: "+919876543210".into(),
        record: true,
        ..Default::default()
    })
    .unwrap();
    let path = url
        .strip_prefix("https://integrations.dashapp.cloud")
        .unwrap();
    let (s, xml) = outside(&h, Method::GET, path, "", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(xml.contains("<Number>919876543210</Number>"), "{xml}");
    let other = path.replace("9876543210", "9999999999");
    for path in [other.as_str(), "/api/voice/answer"] {
        let (s, _) = outside(&h, Method::GET, path, "", None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    h.drop().await;
}

#[tokio::test]
async fn who_is_recorded_hears_it_first() {
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let (ctx, seen) = mock(vec![(
        "/2010-04-01/Accounts/AC1/Calls.json",
        ok(json!({ "sid": "CA1" })),
    )])
    .await;
    let (h, ext) = crate::inbound_tests::harness_with(ctx.clone()).await;
    let twilio = |record: &str, notice: &str| json!({ "account_sid": "AC1", "auth_token": "t", "from": "+15550001111", "record_calls": record, "record_notice": notice });
    let conn = async |id: &str| {
        let d = crate::store::coll(&h.records.db)
            .find_one(mongodb::bson::doc! { "_id": id })
            .await
            .unwrap()
            .unwrap();
        crate::store::open(&ext.vault, &d).unwrap()
    };
    for (record, notice, says) in [
        (
            "yes",
            "Calls & talks are recorded.",
            "<Say>Calls &amp; talks are recorded.</Say>",
        ),
        (
            "yes",
            "यह कॉल रिकॉर्ड होगी।",
            "<Say language=\"hi-IN\">यह कॉल रिकॉर्ड होगी।</Say>",
        ),
        ("yes", " ", ""),
        ("no", "Recorded.", ""),
    ] {
        let name = format!("{record} {notice}");
        let id = add(&h, "twilio-voice", &name, twilio(record, notice)).await;
        let mut c = conn(&id).await;
        let url = crate::voice::notice_url(&c);
        assert_eq!(url.is_empty(), says.is_empty(), "{name}");
        let call = crate::adapters::Outbound::Call {
            to: "+919876543210".into(),
            agent: "+919876500000".into(),
        };
        crate::adapters::send(&ctx, &mut c, &call).await.unwrap();
        let asked = seen.lock().unwrap().last().unwrap().body.clone();
        assert_eq!(
            asked.contains("voice%2Fnotice"),
            !says.is_empty(),
            "{asked}"
        );
        if says.is_empty() {
            continue;
        }
        let path = url
            .strip_prefix("https://integrations.dashapp.cloud")
            .unwrap();
        let (s, xml) = outside(&h, Method::POST, path, "", None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(xml.contains(says), "{xml}");
        let (s, _) = outside(&h, Method::GET, &format!("{path}0"), "", None).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    h.drop().await;
}

fn answer(id: &str, status: &str, response: Option<&str>) -> Envelope {
    let mut data = json!({ "id": id, "status": status });
    if let Some(r) = response {
        data["response"] = json!(r);
    }
    let kind = crate::requests::ANSWER;
    Envelope::new(kind, "superadmin", "acme", "admin@x.example", 0, data)
}

#[tokio::test]
async fn a_request_for_a_provider_gets_its_answer() {
    let (ctx, _) = mock(vec![]).await;
    let h = company(ctx).await;
    let path = "/api/o/acme/requests";
    let body = json!({ "title": " Zoho Mail ", "group": "mailboxes", "website": "https://zoho.example", "details": "We use it." });
    let (s, r) = by(&h, MEMBER, Method::POST, path, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let v = &r["values"];
    assert_eq!(
        json!([v["title"], v["group"], v["status"], v["requestedBy"]]),
        json!(["Zoho Mail", "other", "requested", MEMBER]),
        "a group nobody knows is Other"
    );
    let known = json!({ "title": "Bing Maps", "group": "maps" });
    let (_, m) = by(&h, OWNER, Method::POST, path, Some(known)).await;
    assert_eq!(m["values"]["group"], "maps");
    let (s, _) = by(&h, OWNER, Method::POST, path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "without a title");
    let body = Some(json!({ "title": "X" }));
    let (s, _) = by(&h, STRANGER, Method::POST, path, body).await;
    assert!(s.is_client_error());
    assert_eq!(sent(&h, "integrations.requests.created").await.len(), 2);

    let id = r["id"].as_str().unwrap();
    let records = &h.records;
    let kept = async || records.get("acme", "requests", id).await.unwrap().unwrap();
    let heard = async |ev: Envelope| crate::requests::answer(records, &ev).await;
    let planned = answer(id, "planned", Some(" Next month. "));
    heard(planned).await.unwrap();
    let now = kept().await;
    assert_eq!(
        (&now.values["status"], &now.values["response"]),
        (&json!("planned"), &json!("Next month."))
    );
    // Said twice, nothing changes; one that is unknown or gone is dropped.
    let again = answer(id, "planned", Some("Next month."));
    heard(again).await.unwrap();
    assert_eq!(kept().await.version, now.version);
    heard(answer("gone", "added", None)).await.unwrap();
    assert!(heard(answer(id, "maybe", None)).await.is_err());
    assert!(heard(answer("", "added", None)).await.is_err());
    h.drop().await;
}

/// Connections saved before slots existed: every slot ends with exactly one default, whatever it had.
#[tokio::test]
async fn older_connections_keep_sending() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let db = &h.records.db;
    let c = store::coll(db);
    c.drop_indexes().await.unwrap();
    let old = |id: &str, provider: &str, is_default: bool, at: i64| {
        doc! { "_id": id, "org": "demo", "provider": provider, "name": id, "isDefault": is_default,
        "status": "connected", "createdAt": DateTime::from_millis(at) }
    };
    // One default used to cover a whole category, so SMS and sign-in codes shared one.
    c.insert_many([
        old("sms", "twilio-sms", true, 1),
        old("code-1", "msg91-otp", false, 2),
        old("code-2", "msg91-otp", false, 3),
        old("mail-1", "resend", true, 4),
        old("mail-2", "smtp", true, 5),
        old("odd", "a-provider-of-old", false, 6),
    ])
    .await
    .unwrap();
    store::init(db).await.unwrap();
    let state = async |id: &str| -> Document {
        let found = c.find_one(doc! { "_id": id }).await.unwrap();
        found.unwrap()
    };
    for (id, slot, is_default) in [
        ("sms", "sms", true),
        ("code-1", "otp", true),
        ("code-2", "otp", false),
        ("mail-1", "email", true),
        ("mail-2", "email", false),
    ] {
        let d = state(id).await;
        assert_eq!(d.get_str("slot").unwrap(), slot, "{id}");
        assert_eq!(d.get_bool("isDefault").unwrap(), is_default, "{id}");
        assert!(d.get_bool("active").unwrap(), "{id}");
    }
    // A provider that is gone is still listed, as one nobody can open.
    let (_, v) = h.get(LIST).await;
    let odd = &v["connections"][5];
    assert_eq!(json!([odd["name"], odd["readable"]]), json!(["odd", false]));
    let to = json!({ "to": "x" });
    let (s, _) = h.post(&format!("{LIST}/odd/send"), to).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // Again, nothing moves.
    store::init(db).await.unwrap();
    assert!(state("mail-1").await.get_bool("isDefault").unwrap());
    // The database itself refuses a second default.
    let make = doc! { "$set": { "isDefault": true } };
    let second = c.update_one(doc! { "_id": "mail-2" }, make).await;
    assert!(store::duplicate(&second.unwrap_err()));
    h.drop().await;
}
