//! Vobiz applications and numbers, and which members call from which number.

use crate::health_tests::{MEMBER, OWNER, STRANGER, by, company};
use crate::inbound_tests::harness;
use crate::mock_tests::{Seen, mock_live, ok};
use crate::ops_tests::{answered, please};
use crate::routes_tests::add;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const BASE: &str = "/api/v1/Account/A1";
const NUMBER: &str = "/api/v1/Account/A1/numbers/%2B919876543210/application";

fn vobiz_values() -> Value {
    json!({ "auth_id": "A1", "auth_token": "tk-secret", "from": "+919800000000" })
}

fn replies() -> Vec<(&'static str, crate::mock_tests::Reply)> {
    vec![
        (
            "/api/v1/Account/A1/Application/",
            ok(
                json!({ "objects": [{ "app_id": "ap1", "app_name": "main", "answer_url": "https://x.example/answer", "answer_method": "POST", "public_uri": "true" }], "app_id": "ap2" }),
            ),
        ),
        (
            "/api/v1/Account/A1/numbers",
            ok(
                json!({ "items": [{ "e164": "+919876543210", "application_id": "ap1" }, { "number": "+919800000001" }] }),
            ),
        ),
        (NUMBER, ok(json!({ "ok": true }))),
        (
            "/api/v1/Account/A1/Application/ap1/",
            ok(json!({ "ok": true })),
        ),
    ]
}

async fn ask(h: &portal_engine::testing::Harness, id: &str, kind: &str, args: Value) -> Value {
    h.send(please("communications", id, "demo", kind, &args, ""))
        .await;
    answered(h, "communications", "demo", id).await
}

fn calls(seen: &Arc<Mutex<Vec<Seen>>>, method: &str, path: &str) -> Vec<Seen> {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == method && s.path == path)
        .cloned()
        .collect()
}

#[tokio::test]
async fn applications_and_numbers_are_read_and_changed_after_a_yes() {
    let (ctx, seen, _) = mock_live(replies()).await;
    let h = harness(ctx).await;
    add(&h, "vobiz", "Voice", vobiz_values()).await;
    let v = ask(&h, "v1", "vobiz.apps", json!({})).await;
    assert_eq!(v["status"], "completed", "{v}");
    let app = &v["data"]["apps"][0];
    assert_eq!(
        (&app["id"], &app["name"], &app["publicUri"], &app["numbers"]),
        (
            &json!("ap1"),
            &json!("main"),
            &json!(true),
            &json!(["+919876543210"])
        ),
        "{v}"
    );
    let headers = seen
        .lock()
        .unwrap()
        .iter()
        .all(|s| s.header("x-auth-id") == "A1" && s.header("x-auth-token") == "tk-secret");
    assert!(headers);
    let v = ask(&h, "v2", "vobiz.numbers", json!({})).await;
    assert_eq!(v["data"]["numbers"][0]["appName"], "main", "{v}");
    assert_eq!(v["data"]["numbers"][1]["appId"], Value::Null);
    assert!(!v.to_string().contains("tk-secret"));

    // Nothing changes without a yes, and a wrong value is said before Vobiz is asked.
    let app = json!({ "name": "support", "answerUrl": "https://x.example/answer" });
    let save = |extra: Value| {
        let mut a = app.clone();
        a.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        a
    };
    for (n, args, says) in [
        (1, save(json!({})), "confirm it first"),
        (
            2,
            save(json!({ "confirm": true, "name": "bad name!" })),
            "letters, digits",
        ),
        (
            3,
            save(json!({ "confirm": true, "answerUrl": "http://x.example/a" })),
            "https web address",
        ),
        (
            4,
            save(json!({ "confirm": true, "answerUrl": "" })),
            "answer address",
        ),
        (
            5,
            save(json!({ "confirm": true, "hangupUrl": "https://u:p@x.example/h" })),
            "hangup address",
        ),
    ] {
        let v = ask(&h, &format!("s{n}"), "vobiz.app-save", args).await;
        assert!(v["error"].as_str().unwrap().contains(says), "{v}");
    }
    assert!(calls(&seen, "POST", &format!("{BASE}/Application/")).is_empty());
    let v = ask(
        &h,
        "s6",
        "vobiz.app-save",
        save(json!({ "confirm": true, "method": "get" })),
    )
    .await;
    assert_eq!(v["status"], "completed", "{v}");
    let body = calls(&seen, "POST", &format!("{BASE}/Application/"))[0].json();
    assert_eq!(
        (&body["app_name"], &body["answer_method"]),
        (&json!("support"), &json!("GET"))
    );
    let v = ask(
        &h,
        "s7",
        "vobiz.app-save",
        save(json!({ "confirm": true, "id": "ap1" })),
    )
    .await;
    assert_eq!(v["status"], "completed", "{v}");
    assert_eq!(
        calls(&seen, "POST", &format!("{BASE}/Application/ap1/")).len(),
        1
    );

    let attach = json!({ "number": "919876543210", "appId": "ap1" });
    let v = ask(&h, "a1", "vobiz.attach", attach.clone()).await;
    assert!(v["error"].as_str().unwrap().contains("confirm"), "{v}");
    let mut yes = attach;
    yes["confirm"] = json!(true);
    let v = ask(&h, "a2", "vobiz.attach", yes.clone()).await;
    assert_eq!(
        v["data"],
        json!({ "number": "+919876543210", "appId": "ap1" }),
        "{v}"
    );
    assert_eq!(
        calls(&seen, "POST", NUMBER)[0].json(),
        json!({ "application_id": "ap1" })
    );
    let v = ask(
        &h,
        "a3",
        "vobiz.attach",
        json!({ "number": "12", "appId": "ap1", "confirm": true }),
    )
    .await;
    assert!(v["error"].as_str().unwrap().contains("country code"), "{v}");
    let v = ask(
        &h,
        "a4",
        "vobiz.attach",
        json!({ "number": "+919876543210", "confirm": true }),
    )
    .await;
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("Choose the application"),
        "{v}"
    );
    let v = ask(
        &h,
        "d1",
        "vobiz.detach",
        json!({ "number": "+919876543210" }),
    )
    .await;
    assert!(v["error"].as_str().unwrap().contains("confirm"), "{v}");
    let v = ask(
        &h,
        "d2",
        "vobiz.detach",
        json!({ "number": "+919876543210", "confirm": true }),
    )
    .await;
    assert_eq!(v["data"]["appId"], Value::Null, "{v}");
    assert_eq!(calls(&seen, "DELETE", NUMBER).len(), 1);
    // The changes are written down; the reads are not.
    let rows = h.records.coll("deliveries");
    use futures::TryStreamExt;
    let rows: Vec<mongodb::bson::Document> = rows
        .find(mongodb::bson::doc! { "values.channel": "change" })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    assert!(rows.len() >= 4, "{}", rows.len());
    let v = ask(&h, "v9", "vobiz.dance", json!({})).await;
    assert_eq!(v["status"], "failed");
    h.drop().await;
}

#[tokio::test]
async fn another_provider_has_no_vobiz_applications() {
    let (ctx, _, _) = mock_live(vec![]).await;
    let h = harness(ctx).await;
    let id = add(
        &h,
        "plivo-voice",
        "Voice",
        json!({ "auth_id": "P1", "auth_token": "t", "from": "+15550000000" }),
    )
    .await;
    h.send(please(
        "communications",
        "w1",
        "demo",
        "vobiz.apps",
        &json!({}),
        &id,
    ))
    .await;
    let v = answered(&h, "communications", "demo", "w1").await;
    assert!(
        v["error"].as_str().unwrap().contains("no applications"),
        "{v}"
    );
    h.drop().await;
}

#[tokio::test]
async fn members_are_allowed_to_call_and_their_clients_say_whether_they_are_signed_in() {
    let (ctx, _, _) = mock_live(replies()).await;
    let h = company(ctx).await;
    let body = json!({ "provider": "vobiz", "name": "Voice", "values": vobiz_values() });
    let (s, _) = by(
        &h,
        OWNER,
        Method::POST,
        "/api/o/acme/connections",
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let agents = "/api/o/acme/calling/agents";
    let (s, v) = by(&h, OWNER, Method::GET, agents, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let list = v["agents"].as_array().unwrap();
    let mia = list.iter().find(|a| a["email"] == MEMBER).unwrap();
    assert_eq!(
        (&mia["enabled"], &mia["callerId"], &mia["clients"]),
        (&json!(false), &json!(""), &json!([])),
        "{mia}"
    );
    assert_eq!(
        mia["identity"],
        json!(crate::vobiz::identity("acme", MEMBER, "A1"))
    );
    for who in [MEMBER, STRANGER] {
        let (s, _) = by(&h, who, Method::GET, agents, None).await;
        assert!(
            matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
            "{who}"
        );
        let (s, _) = by(
            &h,
            who,
            Method::PUT,
            &format!("{agents}/{MEMBER}"),
            Some(json!({ "enabled": true })),
        )
        .await;
        assert!(
            matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
            "{who}"
        );
    }
    // Presence is refused until calling is switched on for the person.
    let report = |platform: &str, registered: bool| json!({ "platform": platform, "registered": registered, "error": "" });
    let (s, _) = by(
        &h,
        MEMBER,
        Method::POST,
        "/api/o/acme/calling/presence",
        Some(report("web", true)),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let put = |email: String, body: Value| {
        let h = &h;
        async move {
            by(
                h,
                OWNER,
                Method::PUT,
                &format!("{agents}/{email}"),
                Some(body),
            )
            .await
        }
    };
    for (email, body, says) in [
        (
            "nobody@acme.example",
            json!({ "enabled": true }),
            "not a member",
        ),
        (
            MEMBER,
            json!({ "enabled": true, "callerId": "12" }),
            "country code",
        ),
    ] {
        let (s, e) = put(email.into(), body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(e["error"].as_str().unwrap().contains(says), "{e}");
    }
    let (s, v) = put(
        MEMBER.to_uppercase(),
        json!({ "enabled": true, "callerId": "919800000000" }),
    )
    .await;
    assert_eq!(
        (s, &v["callerId"], &v["enabled"]),
        (StatusCode::OK, &json!("+919800000000"), &json!(true)),
        "{v}"
    );
    let (s, me) = by(&h, MEMBER, Method::GET, "/api/o/acme/calling/me", None).await;
    assert_eq!(
        (s, &me["enabled"], &me["callerId"]),
        (StatusCode::OK, &json!(true), &json!("+919800000000"))
    );
    assert_eq!(me["identity"], mia["identity"]);
    let (s, _) = by(
        &h,
        MEMBER,
        Method::POST,
        "/api/o/acme/calling/presence",
        Some(report("web", true)),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = by(
        &h,
        MEMBER,
        Method::POST,
        "/api/o/acme/calling/presence",
        Some(report("fax", true)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let bad = json!({ "platform": "ios", "registered": false, "error": "No microphone" });
    let (s, _) = by(
        &h,
        MEMBER,
        Method::POST,
        "/api/o/acme/calling/presence",
        Some(bad),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = by(&h, OWNER, Method::GET, agents, None).await;
    let clients = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["email"] == MEMBER)
        .unwrap()["clients"]
        .clone();
    let by_platform = |p: &str| {
        clients
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["platform"] == p)
            .cloned()
            .unwrap()
    };
    assert_eq!(by_platform("web")["registered"], true);
    assert_eq!(
        (
            &by_platform("ios")["registered"],
            &by_platform("ios")["error"]
        ),
        (&json!(false), &json!("No microphone"))
    );
    // A client that stopped reporting reads as signed out.
    h.records
        .db
        .collection::<mongodb::bson::Document>("_calling_presence")
        .update_many(mongodb::bson::doc! {}, mongodb::bson::doc! { "$set": { "lastSeenAt": mongodb::bson::DateTime::from_millis(1_000) } })
        .await
        .unwrap();
    let (_, v) = by(&h, OWNER, Method::GET, agents, None).await;
    let clients = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["email"] == MEMBER)
        .unwrap()["clients"]
        .clone();
    assert!(
        clients
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["registered"] == false)
    );
    h.drop().await;
}

#[tokio::test]
async fn an_ai_client_manages_vobiz_with_a_yes_for_every_change() {
    let (ctx, seen, _) = mock_live(replies()).await;
    let h = harness(ctx).await;
    add(&h, "vobiz", "Voice", vobiz_values()).await;
    let mut mcp = h.mcp().await;
    let v = mcp
        .call("list_vobiz_applications", json!({ "org": "demo" }))
        .await
        .unwrap();
    assert_eq!(v["apps"][0]["name"], "main");
    let v = mcp
        .call("list_vobiz_numbers", json!({ "org": "demo" }))
        .await
        .unwrap();
    assert_eq!(v["numbers"].as_array().unwrap().len(), 2);
    let args = json!({ "org": "demo", "number": "+919876543210", "app_id": "ap1", "reason": "Support line." });
    assert!(
        mcp.call("attach_vobiz_number", args.clone())
            .await
            .unwrap_err()
            .contains("confirm")
    );
    let mut yes = args.clone();
    yes["confirm"] = json!(true);
    mcp.call("attach_vobiz_number", yes.clone()).await.unwrap();
    assert_eq!(calls(&seen, "POST", NUMBER).len(), 1);
    yes.as_object_mut().unwrap().remove("app_id");
    mcp.call("detach_vobiz_number", yes).await.unwrap();
    assert_eq!(calls(&seen, "DELETE", NUMBER).len(), 1);
    let app = json!({ "org": "demo", "name": "desk", "answer_url": "https://x.example/a", "reason": "New desk.", "confirm": true });
    mcp.call("save_vobiz_application", app).await.unwrap();
    assert_eq!(
        calls(&seen, "POST", &format!("{BASE}/Application/")).len(),
        1
    );
    h.drop().await;
}
