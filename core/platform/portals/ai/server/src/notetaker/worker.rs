//! The capture worker: a separate service that opens a Google Meet link as a guest, records it and sends back what was
//! said. This file is the contract between the portal and that service, as a trait the rest of the Note Taker uses, an
//! HTTP implementation, and the signature both sides put on every request.
//!
//! Every request, in both directions, carries `x-dashapp-timestamp` (seconds) and `x-dashapp-signature`
//! (`sha256=<hex>`), the HMAC-SHA256, under the shared secret, of `<timestamp>.<METHOD>.<path>.<body>`. A request more
//! than five minutes old is refused. The address and the secret come from the portal's environment
//! (`MEETING_WORKER_URL`, `MEETING_WORKER_SECRET`): they belong to the platform's service, not to one organization.

use hmac::{Hmac, KeyInit, Mac};
use portal_engine::extension::BoxFuture;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use std::sync::Arc;
use std::time::Duration;

pub const URL_VAR: &str = "MEETING_WORKER_URL";
pub const SECRET_VAR: &str = "MEETING_WORKER_SECRET";
pub const TIMESTAMP: &str = "x-dashapp-timestamp";
pub const SIGNATURE: &str = "x-dashapp-signature";
/// The longest age of a signed request.
pub const WINDOW_SECONDS: i64 = 300;
const SECRET_MIN: usize = 24;
const WAIT: Duration = Duration::from_secs(20);

/// Why the worker could not do what was asked.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkerError {
    /// Its address or secret is not set up.
    NotConfigured,
    /// It did not answer.
    Unreachable(String),
    /// It does not know that session (any more).
    Gone,
    /// It said no, with its own code (`AT_CAPACITY`, `DISK_FULL`, `DUPLICATE`, `INVALID_REQUEST` …).
    Refused {
        code: String,
        message: String,
        status: u16,
    },
}

impl WorkerError {
    /// A reason to try again later rather than to fail the meeting.
    pub fn waits(&self) -> bool {
        match self {
            Self::NotConfigured | Self::Unreachable(_) => true,
            Self::Refused { code, .. } => code == "AT_CAPACITY" || code == "DISK_FULL",
            Self::Gone => false,
        }
    }

    /// What a person reads.
    pub fn text(&self) -> String {
        match self {
            Self::NotConfigured => "The meeting capture service is not set up.".into(),
            Self::Unreachable(why) => format!("The meeting capture service did not answer: {why}"),
            Self::Gone => "The meeting capture service lost this meeting.".into(),
            Self::Refused { code, message, .. } => match code.as_str() {
                "AT_CAPACITY" => "The meeting capture service is busy with other meetings.".into(),
                "DISK_FULL" => "The meeting capture service has no room to record.".into(),
                _ => message.clone(),
            },
        }
    }
}

/// What the portal asks the worker to do when it starts a session.
#[derive(Debug, Clone, PartialEq)]
pub struct StartRequest {
    /// `<meeting id>-<attempt>`: one per join attempt.
    pub id: String,
    pub org: String,
    pub meeting_url: String,
    pub display_name: String,
    pub language: String,
    pub max_minutes: i64,
    pub segment_seconds: i64,
    pub alone_minutes: i64,
    pub consent_message: String,
    /// How long the worker may keep a recorded part after transcribing it. 0: delete it at once.
    pub audio_retention_hours: i64,
    /// Where the worker posts its events (status changes and transcribed parts).
    pub callback: String,
}

impl StartRequest {
    fn body(&self) -> Value {
        json!({
            "id": self.id, "org": self.org, "meetingUrl": self.meeting_url, "displayName": self.display_name,
            "language": self.language, "maxMinutes": self.max_minutes, "segmentSeconds": self.segment_seconds,
            "aloneMinutes": self.alone_minutes, "consentMessage": self.consent_message,
            "audioRetentionHours": self.audio_retention_hours, "callback": self.callback,
        })
    }
}

/// Where a session stands, as the worker says it (also the body of its status callbacks).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    /// LAUNCHING, JOINING, WAITING_ADMISSION, IN_MEETING, LEFT or FAILED.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub reason_code: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub participants: Option<i64>,
    #[serde(default)]
    pub admitted_at: Option<String>,
    #[serde(default)]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub recorded_seconds: f64,
    /// How many parts the session has recorded so far (all of them once it is over).
    #[serde(default)]
    pub segments_total: i64,
}

/// What the Note Taker needs from the capture worker. The worker records and transcribes; it posts each transcribed
/// part to the portal's signed callback. `status` is the fallback when a callback was lost.
pub trait CaptureWorker: Send + Sync {
    fn start<'a>(
        &'a self,
        req: &'a StartRequest,
    ) -> BoxFuture<'a, Result<SessionView, WorkerError>>;
    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<SessionView, WorkerError>>;
    /// Leaves the meeting; answers the final view.
    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<SessionView, WorkerError>>;
    /// Drops the session with every file it still holds.
    fn forget<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<(), WorkerError>>;
    /// Deletes the audio of one recorded part.
    fn drop_audio<'a>(
        &'a self,
        session: &'a str,
        index: i64,
    ) -> BoxFuture<'a, Result<(), WorkerError>>;
    /// How many meetings it is in, and how many it can be in.
    fn health(&self) -> BoxFuture<'_, Result<Health, WorkerError>>;
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Health {
    pub active: u32,
    pub max: u32,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn mac(secret: &str, seconds: i64, method: &str, path: &str, body: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .unwrap_or_else(|_| unreachable!("HMAC takes a key of any length"));
    mac.update(format!("{seconds}.{method}.{path}.{body}").as_bytes());
    mac
}

/// The signature of a request: `sha256=<hex>`.
pub fn sign(secret: &str, seconds: i64, method: &str, path: &str, body: &str) -> String {
    format!(
        "sha256={}",
        hex(&mac(secret, seconds, method, path, body)
            .finalize()
            .into_bytes())
    )
}

/// Whether `given` is the signature of this request, made no more than [`WINDOW_SECONDS`] from `now`.
pub fn verify(
    secret: &str,
    seconds: i64,
    method: &str,
    path: &str,
    body: &str,
    given: &str,
    now: i64,
) -> bool {
    if secret.len() < SECRET_MIN || (now - seconds).abs() > WINDOW_SECONDS {
        return false;
    }
    given
        .strip_prefix("sha256=")
        .and_then(unhex)
        .is_some_and(|bytes| {
            mac(secret, seconds, method, path, body)
                .verify_slice(&bytes)
                .is_ok()
        })
}

/// The worker over HTTP, with the address and secret of the environment.
pub struct HttpWorker {
    base: String,
    secret: String,
    client: reqwest::Client,
}

impl HttpWorker {
    pub fn new(base: &str, secret: &str) -> Option<Self> {
        let base = base.trim().trim_end_matches('/');
        if base.is_empty() || secret.len() < SECRET_MIN {
            return None;
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(WAIT)
            .user_agent("DashApp-NoteTaker/1")
            .build()
            .ok()?;
        Some(Self {
            base: base.to_owned(),
            secret: secret.to_owned(),
            client,
        })
    }

    pub fn from_env() -> Option<Self> {
        let url = std::env::var(URL_VAR).ok()?;
        let secret = std::env::var(SECRET_VAR).ok()?;
        Self::new(&url, &secret)
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, WorkerError> {
        let text = body.map(|b| b.to_string()).unwrap_or_default();
        let seconds = crate::util::now_ms() / 1000;
        let signature = sign(&self.secret, seconds, method, path, &text);
        let verb = reqwest::Method::from_bytes(method.as_bytes())
            .unwrap_or_else(|_| unreachable!("the methods here are fixed"));
        let mut sent = self
            .client
            .request(verb, format!("{}{path}", self.base))
            .header(TIMESTAMP, seconds.to_string())
            .header(SIGNATURE, signature);
        if !text.is_empty() {
            sent = sent.header("content-type", "application/json").body(text);
        }
        let answer = sent.send().await.map_err(|e| {
            WorkerError::Unreachable(if e.is_timeout() {
                "it took too long".into()
            } else {
                "it could not be reached".into()
            })
        })?;
        let status = answer.status().as_u16();
        let text = answer
            .text()
            .await
            .map_err(|_| WorkerError::Unreachable("it stopped answering".into()))?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        match status {
            200..=299 => Ok(value),
            404 => Err(WorkerError::Gone),
            _ => Err(WorkerError::Refused {
                code: value["error"]["code"]
                    .as_str()
                    .unwrap_or("REFUSED")
                    .to_owned(),
                message: value["error"]["message"].as_str().map_or_else(
                    || format!("The meeting capture service answered {status}."),
                    str::to_owned,
                ),
                status,
            }),
        }
    }

    async fn view(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<SessionView, WorkerError> {
        let value = self.call(method, path, body).await?;
        serde_json::from_value(value)
            .map_err(|_| WorkerError::Unreachable("it answered something unreadable".into()))
    }
}

fn session_path(id: &str) -> String {
    format!("/sessions/{id}")
}

impl CaptureWorker for HttpWorker {
    fn start<'a>(
        &'a self,
        req: &'a StartRequest,
    ) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
        Box::pin(self.view("POST", "/sessions", Some(req.body())))
    }

    fn status<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
        Box::pin(async move { self.view("GET", &session_path(session), None).await })
    }

    fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
        Box::pin(async move {
            self.view(
                "POST",
                &format!("{}/leave", session_path(session)),
                Some(json!({})),
            )
            .await
        })
    }

    fn forget<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<(), WorkerError>> {
        Box::pin(async move {
            self.call("DELETE", &session_path(session), None).await?;
            Ok(())
        })
    }

    fn drop_audio<'a>(
        &'a self,
        session: &'a str,
        index: i64,
    ) -> BoxFuture<'a, Result<(), WorkerError>> {
        Box::pin(async move {
            let path = format!("{}/segments/{index}", session_path(session));
            self.call("DELETE", &path, None).await?;
            Ok(())
        })
    }

    fn health(&self) -> BoxFuture<'_, Result<Health, WorkerError>> {
        Box::pin(async move {
            let value = self.call("GET", "/health", None).await?;
            serde_json::from_value(value)
                .map_err(|_| WorkerError::Unreachable("it answered something unreadable".into()))
        })
    }
}

/// A worker that is not set up: every call says so.
struct Absent;

impl CaptureWorker for Absent {
    fn start<'a>(&'a self, _: &'a StartRequest) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
        Box::pin(async { Err(WorkerError::NotConfigured) })
    }
    fn status<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
        Box::pin(async { Err(WorkerError::NotConfigured) })
    }
    fn stop<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
        Box::pin(async { Err(WorkerError::NotConfigured) })
    }
    fn forget<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<(), WorkerError>> {
        Box::pin(async { Err(WorkerError::NotConfigured) })
    }
    fn drop_audio<'a>(&'a self, _: &'a str, _: i64) -> BoxFuture<'a, Result<(), WorkerError>> {
        Box::pin(async { Err(WorkerError::NotConfigured) })
    }
    fn health(&self) -> BoxFuture<'_, Result<Health, WorkerError>> {
        Box::pin(async { Err(WorkerError::NotConfigured) })
    }
}

/// Whether the worker's address and secret are set.
pub fn configured() -> bool {
    HttpWorker::from_env().is_some()
}

/// The worker to use now: the one of the environment, or one that says it is not set up.
pub fn open(records: &portal_engine::records::Records) -> Arc<dyn CaptureWorker> {
    #[cfg(test)]
    if let Some(fake) = fake::of(records) {
        return fake;
    }
    #[cfg(not(test))]
    let _ = records;
    match HttpWorker::from_env() {
        Some(w) => Arc::new(w),
        None => Arc::new(Absent),
    }
}

/// The secret that signs callbacks, when there is one.
#[cfg(not(test))]
pub fn secret() -> Option<String> {
    std::env::var(SECRET_VAR)
        .ok()
        .filter(|s| s.len() >= SECRET_MIN)
}

/// Tests sign with this one.
#[cfg(test)]
pub const TEST_SECRET: &str = "a-test-secret-of-at-least-24-chars";

#[cfg(test)]
pub fn secret() -> Option<String> {
    Some(TEST_SECRET.to_owned())
}

/// The address the worker posts its events to.
pub fn callback_for(org: &str) -> String {
    let origin = std::env::var("PUBLIC_ORIGIN").unwrap_or_else(|_| "http://localhost:9105".into());
    format!("{}{}", origin.trim_end_matches('/'), callback_path(org))
}

pub fn callback_path(org: &str) -> String {
    format!("/api/notetaker/worker/{org}/events")
}

#[cfg(test)]
pub mod fake {
    //! A worker that does what a test tells it to, one per test database.

    use super::*;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    #[derive(Default)]
    pub struct Fake {
        pub sessions: Mutex<HashMap<String, SessionView>>,
        pub started: Mutex<Vec<StartRequest>>,
        pub stopped: Mutex<Vec<String>>,
        pub forgotten: Mutex<Vec<String>>,
        pub dropped: Mutex<Vec<(String, i64)>>,
        /// What `start` answers instead of a session.
        pub refuse_start: Mutex<Option<WorkerError>>,
    }

    static FAKES: OnceLock<Mutex<HashMap<String, Arc<Fake>>>> = OnceLock::new();

    /// The fake of the test whose database this is.
    pub fn plug(records: &portal_engine::records::Records) -> Arc<Fake> {
        let all = FAKES.get_or_init(Mutex::default);
        all.lock()
            .unwrap()
            .entry(records.db.name().to_owned())
            .or_insert_with(|| Arc::new(Fake::default()))
            .clone()
    }

    pub fn of(records: &portal_engine::records::Records) -> Option<Arc<dyn CaptureWorker>> {
        let all = FAKES.get()?.lock().unwrap();
        let fake: Arc<Fake> = all.get(records.db.name())?.clone();
        Some(fake)
    }

    impl Fake {
        pub fn set(&self, session: &str, view: SessionView) {
            self.sessions
                .lock()
                .unwrap()
                .insert(session.to_owned(), view);
        }
    }

    impl CaptureWorker for Fake {
        fn start<'a>(
            &'a self,
            req: &'a StartRequest,
        ) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
            Box::pin(async move {
                if let Some(e) = self.refuse_start.lock().unwrap().clone() {
                    return Err(e);
                }
                self.started.lock().unwrap().push(req.clone());
                let view = SessionView {
                    state: "JOINING".into(),
                    ..SessionView::default()
                };
                self.set(&req.id, view.clone());
                Ok(view)
            })
        }

        fn status<'a>(
            &'a self,
            session: &'a str,
        ) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
            Box::pin(async move {
                self.sessions
                    .lock()
                    .unwrap()
                    .get(session)
                    .cloned()
                    .ok_or(WorkerError::Gone)
            })
        }

        fn stop<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<SessionView, WorkerError>> {
            Box::pin(async move {
                self.stopped.lock().unwrap().push(session.to_owned());
                let mut all = self.sessions.lock().unwrap();
                let view = all.get_mut(session).ok_or(WorkerError::Gone)?;
                view.state = "LEFT".into();
                view.reason_code = Some("LEAVE_REQUESTED".into());
                Ok(view.clone())
            })
        }

        fn forget<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<(), WorkerError>> {
            Box::pin(async move {
                self.forgotten.lock().unwrap().push(session.to_owned());
                Ok(())
            })
        }

        fn drop_audio<'a>(
            &'a self,
            session: &'a str,
            index: i64,
        ) -> BoxFuture<'a, Result<(), WorkerError>> {
            Box::pin(async move {
                self.dropped
                    .lock()
                    .unwrap()
                    .push((session.to_owned(), index));
                Ok(())
            })
        }

        fn health(&self) -> BoxFuture<'_, Result<Health, WorkerError>> {
            Box::pin(async move {
                let active = self.sessions.lock().unwrap().len();
                Ok(Health {
                    active: u32::try_from(active).unwrap(),
                    max: 4,
                })
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Bytes;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{any, delete, post};
    use std::sync::Mutex;

    const SECRET: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn signs_and_checks_requests() {
        let signed = sign(SECRET, 1_000, "POST", "/sessions", "{}");
        assert!(signed.starts_with("sha256="));
        let ok =
            |s: i64, m: &str, p: &str, b: &str, g: &str, n: i64| verify(SECRET, s, m, p, b, g, n);
        assert!(ok(1_000, "POST", "/sessions", "{}", &signed, 1_100));
        assert!(
            !ok(1_000, "POST", "/sessions", "{ }", &signed, 1_100),
            "body changed"
        );
        assert!(
            !ok(1_000, "GET", "/sessions", "{}", &signed, 1_100),
            "method changed"
        );
        assert!(
            !ok(1_000, "POST", "/other", "{}", &signed, 1_100),
            "path changed"
        );
        assert!(
            !ok(
                1_000,
                "POST",
                "/sessions",
                "{}",
                &signed,
                1_000 + WINDOW_SECONDS + 1
            ),
            "too old"
        );
        assert!(!ok(1_000, "POST", "/sessions", "{}", "sha256=zz", 1_000));
        assert!(!ok(1_000, "POST", "/sessions", "{}", "nothing", 1_000));
        assert!(
            !verify(
                "short",
                1_000,
                "POST",
                "/sessions",
                "{}",
                &sign("short", 1_000, "POST", "/sessions", "{}"),
                1_000
            ),
            "no weak secrets"
        );
        assert_eq!(unhex("0aff"), Some(vec![10, 255]));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("é"), None);
    }

    #[test]
    fn says_what_went_wrong_in_plain_words() {
        let refused = |code: &str| WorkerError::Refused {
            code: code.into(),
            message: "Nope.".into(),
            status: 400,
        };
        assert!(WorkerError::NotConfigured.waits() && WorkerError::Unreachable("x".into()).waits());
        assert!(refused("AT_CAPACITY").waits() && refused("DISK_FULL").waits());
        assert!(!refused("INVALID_REQUEST").waits() && !WorkerError::Gone.waits());
        assert_eq!(refused("INVALID_REQUEST").text(), "Nope.");
        assert!(refused("AT_CAPACITY").text().contains("busy"));
        assert!(refused("DISK_FULL").text().contains("no room"));
        assert!(WorkerError::NotConfigured.text().contains("not set up"));
        assert!(
            WorkerError::Unreachable("it took too long".into())
                .text()
                .contains("took too long")
        );
        assert!(WorkerError::Gone.text().contains("lost"));
        assert!(
            HttpWorker::new("", SECRET).is_none() && HttpWorker::new("http://w", "short").is_none()
        );
        assert_eq!(callback_path("acme"), "/api/notetaker/worker/acme/events");
        assert!(callback_for("acme").ends_with("/api/notetaker/worker/acme/events"));
    }

    type Seen = Arc<Mutex<Vec<(String, String, HeaderMap, String)>>>;

    /// A local stand-in for the worker, which writes down every request it gets.
    async fn serve() -> (String, Seen) {
        let seen: Seen = Arc::default();
        let log = |seen: Seen| {
            move |method: axum::http::Method,
                  uri: axum::http::Uri,
                  headers: HeaderMap,
                  body: Bytes| {
                let seen = seen.clone();
                async move {
                    let text = String::from_utf8_lossy(&body).into_owned();
                    seen.lock().unwrap().push((
                        method.to_string(),
                        uri.path().to_owned(),
                        headers,
                        text,
                    ));
                    match uri.path() {
                        "/sessions/gone" => (StatusCode::NOT_FOUND, "{}".to_owned()),
                        "/sessions/full" => (StatusCode::TOO_MANY_REQUESTS, r#"{"error":{"code":"AT_CAPACITY","message":"Full."}}"#.to_owned()),
                        "/sessions/odd" => (StatusCode::OK, "[1]".to_owned()),
                        "/sessions/plain" => (StatusCode::BAD_GATEWAY, "bad gateway".to_owned()),
                        _ => (StatusCode::OK, r#"{"state":"IN_MEETING","participants":3,"recordedSeconds":12.5,"segmentsTotal":2}"#.to_owned()),
                    }
                }
            }
        };
        let app = Router::new()
            .route("/sessions", post(log(seen.clone())))
            .route("/sessions/{id}", any(log(seen.clone())))
            .route("/sessions/{id}/leave", post(log(seen.clone())))
            .route("/sessions/{id}/segments/{index}", delete(log(seen.clone())));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{address}/"), seen)
    }

    fn request() -> StartRequest {
        StartRequest {
            id: "m1-1".into(),
            org: "acme".into(),
            meeting_url: "https://meet.google.com/abc-defg-hij".into(),
            display_name: "Note Taker".into(),
            language: "mixed".into(),
            max_minutes: 120,
            segment_seconds: 300,
            alone_minutes: 5,
            consent_message: "Hello".into(),
            audio_retention_hours: 0,
            callback: "https://ai.example.com/api/notetaker/worker/acme/events".into(),
        }
    }

    #[tokio::test]
    async fn talks_to_the_worker_with_signed_requests() {
        let (base, seen) = serve().await;
        let worker = HttpWorker::new(&base, SECRET).unwrap();
        let view = worker.start(&request()).await.unwrap();
        assert_eq!(
            (view.state.as_str(), view.participants, view.segments_total),
            ("IN_MEETING", Some(3), 2)
        );
        assert!((view.recorded_seconds - 12.5).abs() < f64::EPSILON);
        assert_eq!(worker.status("s1").await.unwrap().state, "IN_MEETING");
        assert_eq!(worker.stop("s1").await.unwrap().state, "IN_MEETING");
        worker.drop_audio("s1", 4).await.unwrap();
        worker.forget("s1").await.unwrap();

        let all = seen.lock().unwrap().clone();
        let shape: Vec<(&str, &str)> = all
            .iter()
            .map(|(m, p, _, _)| (m.as_str(), p.as_str()))
            .collect();
        assert_eq!(
            shape,
            vec![
                ("POST", "/sessions"),
                ("GET", "/sessions/s1"),
                ("POST", "/sessions/s1/leave"),
                ("DELETE", "/sessions/s1/segments/4"),
                ("DELETE", "/sessions/s1"),
            ]
        );
        for (method, path, headers, body) in &all {
            let seconds: i64 = headers[TIMESTAMP].to_str().unwrap().parse().unwrap();
            let given = headers[SIGNATURE].to_str().unwrap();
            assert!(
                verify(SECRET, seconds, method, path, body, given, seconds),
                "{method} {path}"
            );
        }
        let started: Value = serde_json::from_str(&all[0].3).unwrap();
        assert_eq!(
            started["meetingUrl"],
            "https://meet.google.com/abc-defg-hij"
        );
        assert_eq!(started["consentMessage"], "Hello");
        assert_eq!(started["audioRetentionHours"], 0);
    }

    #[tokio::test]
    async fn tells_what_the_worker_refused() {
        let (base, _) = serve().await;
        let worker = HttpWorker::new(&base, SECRET).unwrap();
        assert_eq!(worker.status("gone").await, Err(WorkerError::Gone));
        let full = worker.status("full").await.unwrap_err();
        assert!(full.waits() && full.text().contains("busy"), "{full:?}");
        let odd = worker.status("odd").await.unwrap_err();
        assert!(matches!(odd, WorkerError::Unreachable(_)), "{odd:?}");
        let plain = worker.status("plain").await.unwrap_err();
        assert!(plain.text().contains("answered 502"), "{plain:?}");
        let away = HttpWorker::new("http://127.0.0.1:1", SECRET).unwrap();
        assert!(matches!(
            away.status("x").await,
            Err(WorkerError::Unreachable(_))
        ));
    }
}
