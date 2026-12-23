//! Who manages which group of connections, and the code sent by email before keys change or leave.

use crate::health_tests::{MEMBER, OWNER, STRANGER, by, company};
use crate::mock_tests::{Seen, mock, ok};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const CONNECTIONS: &str = "/api/o/acme/connections";

async fn put(h: &Harness, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
    by(
        h,
        who,
        Method::PUT,
        &format!("/api/o/acme/{path}"),
        Some(body),
    )
    .await
}

async fn post(h: &Harness, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
    by(
        h,
        who,
        Method::POST,
        &format!("/api/o/acme/{path}"),
        Some(body),
    )
    .await
}

async fn mail(h: &Harness) -> String {
    let body = json!({ "provider": "resend", "name": "Mail", "values": { "api_key": "re_old", "from_email": "a@x.example" } });
    let (s, c) = by(h, OWNER, Method::POST, CONNECTIONS, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    c["id"].as_str().unwrap().to_owned()
}

async fn storage(h: &Harness) -> String {
    let values = json!({ "storage_zone": "media", "password": "p" });
    let body = json!({ "provider": "bunny-storage", "name": "Files", "values": values });
    let (s, c) = by(h, OWNER, Method::POST, CONNECTIONS, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    c["id"].as_str().unwrap().to_owned()
}

/// The code the last email carried.
fn code_in(seen: &Arc<Mutex<Vec<Seen>>>) -> String {
    let all = seen.lock().unwrap();
    let sent = all
        .iter()
        .rev()
        .find(|s| s.path == "/emails")
        .expect("an email went out");
    let body = sent.json();
    let html = body
        .as_object()
        .unwrap()
        .values()
        .filter_map(Value::as_str)
        .find(|t| t.contains("letter-spacing"))
        .unwrap()
        .to_owned();
    let after = html.split("letter-spacing:6px\">").nth(1).unwrap();
    after.chars().take(6).collect()
}

#[tokio::test]
async fn a_member_named_for_a_group_manages_only_that_group() {
    let (ctx, _) = mock(vec![]).await;
    let h = company(ctx).await;
    let (mail, files) = (mail(&h).await, storage(&h).await);
    let off = json!({ "active": false });
    // Nobody is named yet.
    let (s, _) = put(
        &h,
        MEMBER,
        &format!("connections/{mail}/active"),
        off.clone(),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = by(&h, MEMBER, Method::GET, "/api/o/acme/managers", None).await;
    assert_eq!(
        (&v["canManage"], &v["manages"], v.get("delegates")),
        (&json!(false), &json!([]), None)
    );

    // Only owners and admins name people, and only members of the organization who are not managers already.
    let (s, _) = name(&h, MEMBER, "communications", json!([MEMBER])).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for (emails, says) in [
        (json!([STRANGER]), "not a member"),
        (json!([OWNER]), "manages every connection already"),
    ] {
        let (s, e) = name(&h, OWNER, "communications", emails).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(e["error"].as_str().unwrap().contains(says), "{e}");
    }
    let (s, _) = name(&h, OWNER, "nothing", json!([])).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = name(
        &h,
        OWNER,
        "communications",
        json!([" Member@Acme.example ", MEMBER, ""]),
    )
    .await;
    assert_eq!((s, &v["emails"]), (StatusCode::OK, &json!([MEMBER])), "{v}");

    // The named group is theirs; the others are not.
    let (s, v) = put(
        &h,
        MEMBER,
        &format!("connections/{mail}/active"),
        off.clone(),
    )
    .await;
    assert_eq!((s, &v["canManage"]), (StatusCode::OK, &json!(true)), "{v}");
    let (s, _) = put(&h, MEMBER, &format!("connections/{files}/active"), off).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = by(&h, MEMBER, Method::GET, "/api/o/acme/managers", None).await;
    assert_eq!(v["groups"], json!(["communications"]));
    assert!(v["manages"].as_array().unwrap().contains(&json!("email")));
    assert!(!v["manages"].as_array().unwrap().contains(&json!("storage")));
    let (_, v) = by(&h, MEMBER, Method::GET, CONNECTIONS, None).await;
    assert!(
        v["manages"].as_array().unwrap().contains(&json!("email")),
        "{v}"
    );
    // The owner sees who is named, and the members who could be.
    let (_, v) = by(&h, OWNER, Method::GET, "/api/o/acme/managers", None).await;
    assert_eq!(v["delegates"]["communications"], json!([MEMBER]));
    assert_eq!(v["members"], json!([{ "email": MEMBER }]));
    // Taking them away takes the right away.
    let (s, _) = name(&h, OWNER, "communications", json!([])).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = put(
        &h,
        MEMBER,
        &format!("connections/{mail}/active"),
        json!({ "active": true }),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // Another organization's members have no say here.
    let (s, _) = by(&h, STRANGER, Method::GET, "/api/o/acme/managers", None).await;
    assert!(matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND));
    h.drop().await;
}

async fn name(h: &Harness, who: &str, group: &str, emails: Value) -> (StatusCode, Value) {
    put(
        h,
        who,
        &format!("managers/delegates/{group}"),
        json!({ "emails": emails }),
    )
    .await
}

#[tokio::test]
async fn an_ai_client_names_managers_after_a_yes() {
    let (ctx, _) = mock(vec![]).await;
    let h = company(ctx).await;
    let mut mcp = h.mcp_as("acme", OWNER, true).await;
    let v = mcp
        .call("list_connection_managers", json!({ "org": "acme" }))
        .await
        .unwrap();
    assert_eq!(v["askForCode"], false);
    assert!(
        v["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["group"] == "communications")
    );
    let set = json!({ "org": "acme", "group": "storage", "emails": [MEMBER], "reason": "Files are handled by Mia." });
    assert!(
        mcp.call("set_connection_managers", set.clone())
            .await
            .unwrap_err()
            .contains("confirm")
    );
    let mut yes = set;
    yes["confirm"] = json!(true);
    let v = mcp.call("set_connection_managers", yes).await.unwrap();
    assert_eq!(v["managers"], json!([MEMBER]));
    let (_, v) = by(&h, OWNER, Method::GET, "/api/o/acme/managers", None).await;
    assert_eq!(v["delegates"]["storage"], json!([MEMBER]));
    h.drop().await;
}

#[tokio::test]
async fn keys_change_and_leave_only_with_a_code_when_the_organization_asks_for_one() {
    let (ctx, seen) = mock(vec![("/emails", ok(json!({ "id": "re-1" })))]).await;
    let h = company(ctx).await;
    let id = mail(&h).await;
    // Without a mail connection a code cannot go anywhere, and a stranger cannot ask.
    let (s, _) = post(&h, STRANGER, "managers/code", json!({})).await;
    assert!(matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND));
    let (s, _) = post(&h, MEMBER, "managers/code", json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // Switching the rule on proves the code reaches the person.
    let (s, e) = put(&h, OWNER, "managers/step-up", json!({ "on": true })).await;
    assert_eq!(
        (s, &e["stepUp"]),
        (StatusCode::FORBIDDEN, &json!(true)),
        "{e}"
    );
    let (s, v) = post(&h, OWNER, "managers/code", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["sentTo"], "o•••@acme.example");
    let (s, _) = post(&h, OWNER, "managers/code", json!({})).await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "a second code within half a minute waits"
    );
    let code = code_in(&seen);
    assert!(
        !format!(
            "{:?}",
            h.records
                .db
                .collection::<mongodb::bson::Document>("_step_codes")
                .find_one(doc! {})
                .await
                .unwrap()
        )
        .contains(&code),
        "only a hash is kept"
    );
    let (s, e) = put(
        &h,
        OWNER,
        "managers/step-up",
        json!({ "on": true, "code": "000000" }),
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str().unwrap().contains("not right")),
        (StatusCode::FORBIDDEN, true),
        "{e}"
    );
    let (s, v) = put(
        &h,
        OWNER,
        "managers/step-up",
        json!({ "on": true, "code": code }),
    )
    .await;
    assert_eq!((s, &v["stepUp"]), (StatusCode::OK, &json!(true)), "{v}");
    let (s, _) = put(
        &h,
        OWNER,
        "managers/step-up",
        json!({ "on": false, "code": code }),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a code is used once");

    // A new key needs a code; a change without keys does not.
    let rename = json!({ "name": "Mail 2", "version": 1, "isDefault": true, "values": { "from_email": "a@x.example" } });
    let (s, _) = put(&h, OWNER, &format!("connections/{id}"), rename).await;
    assert_eq!(s, StatusCode::OK);
    let swap = |code: &str, version: i64| json!({ "name": "Mail 2", "version": version, "isDefault": true, "values": { "api_key": "re_new", "from_email": "a@x.example" }, "code": code });
    let (s, e) = put(&h, OWNER, &format!("connections/{id}"), swap("", 2)).await;
    assert_eq!(
        (s, &e["stepUp"]),
        (StatusCode::FORBIDDEN, &json!(true)),
        "{e}"
    );
    // The code of an earlier request is gone when the person asks again; wrong codes are counted.
    h.records
        .db
        .collection::<mongodb::bson::Document>("_step_codes")
        .delete_many(doc! {})
        .await
        .unwrap();
    let (s, _) = post(&h, OWNER, "managers/code", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    let code = code_in(&seen);
    let wrong = if code == "111111" { "222222" } else { "111111" };
    for _ in 0..5 {
        let (s, _) = put(&h, OWNER, &format!("connections/{id}"), swap(wrong, 2)).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    let (s, e) = put(&h, OWNER, &format!("connections/{id}"), swap(&code, 2)).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "five wrong tries burn the code: {e}"
    );
    assert!(e["error"].as_str().unwrap().contains("Too many"), "{e}");
    h.records
        .db
        .collection::<mongodb::bson::Document>("_step_codes")
        .delete_many(doc! {})
        .await
        .unwrap();
    post(&h, OWNER, "managers/code", json!({})).await;
    let code = code_in(&seen);
    let (s, e) = put(&h, OWNER, &format!("connections/{id}"), swap(&code, 2)).await;
    assert_eq!(s, StatusCode::OK, "{e}");

    // Downloading keys and uploading them again ask the same.
    let (s, e) = post(
        &h,
        OWNER,
        "connections/export",
        json!({ "passphrase": "correct horse battery" }),
    )
    .await;
    assert_eq!(
        (s, &e["stepUp"]),
        (StatusCode::FORBIDDEN, &json!(true)),
        "{e}"
    );
    let (s, _) = post(&h, OWNER, "connections/export", json!({})).await;
    assert_eq!(s, StatusCode::OK, "a file without keys needs no code");
    h.records
        .db
        .collection::<mongodb::bson::Document>("_step_codes")
        .delete_many(doc! {})
        .await
        .unwrap();
    post(&h, OWNER, "managers/code", json!({})).await;
    let code = code_in(&seen);
    let body = json!({ "passphrase": "correct horse battery", "code": code });
    let (s, file) = post(&h, OWNER, "connections/export", body).await;
    assert_eq!(s, StatusCode::OK, "{file}");
    let (s, e) = post(
        &h,
        OWNER,
        "connections/import",
        json!({ "file": file, "passphrase": "correct horse battery" }),
    )
    .await;
    assert_eq!(
        (s, &e["stepUp"]),
        (StatusCode::FORBIDDEN, &json!(true)),
        "{e}"
    );
    let (s, _) = post(
        &h,
        OWNER,
        "connections/import",
        json!({ "file": file, "preview": true }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "a preview saves nothing");
    h.drop().await;
}
