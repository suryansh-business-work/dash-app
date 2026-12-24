//! A portal under test, for the engine's own integration tests and for portal crates with an extension
//! (`portal-engine = { …, features = ["testing"] }` in their dev-dependencies). It runs against a real MongoDB
//! (`TEST_MONGODB_URI`, default the local replica set), each harness in its own database, dropped by [`Harness::drop`].
//! Events go through `events::handle`, without RabbitMQ. [`Harness::mcp`] is an MCP client of the portal's tools.

use crate::cache::{Cache, Memory, Store};
use crate::config::Config;
use crate::def::PortalDef;
use crate::events::{self, Envelope, EventStatus};
use crate::extension::Extension;
use crate::http::AppState;
use crate::records::Records;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use futures::TryStreamExt;
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use mongodb::bson::{Document, doc};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};
use tower::ServiceExt;

// A throwaway Ed25519 key pair used only by tests (generated with openssl genpkey -algorithm ed25519).
pub const PRIVATE: &str = "-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEIAMX1HJTrm16I7I3LRxumyR4tRs9rv8kjp+PY1FZQF58\n-----END PRIVATE KEY-----\n";
pub const PUBLIC: &str = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAuBgrLhLm65/wR4C37a1WXXdPjPZrAUBOnl/ip0GNd2w=\n-----END PUBLIC KEY-----\n";

/// A JWT signed with the test key.
pub fn token(claims: Value) -> String {
    encode(
        &Header::new(Algorithm::EdDSA),
        &claims,
        &EncodingKey::from_ed_pem(PRIVATE.as_bytes()).expect("test key"),
    )
    .expect("signing")
}

/// The `dashapp_sso` cookie value of a signed-in person for ten minutes.
pub fn sso(email: &str, admin: bool) -> String {
    let now = jsonwebtoken::get_current_timestamp();
    token(json!({
        "sub": email, "email": email, "name": "Tester", "adm": admin,
        "iss": crate::auth::ISSUER, "aud": crate::auth::AUDIENCE, "iat": now, "exp": now + 600
    }))
}

pub fn mongodb_uri() -> String {
    std::env::var("TEST_MONGODB_URI").unwrap_or_else(|_| {
        "mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true".into()
    })
}

/// The text of an answer without its random ids. Ask this one whether some digits leaked: an id can have any four digits
/// in it by chance.
pub fn said(answer: &Value) -> String {
    let text = answer.to_string();
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(|c: char| !c.is_ascii_hexdigit()) {
        let id = word.trim_end_matches(|c: char| !c.is_ascii_hexdigit());
        out += if id.len() >= 24 {
            &word[id.len()..]
        } else {
            word
        };
    }
    out
}

/// `superadmin.org.upserted` for organization `slug`.
pub fn org_event(slug: &str, version: i64, name: &str) -> Envelope {
    Envelope::new(
        "superadmin.org.upserted",
        "superadmin",
        slug,
        "root@dashapp.cloud",
        0,
        json!({
            "slug": slug, "name": name, "status": "active", "version": version,
            "logo": { "mime": "image/png", "data": "iVBORw0KGgo=" }
        }),
    )
}

/// `superadmin.member.upserted`: `email` joins `org` with `role` and `portals`.
pub fn member_event(
    org: &str,
    email: &str,
    role: &str,
    portals: &[&str],
    version: i64,
) -> Envelope {
    Envelope::new(
        "superadmin.member.upserted",
        "superadmin",
        org,
        "root@dashapp.cloud",
        0,
        json!({ "org": org, "email": email, "role": role, "portals": portals, "version": version }),
    )
}

/// The definitions of this repository's portals, as the portals themselves would tell them
/// (`<portal>.definition.snapshot`). Read from disk when a test asks.
pub fn definition_events() -> Vec<Envelope> {
    let apps = &crate::catalog::catalog().apps;
    apps.iter().map(|a| definition_event(&a.id)).collect()
}

/// [`definition_events`] of one portal.
pub fn definition_event(portal: &str) -> Envelope {
    let path = format!(
        "{}/../portals/{portal}/portal.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let json = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let def = PortalDef::parse(&json).unwrap_or_else(|e| panic!("{portal}: {e}"));
    crate::definitions::snapshot(&def, mongodb::bson::DateTime::now().timestamp_millis())
}

pub struct Harness {
    pub app: Router,
    pub records: Records,
    /// What the routes and MCP tools get (`app` is built from it).
    pub state: AppState,
}

impl Harness {
    /// The portal of `def`: `sso` signs in with cookies (else every request is the development admin and the
    /// organization "demo" exists); `events_on` queues events in `_outbox`.
    pub async fn new(def: &str, sso: bool, events_on: bool) -> Self {
        Self::with_ext(def, sso, events_on, None).await
    }

    pub async fn with_ext(
        def: &str,
        sso: bool,
        events_on: bool,
        ext: Option<Arc<dyn Extension>>,
    ) -> Self {
        // `TEST_CACHE=1` runs any portal's tests with the response cache on: nothing may change.
        let store = std::env::var("TEST_CACHE").is_ok_and(|v| v == "1");
        let store = store.then(|| Arc::new(Memory::default()) as Arc<dyn Store>);
        Self::build(def, sso, events_on, ext, store).await
    }

    /// [`Harness::with_ext`] with the response cache on, its answers in `store`.
    pub async fn cached(
        def: &str,
        sso: bool,
        events_on: bool,
        ext: Option<Arc<dyn Extension>>,
        store: Arc<dyn Store>,
    ) -> Self {
        Self::build(def, sso, events_on, ext, Some(store)).await
    }

    async fn build(
        def: &str,
        sso: bool,
        events_on: bool,
        ext: Option<Arc<dyn Extension>>,
        store: Option<Arc<dyn Store>>,
    ) -> Self {
        let def = PortalDef::parse(def).expect("definition");
        let db = format!("it_{}_{}", def.id, uuid::Uuid::new_v4().simple());
        let mut cfg = Config::for_tests(&def.id, &mongodb_uri(), &db);
        if sso {
            cfg.dev_user = None;
            cfg.sso_public_key = Some(PUBLIC.as_bytes().to_vec());
        }
        if events_on {
            cfg.amqp_url = Some("amqp://unused".into());
        }
        let cache = store.map_or_else(Cache::default, |s| Cache::with_store(s, &db, &def));
        let forever = std::future::pending::<()>();
        let (records, auth) = crate::connect_with(def, &cfg, ext, forever, cache)
            .await
            .expect("connect");
        let records = records.expect("records");
        // Nobody answers as Integrations here unless a test does, so do not wait long for it.
        records
            .lookup_state
            .status_wait_ms
            .store(20, std::sync::atomic::Ordering::Relaxed);
        let state = AppState {
            records: records.clone(),
            cfg: Arc::new(cfg),
            auth,
            status: Arc::new(EventStatus::default()),
            limiter: Arc::new(crate::ratelimit::RateLimiter::default()),
        };
        let app = crate::app(state.clone());
        Self {
            app,
            records,
            state,
        }
    }

    /// An MCP client of this portal's tools (the engine's and the extension's) as the operator, over an in-memory
    /// connection: initialized, without HTTP or the bearer token.
    pub async fn mcp(&self) -> McpClient {
        self.mcp_for(crate::mcp_access::Caller::Operator).await
    }

    /// [`Harness::mcp`] as the AI app of `email` in `org`, allowed to change data when `write`. The person must be a
    /// member there (`member_event`) and the organization's MCP settings must let them.
    pub async fn mcp_as(&self, org: &str, email: &str, write: bool) -> McpClient {
        let grant = crate::mcp_access::Grant {
            id: "harness".into(),
            org: org.into(),
            email: email.into(),
            name: "Tester".into(),
            client: "Harness".into(),
            portals: vec![self.records.def.id.clone()],
            write,
            hash: None,
            expires_at: i64::MAX,
            revoked: false,
            version: 1,
        };
        let person = crate::mcp_access::person(&self.state, &grant)
            .await
            .expect("this person may use MCP here");
        self.mcp_for(crate::mcp_access::Caller::Person(Arc::new(person)))
            .await
    }

    async fn mcp_for(&self, caller: crate::mcp_access::Caller) -> McpClient {
        let mcp = crate::mcp::PortalMcp::new(self.state.clone())
            .expect("MCP tools")
            .for_caller(caller);
        let (client, server) = tokio::io::duplex(1 << 20);
        tokio::spawn(async move {
            if let Ok(running) = rmcp::serve_server(mcp, server).await {
                let _ = running.waiting().await;
            }
        });
        let (read, write) = tokio::io::split(client);
        let mut c = McpClient {
            lines: BufReader::new(read).lines(),
            write,
            next_id: 0,
        };
        let init = c
            .request(
                "initialize",
                json!({ "protocolVersion": "2025-11-25", "capabilities": {},
                    "clientInfo": { "name": "harness", "version": "1" } }),
            )
            .await;
        assert!(init.get("result").is_some(), "initialize: {init}");
        c.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await;
        c
    }

    /// One request; writes carry `x-portal-request: 1`. `cookie` is an [`sso`] value.
    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
    ) -> (StatusCode, Value) {
        self.call_with(method, path, body, cookie, &[]).await
    }

    /// [`Harness::call`] with more request headers (`x-real-ip`, `origin`, …).
    pub async fn call_with(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method.clone()).uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        if method != Method::GET {
            req = req
                .header("x-portal-request", "1")
                .header("content-type", "application/json");
        }
        if let Some(c) = cookie {
            req = req.header("cookie", format!("{}={c}", crate::auth::COOKIE));
        }
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .expect("request");
        let res = self.app.clone().oneshot(req).await.expect("response");
        let status = res.status();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, None, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, path, Some(body), None).await
    }

    pub async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::PUT, path, Some(body), None).await
    }

    /// The values of every event of `kind` this portal queued, oldest first.
    pub async fn told(&self, kind: &str) -> Vec<Value> {
        let outbox = self.records.db.collection::<Document>(events::OUTBOX);
        let found = outbox
            .find(doc! { "routingKey": kind })
            .sort(doc! { "createdAt": 1 });
        let rows: Vec<Document> = found
            .await
            .expect("the outbox")
            .try_collect()
            .await
            .expect("the outbox");
        let bodies = rows.iter().map(|d| d.get_str("body").unwrap_or_default());
        bodies
            .map(|b| serde_json::from_str::<Value>(b).expect("an event"))
            .map(|e| e["data"]["values"].clone())
            .collect()
    }

    /// Delivers an event as the queue would.
    pub async fn send(&self, ev: Envelope) {
        events::handle(&self.records, &ev).await.expect("event");
    }

    /// Every other portal of this repository said what it is made of some time ago: `records.definitions()` knows it,
    /// and the extension hears nothing.
    pub async fn hear_definitions(&self) {
        for ev in definition_events() {
            if ev.source != self.records.def.id {
                let kept = crate::definitions::keep(&self.records, &ev).await;
                kept.expect("a definition");
            }
        }
        let loaded = crate::definitions::load(&self.records).await;
        loaded.expect("reading the definitions");
    }

    /// One request with a raw body and its whole response (status, headers, body bytes): uploads, downloads.
    pub async fn raw(
        &self,
        method: Method,
        path: &str,
        body: Body,
        content_type: Option<&str>,
        cookie: Option<&str>,
    ) -> axum::response::Response<Body> {
        let mut req = Request::builder().method(method.clone()).uri(path);
        if method != Method::GET {
            req = req.header("x-portal-request", "1");
        }
        if let Some(t) = content_type {
            req = req.header("content-type", t);
        }
        if let Some(c) = cookie {
            req = req.header("cookie", format!("{}={c}", crate::auth::COOKIE));
        }
        self.app
            .clone()
            .oneshot(req.body(body).expect("request"))
            .await
            .expect("response")
    }

    /// One request of a caller without a sign-in, with headers of its own and a raw body: the answer's status and bytes.
    pub async fn with_headers(
        &self,
        method: Method,
        path: &str,
        body: Body,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Vec<u8>) {
        let mut req = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = req.body(body).expect("request");
        let res = self.app.clone().oneshot(req).await.expect("response");
        let status = res.status();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        (status, bytes.to_vec())
    }

    /// POSTs one file as the multipart part `file` and answers like [`Harness::call`].
    pub async fn upload(
        &self,
        path: &str,
        file_name: &str,
        bytes: &[u8],
        cookie: Option<&str>,
    ) -> (StatusCode, Value) {
        let boundary = "harness-boundary-7f3a";
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let res = self
            .raw(
                Method::POST,
                path,
                Body::from(body),
                Some(&format!("multipart/form-data; boundary={boundary}")),
                cookie,
            )
            .await;
        let status = res.status();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Runs every waiting background job step now (the workers of `serve` do it in production). How many ran.
    pub async fn run_jobs(&self) -> usize {
        crate::jobs::run_pending(&self.records).await
    }

    /// Runs the due schedules now; their names.
    pub async fn run_schedules(&self) -> Vec<String> {
        crate::schedule::run_due(&self.records).await
    }

    /// Answers the newest waiting AI request of `org` as Integrations would: `Ok(text)` with
    /// `tokens` used, or `Err(why)` as a failure. Waits up to two minutes for the request (a busy machine is slow); its id.
    pub async fn ai_reply(&self, org: &str, answer: Result<&str, &str>, tokens: u64) -> String {
        let coll = self.records.db.collection::<Document>(crate::ai::REQUESTS);
        let mut row = None;
        for _ in 0..2400 {
            row = coll
                .find_one(doc! { "orgId": org, "status": "queued" })
                .sort(doc! { "createdAt": -1 })
                .await
                .expect("reading AI requests");
            if row.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let id = row
            .expect("no AI request is waiting")
            .get_str("_id")
            .expect("id")
            .to_owned();
        let values = match answer {
            Ok(text) => {
                json!({ "channel": "ai", "status": "completed", "answer": text, "tokensIn": tokens / 2,
                "tokensOut": tokens - tokens / 2, "model": "test-model" })
            }
            Err(why) => json!({ "channel": "ai", "status": "failed", "error": why }),
        };
        let ev = Envelope::new(
            "integrations.ai-answers.created",
            "integrations",
            org,
            "integrations@events",
            1,
            json!({ "id": uuid::Uuid::new_v4().simple().to_string(), "title": "AI", "values": values, "changed": [],
                "source": format!("{}.ai-requests:{id}", self.records.def.id) }),
        );
        self.send(ev).await;
        id
    }

    /// The lookups `org` has connected from now on (for a minute), as Integrations would answer.
    pub fn connect_lookups(&self, org: &str, kinds: &[&str]) {
        self.records
            .lookup_state
            .remember(org, kinds.iter().map(|k| (*k).to_owned()).collect());
    }

    /// Answers the newest waiting lookup of `org` as Integrations would: `Ok(data)`, or `Err((http status, why))`.
    /// Waits up to five seconds for one; its values as Integrations saw them.
    pub async fn lookup_reply(&self, org: &str, answer: Result<Value, (u16, &str)>) -> Value {
        let coll = self
            .records
            .db
            .collection::<Document>(crate::lookups::REQUESTS);
        let mut row = None;
        for _ in 0..250 {
            row = coll
                .find_one(doc! { "orgId": org, "status": "queued", "kind": { "$ne": crate::lookups::STATUS } })
                .sort(doc! { "createdAt": -1 })
                .await
                .expect("reading lookups");
            if row.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let row = row.expect("no lookup is waiting");
        let id = row.get_str("_id").expect("id").to_owned();
        // The question is stored just before its event.
        let mut sent = None;
        for _ in 0..250 {
            sent = self
                .records
                .db
                .collection::<Document>(crate::events::OUTBOX)
                .find_one(doc! { "routingKey": format!("{}.lookup-requests.created", self.records.def.id), "body": { "$regex": &id } })
                .await
                .expect("reading the outbox");
            if sent.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let values = match answer {
            Ok(data) => json!({ "channel": "lookup", "status": "completed", "data": data }),
            Err((http, why)) => {
                json!({ "channel": "lookup", "status": "failed", "error": why, "http": http })
            }
        };
        let ev = Envelope::new(
            "integrations.lookup-answers.created",
            "integrations",
            org,
            "integrations@events",
            1,
            json!({ "id": uuid::Uuid::new_v4().simple().to_string(), "title": "Lookup", "values": values, "changed": [],
                "source": format!("{}.lookup-requests:{id}", self.records.def.id) }),
        );
        self.send(ev).await;
        sent.and_then(|d| d.get_str("body").ok().map(str::to_owned))
            .and_then(|p| serde_json::from_str::<Value>(&p).ok())
            .map_or(Value::Null, |e| e["data"]["values"].clone())
    }

    pub async fn drop(self) {
        self.records.db.drop().await.expect("drop");
    }
}

/// An MCP client from [`Harness::mcp`]: newline-delimited JSON-RPC, as rmcp's stdio-style transport speaks it.
pub struct McpClient {
    lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    write: WriteHalf<DuplexStream>,
    next_id: u64,
}

impl McpClient {
    async fn send(&mut self, msg: Value) {
        self.write
            .write_all(format!("{msg}\n").as_bytes())
            .await
            .expect("sending to the MCP server");
    }

    /// One JSON-RPC request; its whole response (`result` or `error`).
    pub async fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
        loop {
            let line = self
                .lines
                .next_line()
                .await
                .expect("reading from the MCP server")
                .expect("the MCP server closed the connection");
            let msg: Value = serde_json::from_str(&line).expect("a JSON-RPC message");
            if msg["id"] == json!(id) {
                return msg;
            }
        }
    }

    /// `tools/list`: every tool with its input schema.
    pub async fn tools(&mut self) -> Vec<Value> {
        let res = self.request("tools/list", json!({})).await;
        res["result"]["tools"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("tools/list: {res}"))
    }

    /// `tools/call`: `Ok` with the tool's JSON answer, or `Err` with the error's text (a JSON-RPC error's message, or
    /// the text of a result marked `isError`, as rmcp answers arguments that do not parse).
    pub async fn call(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let res = self
            .request("tools/call", json!({ "name": name, "arguments": args }))
            .await;
        if let Some(e) = res.get("error") {
            return Err(e["message"].as_str().unwrap_or_default().to_owned());
        }
        let text = res["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default();
        if res["result"]["isError"] == json!(true) {
            return Err(text.to_owned());
        }
        Ok(serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_not_what_an_answer_says() {
        let answer = json!({ "id": "2d0297bd306c4bd9bedd86ae5901214c", "bank": "50100123459012" });
        let text = said(&answer);
        assert!(
            text.contains(r#""id":"""#) && text.contains(r#""bank":"50100123459012""#),
            "{text}"
        );
        assert!(!said(&json!(["2d0297bd306c4bd9bedd86ae5901214c"])).contains("9012"));
    }
}
