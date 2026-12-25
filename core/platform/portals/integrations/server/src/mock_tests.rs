//! Adapters against a local mock provider: the real request code runs, only the host is swapped.

use crate::adapters::{self, Outbound};
use crate::http::Ctx;
use crate::oauth;
use crate::providers;
use crate::store::Conn;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

/// One request the mock received.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: String,
    pub auth: String,
    pub headers: HeaderMap,
    pub body: String,
}

impl Seen {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    }
}

pub type Reply = (u16, Value, Vec<(&'static str, &'static str)>);
/// What the mock answers, by path; a test may change it as it goes.
pub type Replies = Arc<Mutex<Vec<(&'static str, Reply)>>>;

/// Puts another answer in place of the one at `path`.
pub fn answer(replies: &Replies, path: &'static str, reply: Reply) {
    let mut all = replies.lock().unwrap();
    all.retain(|(p, _)| *p != path);
    all.push((path, reply));
}

#[derive(Clone, Default)]
struct Mock {
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Replies,
}

async fn record(
    State(m): State<Mock>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path().to_owned();
    m.seen.lock().unwrap().push(Seen {
        method: method.to_string(),
        path: path.clone(),
        query: uri.query().unwrap_or_default().to_owned(),
        auth: headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    let reply = m
        .replies
        .lock()
        .unwrap()
        .iter()
        .find(|(p, _)| *p == path)
        .cloned();
    match reply {
        Some((_, (status, body, headers))) => {
            let status = StatusCode::from_u16(status).unwrap();
            // With a content type of its own, a text goes out as it is instead of as JSON.
            let raw = headers.iter().any(|(k, _)| *k == "content-type");
            let mut res = match body {
                Value::String(text) if raw => (status, text).into_response(),
                body => (status, axum::Json(body)).into_response(),
            };
            for (k, v) in headers {
                res.headers_mut().insert(k, v.parse().unwrap());
            }
            res
        }
        None => (
            StatusCode::NOT_FOUND,
            axum::Json(json!({ "message": format!("no mock for {path}") })),
        )
            .into_response(),
    }
}

/// Starts a mock that answers `replies` by path; returns the context and what it saw.
pub async fn mock(replies: Vec<(&'static str, Reply)>) -> (Ctx, Arc<Mutex<Vec<Seen>>>) {
    let (ctx, seen, _) = mock_live(replies).await;
    (ctx, seen)
}

/// The same, with answers that can be changed while the test runs.
pub async fn mock_live(
    replies: Vec<(&'static str, Reply)>,
) -> (Ctx, Arc<Mutex<Vec<Seen>>>, Replies) {
    let m = Mock {
        seen: Arc::default(),
        replies: Arc::new(Mutex::new(replies)),
    };
    let (seen, live) = (m.seen.clone(), m.replies.clone());
    let app = Router::new().fallback(record).with_state(m);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut ctx = Ctx::local();
    ctx.base = Some(format!("http://{addr}"));
    (ctx, seen, live)
}

pub fn conn(provider: &str, config: Value, secrets: Value) -> Conn {
    let obj = |v: Value| -> Map<String, Value> { v.as_object().cloned().unwrap_or_default() };
    Conn {
        id: "c1".into(),
        org: "org1".into(),
        provider: providers::provider(provider).unwrap(),
        name: format!("Test {provider}"),
        owned: false,
        config: obj(config),
        secrets: obj(secrets),
        account: Map::new(),
        report_to: String::new(),
        key: String::new(),
    }
}

pub fn message(to: &str, template: Option<&str>, params: &[&str]) -> Outbound {
    Outbound::Message {
        to: to.into(),
        subject: "Hello".into(),
        body: "Hi there".into(),
        template: template.map(str::to_owned),
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        options: Box::default(),
    }
}

pub fn ok(body: Value) -> Reply {
    (200, body, vec![])
}

/// An answer that is not JSON.
pub fn text(status: u16, body: &str, kind: &'static str) -> Reply {
    (status, json!(body), vec![("content-type", kind)])
}

/// The Authorization header of a name and a password.
pub fn basic(user: &str, password: &str) -> String {
    use base64::Engine;
    let both = format!("{user}:{password}");
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(both)
    )
}

/// Tests a connection against a provider that answers like this: what the person reads, what was asked and the
/// connection after it.
pub async fn tested(
    provider: &str,
    config: Value,
    secrets: Value,
    replies: Vec<(&'static str, Reply)>,
) -> (Result<String, String>, Vec<Seen>, Conn) {
    let (ctx, seen) = mock(replies).await;
    let mut c = conn(provider, config, secrets);
    let said = adapters::test(&ctx, &mut c).await;
    let seen = seen.lock().unwrap().clone();
    (said, seen, c)
}

/// Sends through a connection whose provider answers like this: what became of it and what was asked.
pub async fn sent_through(
    c: &mut Conn,
    out: &Outbound,
    replies: Vec<(&'static str, Reply)>,
) -> (Result<adapters::Sent, String>, Vec<Seen>) {
    let (ctx, seen) = mock(replies).await;
    let sent = adapters::send(&ctx, c, out).await;
    let seen = seen.lock().unwrap().clone();
    (sent, seen)
}

#[tokio::test]
async fn whatsapp_cloud_sends_a_template_with_its_parameters() {
    let (ctx, seen) = mock(vec![(
        "/v27.0/111/messages",
        ok(json!({ "messages": [{ "id": "wamid.1" }] })),
    )])
    .await;
    let mut c = conn(
        "meta-whatsapp",
        json!({ "phone_number_id": "111" }),
        json!({ "access_token": "tok" }),
    );
    let sent = adapters::send(
        &ctx,
        &mut c,
        &message("98765 43210", Some("order_update"), &["Asha", "#42"]),
    )
    .await
    .unwrap();
    assert_eq!((sent.reference.as_str(), sent.status), ("wamid.1", "sent"));
    let s = seen.lock().unwrap()[0].clone();
    assert_eq!((s.method.as_str(), s.auth.as_str()), ("POST", "Bearer tok"));
    let body: Value = serde_json::from_str(&s.body).unwrap();
    assert_eq!(body["to"], "+919876543210");
    assert_eq!(body["template"]["name"], "order_update");
    assert_eq!(
        body["template"]["language"]["code"], "en",
        "the field default applies"
    );
    assert_eq!(
        body["template"]["components"][0]["parameters"][1]["text"],
        "#42"
    );
}

#[tokio::test]
async fn twilio_sends_sms_as_a_form_with_basic_auth() {
    let (ctx, seen) = mock(vec![(
        "/2010-04-01/Accounts/AC1/Messages.json",
        ok(json!({ "sid": "SM1" })),
    )])
    .await;
    let mut c = conn(
        "twilio-sms",
        json!({ "account_sid": "AC1", "from": "MGabc" }),
        json!({ "auth_token": "secret" }),
    );
    let sent = adapters::send(&ctx, &mut c, &message("+14155550100", None, &[]))
        .await
        .unwrap();
    assert_eq!(sent.reference, "SM1");
    let s = seen.lock().unwrap()[0].clone();
    assert_eq!(s.path, "/2010-04-01/Accounts/AC1/Messages.json");
    assert!(s.auth.starts_with("Basic "));
    assert!(
        s.body.contains("MessagingServiceSid=MGabc"),
        "an MG sender is a messaging service: {}",
        s.body
    );
    assert!(s.body.contains("To=%2B14155550100"));
}

#[tokio::test]
async fn provider_errors_come_back_in_the_providers_words() {
    let (ctx, _) = mock(vec![(
        "/2010-04-01/Accounts/AC1/Messages.json",
        (
            400,
            json!({ "code": 21211, "message": "The 'To' number is not valid." }),
            vec![],
        ),
    )])
    .await;
    let mut c = conn(
        "twilio-sms",
        json!({ "account_sid": "AC1", "from": "+14155550000" }),
        json!({ "auth_token": "secret" }),
    );
    let err = adapters::send(&ctx, &mut c, &message("+14155550100", None, &[]))
        .await
        .unwrap_err();
    assert!(err.contains("400") && err.contains("not valid"), "{err}");
}

#[tokio::test]
async fn aisensy_refusal_is_a_failure() {
    let (ctx, _) = mock(vec![(
        "/campaign/t1/api/v2",
        ok(json!({ "success": "false", "message": "Campaign not live" })),
    )])
    .await;
    let mut c = conn(
        "aisensy",
        json!({ "campaign_name": "welcome" }),
        json!({ "api_key": "k" }),
    );
    let err = adapters::send(&ctx, &mut c, &message("9876543210", None, &[]))
        .await
        .unwrap_err();
    assert!(err.contains("AiSensy"), "{err}");
}

#[tokio::test]
async fn sendgrid_reads_the_message_id_header() {
    let (ctx, seen) = mock(vec![(
        "/v3/mail/send",
        (202, Value::Null, vec![("x-message-id", "sg-1")]),
    )])
    .await;
    let mut c = conn(
        "sendgrid",
        json!({ "from_email": "hi@example.com", "from_name": "Example" }),
        json!({ "api_key": "SG.x" }),
    );
    let sent = adapters::send(&ctx, &mut c, &message("asha@example.com", None, &[]))
        .await
        .unwrap();
    assert_eq!(sent.reference, "sg-1");
    let body: Value = serde_json::from_str(&seen.lock().unwrap()[0].body).unwrap();
    assert_eq!(body["from"]["name"], "Example");
    assert_eq!(
        body["personalizations"][0]["to"][0]["email"],
        "asha@example.com"
    );
}

#[tokio::test]
async fn a_sending_only_resend_key_passes_the_test() {
    let (ctx, _) = mock(vec![(
        "/domains",
        (401, json!({ "name": "restricted_api_key" }), vec![]),
    )])
    .await;
    let mut c = conn(
        "resend",
        json!({ "from_email": "hi@example.com" }),
        json!({ "api_key": "re_x" }),
    );
    assert!(adapters::test(&ctx, &mut c).await.is_ok());
}

#[tokio::test]
async fn an_expiring_google_token_is_refreshed() {
    let (ctx, seen) = mock(vec![(
        "/token",
        ok(json!({ "access_token": "new", "expires_in": 3600 })),
    )])
    .await;
    let mut c = conn(
        "gmail",
        json!({ "client_id": "cid" }),
        json!({ "client_secret": "cs", "access_token": "old", "refresh_token": "r1", "expires_at": 1 }),
    );
    let (token, changed) = oauth::access_token(&ctx, &mut c).await.unwrap();
    assert_eq!((token.as_str(), changed), ("new", true));
    assert_eq!(
        c.secret("refresh_token"),
        "r1",
        "Google omits the refresh token on refresh; keep the old one"
    );
    let s = seen.lock().unwrap()[0].clone();
    assert!(
        s.body.contains("grant_type=refresh_token") && s.body.contains("client_id=cid"),
        "{}",
        s.body
    );
    assert!(s.query.is_empty());
}

#[tokio::test]
async fn a_fresh_token_is_used_without_a_call() {
    let (ctx, seen) = mock(vec![]).await;
    let far = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        + 3600;
    let mut c = conn(
        "gmail",
        json!({ "client_id": "cid" }),
        json!({ "access_token": "live", "expires_at": far }),
    );
    assert_eq!(
        oauth::access_token(&ctx, &mut c).await.unwrap(),
        ("live".to_owned(), false)
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_expired_token_without_refresh_asks_to_authorize_again() {
    let (ctx, _) = mock(vec![]).await;
    let mut c = conn(
        "gmail",
        json!({ "client_id": "cid" }),
        json!({ "access_token": "old", "expires_at": 1 }),
    );
    let err = oauth::access_token(&ctx, &mut c).await.unwrap_err();
    assert!(err.contains("Authorize"), "{err}");
}

#[tokio::test]
async fn slack_posts_to_the_channel_and_links_to_the_message() {
    let (ctx, seen) = mock(vec![
        (
            "/api/chat.postMessage",
            ok(json!({ "ok": true, "channel": "C123", "ts": "1700000000.000100" })),
        ),
        (
            "/api/chat.getPermalink",
            ok(json!({ "ok": true, "permalink": "https://acme.slack.com/archives/C123/p1700000000000100" })),
        ),
    ])
    .await;
    let mut c = conn("slack", json!({}), json!({ "bot_token": "xoxb-1" }));
    let sent = adapters::send(&ctx, &mut c, &message("#support", None, &[]))
        .await
        .unwrap();
    assert_eq!(
        (sent.reference.as_str(), sent.status),
        ("C123/1700000000.000100", "sent")
    );
    assert_eq!(
        sent.link.as_deref(),
        Some("https://acme.slack.com/archives/C123/p1700000000000100")
    );
    let s = seen.lock().unwrap().clone();
    assert_eq!(s[0].auth, "Bearer xoxb-1");
    assert!(
        s[0].body.contains("channel=%23support") && s[0].body.contains("text=Hello%0AHi+there"),
        "{}",
        s[0].body
    );
    assert!(
        s[1].body.contains("message_ts=1700000000.000100"),
        "{}",
        s[1].body
    );
}

#[tokio::test]
async fn slack_answers_in_a_thread_under_a_name_with_a_layout() {
    let posted = ok(json!({ "ok": true, "channel": "C1", "ts": "18.1" }));
    let (ctx, seen) = mock(vec![("/api/chat.postMessage", posted)]).await;
    let c = conn("slack", json!({}), json!({ "bot_token": "xoxb-1" }));
    let mut options = adapters::Options {
        thread: "17.1".into(),
        sender: "Deploys".into(),
        icon: ":rocket:".into(),
        layout: Some(json!([{ "type": "divider" }])),
        ..adapters::Options::default()
    };
    crate::slack::send(&ctx, &c, "C1", "", "Done", &options)
        .await
        .unwrap();
    options.icon = "https://acme.com/a.png".into();
    crate::slack::send(&ctx, &c, "C1", "", "Done", &options)
        .await
        .unwrap();
    let seen = seen.lock().unwrap();
    let posts: Vec<_> = seen
        .iter()
        .filter(|r| r.body.contains("text=Done"))
        .collect();
    for part in [
        "thread_ts=17.1",
        "username=Deploys",
        "icon_emoji=%3Arocket%3A",
        "divider",
    ] {
        assert!(posts[0].body.contains(part), "{}", posts[0].body);
    }
    assert!(posts[1].body.contains("icon_url=https"));
}

#[tokio::test]
async fn slack_uses_the_default_channel_and_explains_refusals() {
    let (ctx, seen) = mock(vec![(
        "/api/chat.postMessage",
        ok(json!({ "ok": false, "error": "not_in_channel" })),
    )])
    .await;
    let mut c = conn(
        "slack",
        json!({ "default_channel": "#alerts" }),
        json!({ "bot_token": "xoxb-1" }),
    );
    let err = adapters::send(&ctx, &mut c, &message("", None, &[]))
        .await
        .unwrap_err();
    assert!(err.contains("/invite"), "{err}");
    assert!(seen.lock().unwrap()[0].body.contains("channel=%23alerts"));

    let mut bare = conn("slack", json!({}), json!({ "bot_token": "xoxb-1" }));
    let err = adapters::send(&ctx, &mut bare, &message("", None, &[]))
        .await
        .unwrap_err();
    assert!(err.contains("default channel"), "{err}");
}

#[tokio::test]
async fn slack_test_names_the_workspace() {
    let (ctx, _) = mock(vec![(
        "/api/auth.test",
        ok(json!({ "ok": true, "team": "Acme", "user": "alerts-bot" })),
    )])
    .await;
    let mut c = conn("slack", json!({}), json!({ "bot_token": "xoxb-1" }));
    assert_eq!(
        adapters::test(&ctx, &mut c).await.unwrap(),
        "Posting to Acme as alerts-bot."
    );
    let (ctx, _) = mock(vec![(
        "/api/auth.test",
        ok(json!({ "ok": false, "error": "invalid_auth" })),
    )])
    .await;
    assert!(
        adapters::test(&ctx, &mut c)
            .await
            .unwrap_err()
            .contains("bot token")
    );
}

#[tokio::test]
async fn msg91_otp_asks_the_widget_to_send_a_code() {
    let (ctx, seen) = mock(vec![(
        "/api/v5/widget/sendOtp",
        ok(json!({ "type": "success", "message": "req-77" })),
    )])
    .await;
    let mut c = conn(
        "msg91-otp",
        json!({ "widget_id": "w1" }),
        json!({ "authkey": "k" }),
    );
    let sent = adapters::send(&ctx, &mut c, &message("98765 43210", None, &[]))
        .await
        .unwrap();
    assert_eq!((sent.reference.as_str(), sent.status), ("req-77", "sent"));
    let body: Value = serde_json::from_str(&seen.lock().unwrap()[0].body).unwrap();
    assert_eq!(
        body,
        json!({ "widgetId": "w1", "identifier": "919876543210" })
    );
}

#[tokio::test]
async fn msg91_otp_refusals_under_http_200_are_failures() {
    let (ctx, _) = mock(vec![
        (
            "/api/v5/widget/sendOtp",
            ok(json!({ "type": "error", "message": "Invalid widget", "code": "401" })),
        ),
        (
            "/api/v5/report/analytics/p/widget",
            ok(json!({ "status": "fail", "error": "Unauthorized" })),
        ),
    ])
    .await;
    let mut c = conn(
        "msg91-otp",
        json!({ "widget_id": "w1" }),
        json!({ "authkey": "k" }),
    );
    let err = adapters::send(&ctx, &mut c, &message("98765 43210", None, &[]))
        .await
        .unwrap_err();
    assert!(err.contains("Invalid widget"), "{err}");
    let err = adapters::test(&ctx, &mut c).await.unwrap_err();
    assert!(err.contains("Unauthorized"), "{err}");
}

#[tokio::test]
async fn an_html_body_is_sent_as_html() {
    let (ctx, seen) = mock(vec![("/emails", ok(json!({ "id": "re-1" })))]).await;
    let mut c = conn(
        "resend",
        json!({ "from_email": "hi@example.com" }),
        json!({ "api_key": "re_x" }),
    );
    let html = Outbound::Message {
        to: "asha@example.com".into(),
        subject: "Welcome".into(),
        body: "<p>Hi Asha</p>".into(),
        template: None,
        params: vec![],
        options: Box::default(),
    };
    adapters::send(&ctx, &mut c, &html).await.unwrap();
    adapters::send(&ctx, &mut c, &message("asha@example.com", None, &[]))
        .await
        .unwrap();
    let seen = seen.lock().unwrap().clone();
    let first: Value = serde_json::from_str(&seen[0].body).unwrap();
    let second: Value = serde_json::from_str(&seen[1].body).unwrap();
    assert_eq!(first["html"], "<p>Hi Asha</p>");
    assert!(first.get("text").is_none());
    assert_eq!(second["text"], "Hi there");
}
