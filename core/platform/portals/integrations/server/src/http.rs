//! The outbound HTTP client. Tests point every provider URL at a local mock server with `base`.
//!
//! Every call made inside [`traced`] is noted: method, host, path, answer and time, never a header or a body. The
//! notes become the connection's request log, and tell whether a failed send may be tried again.
//!
//! Some addresses are typed by people (a self-hosted GitLab, a bucket's endpoint, a mail server), so every address
//! must be on the open internet: names are checked each time one is looked up, numbers before the call, and both
//! again for a redirect. Nobody can make this server read a machine of the platform.

use portal_engine::net::public_ip;
use serde::Serialize;
use serde_json::Value;
use std::cell::RefCell;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

/// One call to a provider, as it ended.
#[derive(Debug, Clone, Default)]
pub struct Call {
    pub method: String,
    pub host: String,
    pub path: String,
    /// The HTTP (or SMTP) status, when there was an answer.
    pub status: Option<u16>,
    pub millis: u64,
    /// Why there was no answer.
    pub error: Option<String>,
    /// The connection was never made, so nothing was sent.
    pub unreached: bool,
    /// The address is none this server calls, however often it is asked.
    pub never: bool,
    /// Asking twice does no harm: a read, a token, or a call with an idempotency key.
    pub safe: bool,
    /// The provider said no because it is busy.
    pub busy: bool,
    /// How long the provider asks to wait, in seconds.
    pub wait: Option<u64>,
}

impl Call {
    /// Is it certain that the provider did not take it?
    fn refused(&self) -> bool {
        self.unreached
            || self.busy
            || self.status.is_some_and(|s| (400..500).contains(&s))
            || (self.status == Some(503) && self.wait.is_some())
    }

    /// May the same call work in a while?
    fn temporary(&self) -> bool {
        !self.never
            && (self.unreached
                || self.busy
                || self.status == Some(429)
                || (self.status == Some(503) && self.wait.is_some())
                || (self.safe && self.status.is_none_or(|s| s >= 500)))
    }
}

/// After a failed send: `Some(seconds the provider asked to wait)` when the last call failed for a while only and no
/// call before it may have been taken. Anything unsure is `None`: nothing is ever sent twice.
pub fn may_retry(calls: &[Call]) -> Option<u64> {
    let last = calls.last()?;
    let unsure = calls.iter().any(|c| !c.safe && !c.refused());
    (last.temporary() && !unsure).then(|| last.wait.unwrap_or(0))
}

tokio::task_local! {
    static CALLS: RefCell<Vec<Call>>;
}

/// Runs `f` and returns what it called.
pub async fn traced<F: Future>(f: F) -> (F::Output, Vec<Call>) {
    CALLS
        .scope(RefCell::new(Vec::new()), async {
            let out = f.await;
            (out, CALLS.with(|c| c.take()))
        })
        .await
}

pub fn note(call: Call) {
    let _ = CALLS.try_with(|c| c.borrow_mut().push(call));
}

/// The provider refused the last call because it is busy, and said so in the body only.
pub fn note_busy() {
    let _ = CALLS.try_with(|c| {
        if let Some(last) = c.borrow_mut().last_mut() {
            last.busy = true;
        }
    });
}

/// Meta answers 400 when an app or a number sends too fast.
const META_BUSY: [i64; 6] = [4, 80007, 130_429, 131_048, 131_056, 133_016];

/// The address is a machine of the platform, or of nobody.
#[derive(Debug)]
struct Inside(String);

impl std::fmt::Display for Inside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is not on the open internet", self.0)
    }
}

impl std::error::Error for Inside {}

/// An address written as a number that leads inside.
fn inside(url: &url::Url) -> Option<Inside> {
    let ip: IpAddr = match url.host()? {
        url::Host::Domain(_) => return None,
        url::Host::Ipv4(ip) => ip.into(),
        url::Host::Ipv6(ip) => ip.into(),
    };
    (!public_ip(ip)).then(|| Inside(ip.to_string()))
}

/// Where a name leads: nowhere unless every address it has is public.
async fn look_up(
    host: &str,
    port: u16,
) -> Result<Vec<SocketAddr>, Box<dyn std::error::Error + Send + Sync>> {
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await?.collect();
    if found.iter().all(|a| public_ip(a.ip())) {
        Ok(found)
    } else {
        Err(Box::new(Inside(host.to_owned())))
    }
}

struct PublicNames;

impl reqwest::dns::Resolve for PublicNames {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let found = look_up(name.as_str(), 0).await?;
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Why a call brought no answer, in words for people. The address may hold a key, so it is never in them.
#[derive(Debug)]
pub struct Failed {
    text: String,
    /// The connection was never made, and may be in a while.
    unreached: bool,
    never: bool,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl Failed {
    /// Was the connection never made, so that nothing went out?
    pub fn not_sent(&self) -> bool {
        self.unreached
    }
}

impl From<&Inside> for Failed {
    fn from(e: &Inside) -> Self {
        Self {
            text: e.to_string(),
            unreached: true,
            never: true,
        }
    }
}

impl From<&reqwest::Error> for Failed {
    fn from(e: &reqwest::Error) -> Self {
        let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(e);
        while let Some(c) = cause {
            if let Some(i) = c.downcast_ref::<Inside>() {
                return i.into();
            }
            cause = c.source();
        }
        let text = if e.is_timeout() {
            "no answer in time"
        } else if e.is_connect() {
            "the address could not be reached"
        } else if e.is_builder() {
            "the address or a key has characters that cannot be sent"
        } else {
            "the connection broke off"
        };
        Self {
            text: text.into(),
            unreached: e.is_connect(),
            never: false,
        }
    }
}

/// The client, and whether it keeps to the open internet.
#[derive(Clone)]
pub struct Client(reqwest::Client, bool);

macro_rules! verbs {
    ($($name:ident $method:ident),*) => {
        $(pub fn $name(&self, url: impl reqwest::IntoUrl) -> Req {
            self.request(reqwest::Method::$method, url)
        })*
    };
}

impl Client {
    pub fn request(&self, method: reqwest::Method, url: impl reqwest::IntoUrl) -> Req {
        Req(self.0.request(method, url), self.1)
    }

    verbs!(get GET, post POST, put PUT, patch PATCH, delete DELETE, head HEAD);
}

/// A request being built: `reqwest::RequestBuilder`, noted when it is sent.
pub struct Req(reqwest::RequestBuilder, bool);

impl Req {
    pub fn header(self, name: impl AsRef<str>, value: impl AsRef<[u8]>) -> Self {
        Self(self.0.header(name.as_ref(), value.as_ref()), self.1)
    }

    pub fn bearer_auth(self, token: impl std::fmt::Display) -> Self {
        Self(self.0.bearer_auth(token), self.1)
    }

    pub fn basic_auth(
        self,
        user: impl std::fmt::Display,
        password: Option<impl std::fmt::Display>,
    ) -> Self {
        Self(self.0.basic_auth(user, password), self.1)
    }

    pub fn json<T: Serialize + ?Sized>(self, body: &T) -> Self {
        Self(self.0.json(body), self.1)
    }

    pub fn form<T: Serialize + ?Sized>(self, body: &T) -> Self {
        Self(self.0.form(body), self.1)
    }

    pub fn query<T: Serialize + ?Sized>(self, q: &T) -> Self {
        Self(self.0.query(q), self.1)
    }

    pub fn body(self, body: impl Into<reqwest::Body>) -> Self {
        Self(self.0.body(body), self.1)
    }

    pub fn timeout(self, d: Duration) -> Self {
        Self(self.0.timeout(d), self.1)
    }

    pub async fn send(self) -> Result<reqwest::Response, Failed> {
        let (client, built) = self.0.build_split();
        let req = built.map_err(|e| Failed::from(&e))?;
        let path = req.url().path().to_owned();
        let mut call = Call {
            method: req.method().to_string(),
            host: req.url().host_str().unwrap_or_default().to_owned(),
            safe: matches!(*req.method(), reqwest::Method::GET | reqwest::Method::HEAD)
                || req.headers().contains_key("idempotency-key")
                || path.to_lowercase().trim_end_matches('/').ends_with("token"),
            path,
            ..Call::default()
        };
        let started = Instant::now();
        let res = match inside(req.url()).filter(|_| self.1) {
            Some(e) => Err(Failed::from(&e)),
            None => client.execute(req).await.map_err(|e| Failed::from(&e)),
        };
        call.millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match &res {
            Ok(r) => {
                call.status = Some(r.status().as_u16());
                call.wait = r
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse().ok());
            }
            Err(e) => {
                call.unreached = e.unreached;
                call.never = e.never;
                call.error = Some(e.text.clone());
            }
        }
        note(call);
        res
    }
}

#[derive(Clone)]
pub struct Ctx {
    pub http: Client,
    /// Replaces scheme, host and port of every provider URL (tests only).
    pub base: Option<String>,
}

impl Ctx {
    /// Calls the open internet only.
    pub fn new() -> Self {
        let client = Self::client()
            .no_proxy()
            .dns_resolver(std::sync::Arc::new(PublicNames))
            .redirect(reqwest::redirect::Policy::custom(|to| {
                if let Some(e) = inside(to.url()) {
                    to.error(e)
                } else if to.previous().len() > 5 {
                    to.stop()
                } else {
                    to.follow()
                }
            }));
        Self::with(client, true)
    }

    /// A provider call with a bearer token and an optional JSON body: `Null` for 204, else the JSON answer or the
    /// provider's error, named `name`.
    pub async fn bearer_json(
        &self,
        method: reqwest::Method,
        url: &str,
        token: &str,
        body: Option<Value>,
        name: &str,
    ) -> Result<Value, String> {
        let mut req = self.http.request(method, self.url(url)).bearer_auth(token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await.map_err(|e| e.to_string())?;
        if res.status().as_u16() == 204 {
            return Ok(Value::Null);
        }
        json_or_error(res).await.map_err(|e| format!("{name}: {e}"))
    }

    /// Calls this machine and its network too: development, and tests.
    pub fn local() -> Self {
        Self::with(Self::client(), false)
    }

    fn client() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .user_agent("dashapp-integrations/1.0 (+https://dashapp.cloud)")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
    }

    fn with(client: reqwest::ClientBuilder, public: bool) -> Self {
        Self {
            http: Client(client.build().expect("HTTP client"), public),
            base: None,
        }
    }

    /// Where a server that does not speak HTTP is, checked like every other address. IPv4 first: not every host of
    /// ours has IPv6.
    pub async fn address(&self, host: &str, port: u16) -> Result<SocketAddr, String> {
        let found = if self.http.1 {
            look_up(host, port).await
        } else {
            tokio::net::lookup_host((host, port))
                .await
                .map(Iterator::collect)
                .map_err(Into::into)
        };
        let mut found = match found {
            Ok(found) => found,
            Err(e) => {
                let never = e.is::<Inside>();
                let text = if never {
                    e.to_string()
                } else {
                    format!("there is no server called {host}")
                };
                note(Call {
                    method: "DNS".into(),
                    host: host.to_owned(),
                    error: Some(text.clone()),
                    unreached: true,
                    never,
                    ..Call::default()
                });
                return Err(text);
            }
        };
        found.sort_by_key(SocketAddr::is_ipv6);
        found
            .first()
            .copied()
            .ok_or_else(|| format!("there is no server called {host}"))
    }

    pub fn url(&self, u: &str) -> String {
        match (&self.base, url::Url::parse(u)) {
            (Some(base), Ok(parsed)) => {
                let tail = &u[parsed.origin().ascii_serialization().len()..];
                format!("{}{tail}", base.trim_end_matches('/'))
            }
            _ => u.to_owned(),
        }
    }
}

/// The JSON body of a successful response, or the provider's own error message.
pub async fn json_or_error(res: reqwest::Response) -> Result<Value, String> {
    let status = res.status();
    let text = res.text().await.map_err(|e| Failed::from(&e).text)?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status.is_success() && text.trim_start().starts_with('<') {
        // A wrong address often serves a web app, which answers everything with 200.
        return Err("the answer is a web page, not the provider's API: check the address".into());
    }
    if status.is_success() {
        return Ok(if body.is_null() && !text.is_empty() {
            Value::String(text)
        } else {
            body
        });
    }
    if status.as_u16() == 400 && META_BUSY.iter().any(|c| body["error"]["code"] == *c) {
        note_busy();
    }
    Err(format!(
        "{} {}",
        status.as_u16(),
        provider_message(&body).unwrap_or_else(|| truncate(&text, 300))
    ))
}

pub fn provider_message(body: &Value) -> Option<String> {
    let pick = |v: &Value| -> Option<String> {
        match v {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Object(o) => [
                "message",
                "error_description",
                "detail",
                "title",
                "error_message",
                "description",
            ]
            .iter()
            .find_map(|k| o.get(*k).and_then(Value::as_str).map(str::to_owned)),
            Value::Array(a) => a
                .first()
                .and_then(|x| x.get("message").and_then(Value::as_str).map(str::to_owned)),
            _ => None,
        }
    };
    [
        "error",
        "errors",
        "message",
        "error_description",
        "detail",
        "errorMessage",
        "msg",
    ]
    .iter()
    .find_map(|k| body.get(*k).and_then(pick))
    .or_else(|| pick(body))
}

pub fn truncate(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if t.len() < s.len() {
        format!("{t}…")
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tries_again_only_what_surely_did_not_go_out() {
        let call = |safe: bool, status: Option<u16>, wait: Option<u64>| Call {
            safe,
            status,
            wait,
            ..Call::default()
        };
        assert_eq!(may_retry(&[]), None);
        assert_eq!(may_retry(&[call(false, Some(429), Some(7))]), Some(7));
        assert_eq!(may_retry(&[call(false, Some(400), None)]), None);
        // No answer, or a broken one: it may have gone out.
        assert_eq!(may_retry(&[call(false, None, None)]), None);
        assert_eq!(may_retry(&[call(false, Some(500), None)]), None);
        assert_eq!(may_retry(&[call(false, Some(503), None)]), None);
        assert_eq!(may_retry(&[call(false, Some(503), Some(1))]), Some(1));
        // With an idempotency key, or before anything was sent, asking again is harmless.
        assert_eq!(may_retry(&[call(true, None, None)]), Some(0));
        assert_eq!(may_retry(&[call(true, Some(502), None)]), Some(0));
        // One step went through before the failure.
        assert_eq!(
            may_retry(&[call(false, Some(200), None), call(false, Some(429), None)]),
            None
        );
        let unreached = Call {
            unreached: true,
            ..Call::default()
        };
        assert_eq!(may_retry(&[unreached]), Some(0));
        let busy = Call {
            busy: true,
            status: Some(200),
            ..Call::default()
        };
        assert_eq!(may_retry(&[busy]), Some(0));
    }

    /// What a person types leads to the open internet or nowhere, by name, by number and by redirect.
    #[tokio::test]
    async fn never_calls_the_platforms_own_machines() {
        let ctx = Ctx::new();
        for host in [
            "127.0.0.1:27117",
            "[::1]:27117",
            "169.254.169.254",
            "localhost:27117",
        ] {
            let (got, calls) = traced(ctx.http.get(format!("http://{host}/")).send()).await;
            let why = got.unwrap_err().to_string();
            assert!(
                why.ends_with("is not on the open internet"),
                "{host}: {why}"
            );
            assert_eq!(calls[0].error.as_deref(), Some(why.as_str()));
            assert_eq!(may_retry(&calls), None, "{host} stays where it is");
        }
        let at = |u: &str| inside(&url::Url::parse(u).unwrap()).map(|e| e.to_string());
        assert_eq!(
            at("http://10.0.0.8/x").as_deref(),
            Some("10.0.0.8 is not on the open internet")
        );
        assert!(at("https://8.8.8.8/").is_none() && at("https://example.com/").is_none());
        assert_eq!(ctx.address("8.8.8.8", 25).await.unwrap().port(), 25);
        assert!(ctx.address("10.0.0.8", 25).await.is_err());
        assert!(Ctx::local().address("127.0.0.1", 25).await.is_ok());
    }

    /// A server that takes the call and then says `bytes`, or nothing at all.
    async fn server(bytes: Option<&'static str>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/?key=hunter2", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 1024];
            let _ = socket.read(&mut buf).await;
            match bytes {
                Some(b) => socket.write_all(b.as_bytes()).await.unwrap(),
                None => tokio::time::sleep(Duration::from_secs(30)).await,
            }
        });
        at
    }

    #[tokio::test]
    async fn says_why_there_was_no_answer_without_the_address() {
        let ctx = Ctx::local();
        let wait = Duration::from_millis(200);
        let ask = |url: String| traced(ctx.http.post(url).timeout(wait).send());
        let (got, calls) = ask(server(None).await).await;
        assert_eq!(got.unwrap_err().to_string(), "no answer in time");
        assert_eq!(may_retry(&calls), None, "it may have gone out");
        let (got, _) = ask(server(Some("nonsense\r\n\r\n")).await).await;
        assert_eq!(got.unwrap_err().to_string(), "the connection broke off");
        // Nobody listens on the port of a server that is gone.
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/", gone.local_addr().unwrap());
        drop(gone);
        let (got, calls) = traced(ctx.http.post(at).send()).await;
        assert_eq!(
            got.unwrap_err().to_string(),
            "the address could not be reached"
        );
        assert_eq!(may_retry(&calls), Some(0), "nothing was sent");
        let odd = ctx.http.get("http://127.0.0.1/").header("x-key", "a\nb");
        let why = odd.send().await.unwrap_err().to_string();
        assert!(why.contains("cannot be sent"), "{why}");
        // Half an answer is none, and the key in the address stays out of it.
        let half = "HTTP/1.1 200 OK\r\ncontent-length: 90\r\n\r\n{\"id\":";
        let res = ctx.http.get(server(Some(half)).await).send().await.unwrap();
        let why = json_or_error(res).await.unwrap_err();
        assert_eq!(why, "the connection broke off");
    }

    #[test]
    fn rewrites_hosts_and_reads_errors() {
        let ctx = Ctx {
            base: Some("http://127.0.0.1:9".into()),
            ..Ctx::local()
        };
        assert_eq!(
            ctx.url("https://api.twilio.com/2010-04-01/Accounts/AC1.json?x=1"),
            "http://127.0.0.1:9/2010-04-01/Accounts/AC1.json?x=1"
        );
        assert_eq!(Ctx::new().url("https://a.b/c"), "https://a.b/c");
        assert_eq!(
            provider_message(&json!({ "error": { "message": "Invalid token" } })).unwrap(),
            "Invalid token"
        );
        assert_eq!(
            provider_message(&json!({ "errors": [{ "message": "bad from" }] })).unwrap(),
            "bad from"
        );
        assert_eq!(
            provider_message(&json!({ "message": "nope" })).unwrap(),
            "nope"
        );
        assert_eq!(
            provider_message(&json!({ "error": "invalid_grant", "error_description": "expired" }))
                .unwrap(),
            "invalid_grant"
        );
    }
}
