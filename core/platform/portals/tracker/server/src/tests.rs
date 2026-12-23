//! What the tests of this portal share, and the tests of signing a computer in.

use crate::store::{ACCESS, CONSENTS, DEVICES, HOUR, TEXTS, coll, now};
use crate::{DEFINITION, Tracker};
use axum::body::Body;
use axum::http::Method;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mongodb::bson::doc;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const OWNER: &str = "owner@x.test";
pub const LEE: &str = "lee@x.test";
pub const ANA: &str = "ana@x.test";
pub const BOB: &str = "bob@x.test";
const VERIFIER: &str = "a-code-verifier-that-is-long-enough-for-pkce-123";

/// "Acme" with an owner, the manager Lee, and Ana and Bob. Ana tracks time and names Lee as her manager.
pub async fn desk() -> Harness {
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Tracker))).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(member_event("acme", OWNER, "owner", &[], 1)).await;
    for email in [LEE, ANA, BOB] {
        h.send(member_event("acme", email, "member", &["tracker"], 1))
            .await;
    }
    let all: Vec<&str> = crate::settings::WEEK.to_vec();
    let ana = json!({ "email": ANA, "manager": LEE, "days": all });
    assert_eq!(ask(&h, OWNER, "POST", "/people", Some(ana)).await.0, 200);
    h
}

/// A page's call in the organization; its status and answer.
pub async fn ask(
    h: &Harness,
    who: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    call(h, who, method, &format!("/api/o/acme{path}"), body).await
}

pub async fn call(
    h: &Harness,
    who: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let cookie = sso(who, who.starts_with("root"));
    let method = Method::from_bytes(method.as_bytes()).unwrap();
    let (status, answer) = h.call(method, path, body, Some(&cookie)).await;
    (status.as_u16(), answer)
}

/// The app's call: a POST with a body, a GET without.
pub async fn app(h: &Harness, token: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let method = if body.is_some() {
        Method::POST
    } else {
        Method::GET
    };
    let bearer = format!("Bearer {token}");
    let headers = [("x-device-api", "1"), ("authorization", bearer.as_str())];
    let (status, answer) = h
        .call_with(method, &format!("/api/device{path}"), body, None, &headers)
        .await;
    (status.as_u16(), answer)
}

/// The app sends raw bytes.
pub async fn send_bytes(h: &Harness, token: &str, path: &str, bytes: &[u8]) -> (u16, Value) {
    use futures::TryStreamExt;
    let req = axum::http::Request::builder()
        .method(Method::POST)
        .uri(format!("/api/device{path}"))
        .header("x-device-api", "1")
        .header("content-type", "application/octet-stream")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(bytes.to_vec()))
        .unwrap();
    let res = tower::ServiceExt::oneshot(h.app.clone(), req)
        .await
        .unwrap();
    let status = res.status().as_u16();
    let body: Vec<axum::body::Bytes> = res
        .into_body()
        .into_data_stream()
        .try_collect()
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&body.concat()).unwrap_or(Value::Null),
    )
}

/// A zone where it was about noon when the tests began, so that the last hours are all today.
pub fn noon() -> String {
    static BEGAN: std::sync::LazyLock<i64> = std::sync::LazyLock::new(now);
    let hour = BEGAN.div_euclid(HOUR).rem_euclid(24);
    match 12 - hour {
        0 => "UTC".into(),
        ahead if ahead > 0 => format!("Etc/GMT-{ahead}"),
        behind => format!("Etc/GMT+{}", -behind),
    }
}

pub fn facts(machine: &str) -> Value {
    json!({ "name": "DESK-17", "platform": "win32", "appVersion": "1.4.0", "machineId": machine, "timeZone": noon() })
}

pub async fn begin(h: &Harness, machine: &str) -> Value {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes()));
    let body = json!({ "codeChallenge": challenge, "codeChallengeMethod": "S256", "login": "acme", "device": facts(machine) });
    let (status, pair) = app(h, "", "/pair", Some(body)).await;
    assert_eq!(status, 201, "{pair}");
    pair
}

pub async fn poll(h: &Harness, pair: &Value) -> (u16, Value) {
    app(
        h,
        "",
        "/token",
        Some(json!({ "pairId": pair["pairId"], "codeVerifier": VERIFIER })),
    )
    .await
}

pub async fn approve(h: &Harness, who: &str, pair: &Value) -> (u16, Value) {
    let path = format!(
        "/api/device-links/{}/approve",
        pair["userCode"].as_str().unwrap()
    );
    call(h, who, "POST", &path, Some(json!({ "org": "acme" }))).await
}

/// A signed-in computer of somebody; its token.
pub async fn connect(h: &Harness, who: &str, machine: &str) -> String {
    let pair = begin(h, machine).await;
    assert_eq!(approve(h, who, &pair).await.0, 200);
    let (status, answer) = poll(h, &pair).await;
    assert_eq!(status, 200, "{answer}");
    answer["token"].as_str().unwrap().to_owned()
}

/// Says yes to the text in force, as if it had been weeks ago.
pub async fn consent(h: &Harness, token: &str) {
    let (_, text) = app(h, token, "/consent", None).await;
    let yes = json!({ "version": text["version"], "answer": "accept" });
    assert_eq!(app(h, token, "/consent", Some(yes)).await.0, 200);
    let long_ago = doc! { "$set": { "acceptedAt": now() - 40 * 24 * HOUR } };
    coll(&h.records.db, CONSENTS)
        .update_many(doc! {}, long_ago)
        .await
        .unwrap();
    coll(&h.records.db, TEXTS)
        .update_many(doc! {}, doc! { "$set": { "from": 0_i64 } })
        .await
        .unwrap();
}

pub fn beat(state: &str) -> Value {
    json!({ "clientNow": now(), "state": state })
}

/// A made-up id, the same for the same number.
pub fn uuid(n: u32) -> String {
    format!("0d4e1a2b-1111-4222-8333-{n:012x}")
}

pub fn session(n: u32, started: i64, ended: Option<i64>) -> Value {
    json!({ "id": uuid(n), "startedAt": started, "endedAt": ended, "endReason": ended.map(|_| "stopped") })
}

/// Ten minutes of a session: nine active, one idle.
pub fn interval(n: u32, session: u32, started: i64) -> Value {
    json!({
        "id": uuid(n), "session": uuid(session), "startedAt": started, "endedAt": started + 600_000, "activeMs": 540_000,
        "idleMs": 60_000, "keys": 800, "clicks": 160, "apps": [{ "name": "Editor", "title": "plan.txt", "ms": 600_000 }],
    })
}

pub async fn sync(
    h: &Harness,
    token: &str,
    sessions: Vec<Value>,
    intervals: Vec<Value>,
) -> (u16, Value) {
    app(
        h,
        token,
        "/sync",
        Some(json!({ "clientNow": now(), "sessions": sessions, "intervals": intervals })),
    )
    .await
}

/// The result of one item of a sync: `stored`, `duplicate` or the code it was refused with.
pub fn said(v: &Value) -> Vec<&str> {
    let one = |i: &'_ Value| -> &'static str {
        let s = if i["status"] == "refused" {
            &i["code"]
        } else {
            &i["status"]
        };
        Box::leak(s.as_str().unwrap_or_default().to_owned().into_boxed_str())
    };
    v.as_array().unwrap().iter().map(one).collect()
}

#[tokio::test]
async fn a_computer_gets_a_token_once_its_person_allows_it() {
    let h = desk().await;
    let pair = begin(&h, "m1").await;
    assert!(
        pair["verifyUrl"]
            .as_str()
            .unwrap()
            .contains("/login/acme?next="),
        "the organization's own login page"
    );
    assert_eq!(poll(&h, &pair).await.1["status"], "pending");
    let code = pair["userCode"].as_str().unwrap();
    let (status, asked) = call(&h, ANA, "GET", &format!("/api/device-links/{code}"), None).await;
    assert_eq!(
        (
            status,
            &asked["device"]["name"],
            &asked["orgs"][0]["access"]
        ),
        (200, &json!("DESK-17"), &json!(true))
    );
    assert_eq!(
        approve(&h, BOB, &pair).await.0,
        404,
        "Bob has no tracking access"
    );
    assert_eq!(approve(&h, "stranger@x.test", &pair).await.0, 403);
    assert_eq!(approve(&h, ANA, &pair).await.0, 200);
    let (status, answer) = poll(&h, &pair).await;
    assert_eq!(
        (status, &answer["status"], &answer["person"]["email"]),
        (200, &json!("connected"), &json!(ANA))
    );
    assert_eq!(answer["person"]["timeZone"], json!(noon()));
    assert_eq!(poll(&h, &pair).await.0, 410, "a token is handed out once");
    let token = answer["token"].as_str().unwrap();
    let stored = coll(&h.records.db, DEVICES)
        .find_one(doc! {})
        .await
        .unwrap()
        .unwrap();
    assert!(
        !stored.to_string().contains(token),
        "only the hash is stored"
    );
    assert_eq!(
        app(&h, token, "/heartbeat", Some(beat("stopped"))).await.0,
        200
    );
    // The same computer again replaces its first sign-in.
    let newer = connect(&h, ANA, "m1").await;
    assert_eq!(
        app(&h, token, "/heartbeat", Some(beat("stopped"))).await.1["code"],
        "revoked"
    );
    assert_eq!(
        app(&h, &newer, "/heartbeat", Some(beat("stopped"))).await.0,
        200
    );
    assert_eq!(app(&h, &newer, "/sign-out", Some(json!({}))).await.0, 200);
    assert_eq!(
        app(&h, &newer, "/heartbeat", Some(beat("stopped"))).await.1["code"],
        "signed-out"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_sign_in_can_be_refused_and_guessed_only_a_few_times() {
    let h = desk().await;
    let pair = begin(&h, "m1").await;
    let path = format!(
        "/api/device-links/{}/deny",
        pair["userCode"].as_str().unwrap()
    );
    assert_eq!(
        call(&h, ANA, "POST", &path, Some(json!({}))).await.1["status"],
        "denied"
    );
    assert_eq!(poll(&h, &pair).await.1["code"], "denied");
    let pair = begin(&h, "m1").await;
    let wrong = || json!({ "pairId": pair["pairId"], "codeVerifier": "x".repeat(43) });
    for _ in 0..5 {
        assert_eq!(
            app(&h, "", "/token", Some(wrong())).await.1["code"],
            "bad-verifier"
        );
    }
    assert_eq!(poll(&h, &pair).await.1["code"], "expired");
    let odd =
        json!({ "codeChallenge": "short", "codeChallengeMethod": "plain", "device": facts("m") });
    assert_eq!(app(&h, "", "/pair", Some(odd)).await.0, 422);
    let (status, answer) = h
        .call(Method::POST, "/api/device/pair", Some(json!({})), None)
        .await;
    assert_eq!(
        (status.as_u16(), &answer["code"]),
        (400, &json!("api-version"))
    );
    h.drop().await;
}

#[tokio::test]
async fn every_call_checks_access_again() {
    let h = desk().await;
    let token = connect(&h, ANA, "m1").await;
    let code =
        async || app(&h, &token, "/heartbeat", Some(beat("stopped"))).await.1["code"].clone();
    assert_eq!(
        ask(&h, OWNER, "DELETE", &format!("/people/{ANA}"), None)
            .await
            .0,
        200
    );
    assert_eq!(code().await, "no-access");
    let again = json!({ "email": ANA, "manager": LEE });
    assert_eq!(ask(&h, OWNER, "POST", "/people", Some(again)).await.0, 200);
    assert_eq!(code().await, Value::Null);
    h.send(member_event("acme", ANA, "member", &["hr"], 2))
        .await;
    assert_eq!(code().await, "no-access", "the portal was taken away");
    h.send(member_event("acme", ANA, "member", &["tracker"], 3))
        .await;
    assert_eq!(code().await, Value::Null);
    let id = ask(&h, LEE, "GET", "/devices", None).await.1["devices"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        ask(&h, BOB, "DELETE", &format!("/devices/{id}"), None)
            .await
            .0,
        404
    );
    assert_eq!(
        ask(&h, LEE, "DELETE", &format!("/devices/{id}"), None)
            .await
            .0,
        200
    );
    assert_eq!(code().await, "revoked");
    let token = connect(&h, ANA, "m1").await;
    let old = doc! { "$set": { "lastSeenAt": now() - 91 * 24 * HOUR } };
    coll(&h.records.db, DEVICES)
        .update_many(doc! {}, old)
        .await
        .unwrap();
    assert_eq!(
        app(&h, &token, "/projects", None).await.1["code"],
        "signed-out"
    );
    let token = connect(&h, ANA, "m1").await;
    let mut gone = member_event("acme", ANA, "member", &[], 4);
    gone.kind = "superadmin.member.removed".into();
    h.send(gone).await;
    assert_eq!(app(&h, &token, "/projects", None).await.0, 401);
    let grant = coll(&h.records.db, ACCESS)
        .find_one(doc! { "email": ANA })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(grant.get_bool("active"), Ok(false));
    h.drop().await;
}

#[tokio::test]
async fn a_phone_signs_in_and_records_like_a_computer() {
    let h = desk().await;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes()));
    let phone = json!({ "name": "Pixel 8", "platform": "android", "appVersion": "1.0.0", "machineId": "p1", "osName": "Android", "timeZone": noon() });
    let body =
        json!({ "codeChallenge": challenge, "codeChallengeMethod": "S256", "device": phone });
    let (status, pair) = app(&h, "", "/pair", Some(body)).await;
    assert_eq!(status, 201, "{pair}");
    assert_eq!(approve(&h, ANA, &pair).await.0, 200);
    let (_, answer) = poll(&h, &pair).await;
    let token = answer["token"].as_str().unwrap().to_owned();
    consent(&h, &token).await;
    let (status, b) = app(&h, &token, "/heartbeat", Some(beat("stopped"))).await;
    assert_eq!((status, &b["mayRecord"]["ok"]), (200, &json!(true)), "{b}");
    // A phone has no keys or mouse: its counts are 0 and it names no apps.
    let start = now() - 3_600_000;
    let quiet = json!({ "id": uuid(2), "session": uuid(1), "startedAt": start, "endedAt": start + 600_000, "activeMs": 500_000, "idleMs": 100_000, "keys": 0, "clicks": 0 });
    let (status, done) = sync(
        &h,
        &token,
        vec![session(1, start, Some(start + 600_000))],
        vec![quiet],
    )
    .await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(
        (said(&done["sessions"]), said(&done["intervals"])),
        (vec!["stored"], vec!["stored"])
    );
    let (_, devices) = ask(&h, LEE, "GET", "/devices", None).await;
    assert_eq!(devices["devices"][0]["platform"], "android");
    for system in ["android", "ios"] {
        let (status, update) = app(
            &h,
            "",
            &format!("/update?platform={system}&arch=universal&version=1.0.0"),
            None,
        )
        .await;
        assert_eq!(
            (status, &update["available"]),
            (200, &json!(false)),
            "{system}"
        );
    }
    let (status, wrong) = app(
        &h,
        "",
        "/update?platform=beos&arch=universal&version=1.0.0",
        None,
    )
    .await;
    assert_eq!(
        (status, &wrong["fields"]["platform"]),
        (422, &json!("Use win32, darwin, linux, android or ios."))
    );
    h.drop().await;
}
