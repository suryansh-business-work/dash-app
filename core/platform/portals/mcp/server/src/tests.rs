//! The MCP portal end to end against MongoDB (`TEST_MONGODB_URI`), next to a small CRM that hears its events: signing in
//! for an AI app, every way that may go wrong, personal tokens, ending connections, the rules, the log and the tools.

use crate::store::{self, CALLS, CLIENTS, CODES, REFRESH, SIGNING, coll};
use crate::{Mcp, connections};
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::extension::Extension;
use portal_engine::mcp_access;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

mod gateway;
mod prompts;
mod sharing;

const DEFINITION: &str = include_str!("../../portal.json");
const CRM: &str = r#"{
  "id": "crm", "name": "CRM", "description": "Deals.",
  "modules": [{ "id": "deals", "name": "Deals", "singular": "Deal", "description": "Deals.", "titleField": "name",
    "defaultSort": { "field": "createdAt", "dir": "desc" },
    "fields": [{ "key": "name", "label": "Name", "type": "text", "required": true, "list": true, "search": true },
      { "key": "notes", "label": "Notes", "type": "longtext" }] }],
  "kpis": [], "widgets": [],
  "sections": [{ "id": "overview", "label": "Overview", "kind": "overview" }], "reactions": []
}"#;
const OWNER: &str = "asha@acme.com";
const MEMBER: &str = "ravi@acme.com";
const REDIRECT: &str = "https://claude.ai/api/mcp/auth_callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

struct World {
    h: Harness,
    crm: Harness,
    owner: String,
    member: String,
}

/// Every event `from` queued and not yet delivered, in order.
async fn queued(from: &Harness) -> Vec<Envelope> {
    use futures::TryStreamExt;
    let outbox = coll(&from.records.db, "_outbox");
    let rows: Vec<Document> = outbox
        .find(doc! {})
        .sort(doc! { "createdAt": 1 })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    // Only what was read: the next event may have come in the meantime.
    let read: Vec<&Bson> = rows.iter().filter_map(|r| r.get("_id")).collect();
    let read = doc! { "_id": { "$in": read } };
    outbox.delete_many(read).await.unwrap();
    rows.iter()
        .map(|r| serde_json::from_str(r.get_str("body").unwrap()).unwrap())
        .collect()
}

async fn deliver(from: &Harness, to: &Harness) {
    for ev in queued(from).await {
        to.send(ev).await;
    }
}

async fn world() -> World {
    let crm = Harness::new(CRM, true, true).await;
    let hop = near(crm.app.clone());
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Mcp::with_hop(hop)))).await;
    for p in [&h, &crm] {
        p.send(org_event("acme", 1, "Acme")).await;
        p.send(org_event("globex", 1, "Globex")).await;
        p.send(member_event("acme", OWNER, "owner", &[], 1)).await;
        p.send(member_event("acme", MEMBER, "member", &["mcp", "crm"], 1))
            .await;
        p.send(member_event("globex", OWNER, "member", &["hr"], 1))
            .await;
    }
    let w = World {
        h,
        crm,
        owner: sso(OWNER, false),
        member: sso(MEMBER, false),
    };
    w.sync().await;
    w
}

/// The gateway's way to the CRM, which runs in this process: the request goes straight into its router.
fn near(crm: axum::Router) -> crate::gateway::Hop {
    Arc::new(move |hit| {
        let crm = crm.clone();
        Box::pin(async move {
            let req = Request::post("/mcp")
                .header(header::HOST, "localhost")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, "application/json, text/event-stream")
                .header("mcp-protocol-version", "2025-11-25")
                .header(header::AUTHORIZATION, format!("Bearer {}", hit.token))
                .body(Body::from(hit.body.to_string()))
                .map_err(|e| e.to_string())?;
            let res = crm.oneshot(req).await.unwrap();
            let status = res.status().as_u16();
            let bytes = res.into_body().collect().await.map_err(|e| e.to_string())?;
            Ok((
                status,
                String::from_utf8_lossy(&bytes.to_bytes()).into_owned(),
            ))
        })
    })
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// A person's answer on the consent page.
#[derive(Clone, Copy)]
struct Yes<'a> {
    org: &'a str,
    write: bool,
}

const READ: Yes = Yes {
    org: "acme",
    write: false,
};
const WRITE: Yes = Yes {
    org: "acme",
    write: true,
};

impl World {
    /// What RabbitMQ does: the CRM hears the MCP portal and the other way round.
    async fn sync(&self) {
        deliver(&self.h, &self.crm).await;
        deliver(&self.crm, &self.h).await;
    }

    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h.call(method, path, body, Some(who)).await
    }

    /// An AI app's own request: no sign-in, no portal header, from a server elsewhere.
    async fn app(&self, path: &str, kind: &str, body: String) -> (StatusCode, HeaderMap, Value) {
        let req = Request::post(path)
            .header(header::CONTENT_TYPE, kind)
            .header(header::ORIGIN, "https://claude.ai")
            .header("x-real-ip", "203.0.113.7")
            .body(Body::from(body))
            .unwrap();
        let res = self.h.app.clone().oneshot(req).await.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            headers,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn register(&self, body: Value) -> (StatusCode, Value) {
        let (s, _, v) = self
            .app("/api/oauth/register", "application/json", body.to_string())
            .await;
        (s, v)
    }

    async fn client(&self) -> String {
        let (s, v) = self
            .register(json!({ "client_name": "Claude", "redirect_uris": [REDIRECT] }))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["client_id"].as_str().unwrap().to_owned()
    }

    fn crm_url(&self) -> String {
        mcp_access::resource(&self.h.state.cfg, "crm")
    }

    fn request(&self, client: &str) -> Value {
        json!({ "response_type": "code", "client_id": client, "redirect_uri": REDIRECT, "state": "s1",
            "code_challenge": challenge(VERIFIER), "code_challenge_method": "S256",
            "scope": "mcp:read mcp:write", "resource": self.crm_url() })
    }

    async fn ask(&self, who: &str, request: &Value) -> (StatusCode, Value) {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(
                request
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k, v.as_str().unwrap())),
            )
            .finish();
        self.call(
            who,
            Method::GET,
            &format!("/api/oauth/request?{query}"),
            None,
        )
        .await
    }

    async fn decide(
        &self,
        who: &str,
        request: &Value,
        yes: Option<Yes<'_>>,
    ) -> (StatusCode, Value) {
        let mut body = json!({ "request": request, "allow": yes.is_some() });
        if let Some(y) = yes {
            body["org"] = json!(y.org);
            body["write"] = json!(y.write);
        }
        self.call(who, Method::POST, "/api/oauth/decision", Some(body))
            .await
    }

    /// The code of a yes.
    async fn code(&self, who: &str, client: &str, yes: Yes<'_>) -> String {
        let (s, v) = self.decide(who, &self.request(client), Some(yes)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        answer(&v, "code").unwrap()
    }

    async fn token(&self, params: &[(&str, &str)]) -> (StatusCode, Value) {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(params)
            .finish();
        let (s, headers, v) = self
            .app(
                "/api/oauth/token",
                "application/x-www-form-urlencoded",
                body,
            )
            .await;
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        (s, v)
    }

    async fn redeem(&self, client: &str, code: &str) -> (StatusCode, Value) {
        let crm = self.crm_url();
        self.token(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", client),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
            ("resource", &crm),
        ])
        .await
    }

    async fn refresh(&self, client: &str, token: &str) -> (StatusCode, Value) {
        self.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", token),
            ("client_id", client),
        ])
        .await
    }

    /// A whole sign-in: the app and its tokens.
    async fn connect(&self, who: &str, yes: Yes<'_>) -> (String, Value) {
        let client = self.client().await;
        let code = self.code(who, &client, yes).await;
        let (s, v) = self.redeem(&client, &code).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        self.sync().await;
        (client, v)
    }

    async fn connections(&self, who: &str, query: &str) -> Value {
        let (s, v) = self
            .call(
                who,
                Method::GET,
                &format!("/api/o/acme/mcp/connections?{query}"),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn save_rules(&self, who: &str, change: Value) -> (StatusCode, Value) {
        let path = "/api/o/acme/mcp/settings";
        let (_, mut rules) = self.call(who, Method::GET, path, None).await;
        rules
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let out = self.call(who, Method::PUT, path, Some(rules)).await;
        self.sync().await;
        out
    }

    async fn drop(self) {
        self.h.drop().await;
        self.crm.drop().await;
    }
}

fn answer(decision: &Value, key: &str) -> Option<String> {
    url::Url::parse(decision["redirect"].as_str().unwrap())
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

/// `tools/call` at a portal's `/mcp` with a token, as an AI app sends it.
async fn tool(at: &Harness, token: &Value, name: &str, args: Value) -> (StatusCode, Value) {
    let req = Request::post("/mcp")
        .header(header::HOST, "localhost")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", "2025-11-25")
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", token.as_str().unwrap()),
        )
        .body(Body::from(
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })
                .to_string(),
        ))
        .unwrap();
    let res = at.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    let json = body
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .find(|v| v["id"] == 1)
        .or_else(|| serde_json::from_str(&body).ok())
        .unwrap_or(Value::String(body));
    (status, json)
}

fn said(v: &Value) -> Value {
    serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap_or("null"))
        .unwrap_or(Value::Null)
}

/// An app finds the server, registers, the person says yes, and the token works in that portal only, as that person.
#[tokio::test]
async fn an_app_signs_a_person_in_and_works_as_them() {
    let w = world().await;
    let base = w.h.state.cfg.app_url("mcp");
    let (s, meta) = w.h.get("/.well-known/oauth-authorization-server").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(meta["issuer"], base);
    assert_eq!(meta["authorization_endpoint"], format!("{base}/authorize"));
    assert_eq!(meta["code_challenge_methods_supported"], json!(["S256"]));
    let (_, protected) = w.crm.get("/.well-known/oauth-protected-resource/mcp").await;
    assert_eq!(protected["authorization_servers"], json!([base]));
    assert_eq!(protected["resource"], w.crm_url());

    let client = w.client().await;
    let request = w.request(&client);
    let (s, v) = w.ask(&w.owner, &request).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["app"], json!({ "name": "Claude", "place": "claude.ai" }));
    assert_eq!(v["portal"]["id"], "crm");
    assert_eq!(v["person"]["email"], OWNER);
    assert_eq!(v["write"], true);
    // Globex gives Asha only HR, so it is not offered for the CRM.
    let slugs: Vec<&Value> = v["orgs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| &o["slug"])
        .collect();
    assert_eq!(slugs, ["acme"]);

    let (_, d) = w.decide(&w.owner, &request, Some(WRITE)).await;
    assert!(d["redirect"].as_str().unwrap().starts_with(REDIRECT));
    assert_eq!(answer(&d, "state").unwrap(), "s1");
    assert_eq!(answer(&d, "iss").unwrap(), base);
    let (s, t) = w.redeem(&client, &answer(&d, "code").unwrap()).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(
        (&t["token_type"], &t["expires_in"], &t["scope"]),
        (&json!("Bearer"), &json!(600), &json!("mcp:read mcp:write"))
    );
    w.sync().await;

    let access = &t["access_token"];
    let (s, v) = tool(&w.crm, access, "whoami", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let me = said(&v);
    assert_eq!(me["person"]["email"], OWNER);
    assert_eq!(me["organization"]["slug"], "acme");
    assert_eq!(me["connection"], "Claude");
    let (_, v) = tool(
        &w.crm,
        access,
        "create_record",
        json!({ "module": "deals", "values": { "name": "Big deal" }, "reason": "the user asked" }),
    )
    .await;
    assert_eq!(said(&v)["createdBy"], OWNER, "{v}");
    let (_, v) = tool(
        &w.crm,
        access,
        "list_records",
        json!({ "org": "globex", "module": "deals" }),
    )
    .await;
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("only in the organization acme"),
        "{v}"
    );
    // The same token opens nothing in another portal, and nothing in the web app.
    assert_eq!(
        tool(&w.h, access, "whoami", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        w.call(access.as_str().unwrap(), Method::GET, "/api/session", None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );

    // It shows as a connection without any secret, with its calls and its last use.
    w.sync().await;
    let list = w.connections(&w.owner, "").await;
    assert_eq!(list["total"], 1);
    let row = &list["items"][0];
    assert_eq!(
        (&row["name"], &row["kind"], &row["access"], &row["status"]),
        (
            &json!("Claude"),
            &json!("app"),
            &json!("write"),
            &json!("active")
        )
    );
    assert_eq!(
        (&row["portals"], &row["returnsTo"], &row["mine"]),
        (&json!(["crm"]), &json!("claude.ai"), &json!(true))
    );
    assert!(row["lastUsedAt"].is_string(), "{row}");
    let (_, calls) = w
        .call(&w.owner, Method::GET, "/api/o/acme/mcp/calls", None)
        .await;
    assert_eq!(calls["total"], 3, "{calls}");
    assert!(!calls.to_string().contains("Big deal"));
    w.drop().await;
}

/// Nobody signed in: the page learns where to sign in. No answer, no code.
#[tokio::test]
async fn needs_a_signed_in_person_and_our_own_page() {
    let w = world().await;
    let client = w.client().await;
    let (s, v) =
        w.h.get(&format!("/api/oauth/request?client_id={client}"))
            .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert!(v["login"].as_str().unwrap().ends_with("/sso"));
    let body = json!({ "request": w.request(&client), "allow": true, "org": "acme" });
    // Another site cannot say yes for the person, also not with their cookie.
    let (s, _) =
        w.h.call_with(
            Method::POST,
            "/api/oauth/decision",
            Some(body),
            Some(&w.owner),
            &[("origin", "https://evil.example")],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let codes = coll(&w.h.records.db, CODES)
        .count_documents(doc! {})
        .await
        .unwrap();
    assert_eq!(codes, 0);
    w.drop().await;
}

/// Registration takes only addresses people can safely be sent to.
#[tokio::test]
async fn registration_is_careful() {
    let w = world().await;
    for (body, error) in [
        (json!({ "client_name": "X" }), "invalid_redirect_uri"),
        (
            json!({ "redirect_uris": ["http://evil.example/cb"] }),
            "invalid_redirect_uri",
        ),
        (
            json!({ "redirect_uris": [REDIRECT, "javascript:alert(1)"] }),
            "invalid_redirect_uri",
        ),
        (
            json!({ "redirect_uris": vec![REDIRECT; 11] }),
            "invalid_redirect_uri",
        ),
        (
            json!({ "redirect_uris": [REDIRECT], "grant_types": ["client_credentials"] }),
            "invalid_client_metadata",
        ),
    ] {
        let (s, v) = w.register(body).await;
        assert_eq!((s, &v["error"]), (StatusCode::BAD_REQUEST, &json!(error)));
    }
    let (s, _, v) = w
        .app("/api/oauth/register", "text/plain", "hello".into())
        .await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_client_metadata"))
    );
    let (s, v) = w
        .register(json!({ "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "client_secret_basic" }))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        (&v["client_name"], &v["token_endpoint_auth_method"]),
        (&json!("AI app"), &json!("none"))
    );
    assert!(v.get("client_secret").is_none());
    let (s, v) = w.h.get("/api/oauth/token").await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::METHOD_NOT_ALLOWED, &json!("invalid_request"))
    );
    // One address cannot fill the list of apps.
    let mut last = StatusCode::CREATED;
    for _ in 0..100 {
        last = w.register(json!({ "redirect_uris": [REDIRECT] })).await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    w.drop().await;
}

/// A request that is wrong never sends the person anywhere the app did not register, and gives no code.
#[tokio::test]
async fn wrong_requests_stop() {
    let w = world().await;
    let client = w.client().await;
    let good = w.request(&client);
    let with = |key: &str, value: &str| {
        let mut r = good.clone();
        r[key] = json!(value);
        r
    };
    for (what, request) in [
        ("unknown app", with("client_id", "app_nope")),
        (
            "other address",
            with("redirect_uri", "https://evil.example/cb"),
        ),
        (
            "longer path",
            with("redirect_uri", &format!("{REDIRECT}/more")),
        ),
        (
            "more query",
            with("redirect_uri", &format!("{REDIRECT}?x=1")),
        ),
        ("long state", with("state", &"x".repeat(4001))),
    ] {
        for (s, v) in [
            w.ask(&w.owner, &request).await,
            w.decide(&w.owner, &request, Some(READ)).await,
            w.decide(&w.owner, &request, None).await,
        ] {
            assert_eq!(s, StatusCode::BAD_REQUEST, "{what}: {v}");
            assert!(v.get("back").is_none() && v.get("redirect").is_none());
        }
    }
    for (request, error) in [
        (with("response_type", "token"), "unsupported_response_type"),
        (with("code_challenge", ""), "invalid_request"),
        (with("code_challenge_method", "plain"), "invalid_request"),
        (with("code_challenge", "short"), "invalid_request"),
        (with("resource", ""), "invalid_target"),
        (
            with("resource", "https://evil.example/mcp"),
            "invalid_target",
        ),
        (with("scope", "admin"), "invalid_scope"),
    ] {
        let (s, v) = w.decide(&w.owner, &request, Some(READ)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{error}");
        let back = v["back"].as_str().unwrap();
        assert!(
            back.starts_with(REDIRECT)
                && back.contains(&format!("error={error}"))
                && back.contains("state=s1"),
            "{back}"
        );
    }
    let (s, v) = w.decide(&w.owner, &good, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(answer(&v, "error").unwrap(), "access_denied");
    assert!(answer(&v, "code").is_none());
    let codes = coll(&w.h.records.db, CODES)
        .count_documents(doc! {})
        .await
        .unwrap();
    assert_eq!(codes, 0);
    w.drop().await;
}

/// People connect only where they are members and the rules let them.
#[tokio::test]
async fn only_members_connect_where_the_rules_allow() {
    let w = world().await;
    let client = w.client().await;
    let request = w.request(&client);
    let refuse = async |who: &str, yes: Yes<'_>, why: &str| {
        let (s, v) = w.decide(who, &request, Some(yes)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{why}: {v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    };
    // Another organization, also one where Asha has other portals; a platform admin without a membership.
    refuse(
        &w.member,
        Yes {
            org: "globex",
            ..READ
        },
        "only for members",
    )
    .await;
    refuse(
        &w.owner,
        Yes {
            org: "globex",
            ..READ
        },
        "no access to CRM",
    )
    .await;
    refuse(
        &w.owner,
        Yes {
            org: "nowhere",
            ..READ
        },
        "only for members",
    )
    .await;
    refuse(&sso("root@dashapp.cloud", true), READ, "only for members").await;
    // At first only owners and admins.
    refuse(&w.member, READ, "Only owners and admins").await;
    let (_, v) = w.ask(&w.member, &request).await;
    assert!(
        v["orgs"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("Only owners and admins")
    );
    w.save_rules(&w.owner, json!({ "who": "everyone", "readOnly": true }))
        .await;
    w.code(&w.member, &client, READ).await;
    refuse(&w.member, WRITE, "only read").await;
    w.save_rules(&w.owner, json!({ "readOnly": false, "portals": ["hr"] }))
        .await;
    refuse(&w.owner, READ, "does not allow AI apps in CRM").await;
    w.save_rules(
        &w.owner,
        json!({ "portals": null, "trustedHosts": ["chatgpt.com"] }),
    )
    .await;
    refuse(&w.owner, READ, "claude.ai is not one of them").await;
    w.save_rules(&w.owner, json!({ "trustedHosts": [], "enabled": false }))
        .await;
    refuse(&w.owner, READ, "turned AI apps (MCP) off").await;
    // The app did not ask to write: the person cannot be talked into it.
    w.save_rules(&w.owner, json!({ "enabled": true })).await;
    let mut read_only = request.clone();
    read_only["scope"] = json!("mcp:read");
    let (_, v) = w.ask(&w.owner, &read_only).await;
    assert_eq!(v["write"], false);
    let (s, _) = w.decide(&w.owner, &read_only, Some(WRITE)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.drop().await;
}

/// A code works once, for a minute, for the app, address and proof it was made for; a second use ends the connection.
#[tokio::test]
async fn a_code_is_exchanged_once_by_its_own_app() {
    let w = world().await;
    let client = w.client().await;
    let other = w.client().await;
    let crm = w.crm_url();
    let hr = mcp_access::resource(&w.h.state.cfg, "hr");
    let good = [
        ("grant_type", "authorization_code"),
        ("client_id", client.as_str()),
        ("redirect_uri", REDIRECT),
        ("code_verifier", VERIFIER),
        ("resource", crm.as_str()),
    ];
    let long = "x".repeat(129);
    for (key, value, error) in [
        ("client_id", other.as_str(), "invalid_grant"),
        ("redirect_uri", "https://claude.ai/other", "invalid_grant"),
        ("redirect_uri", "", "invalid_grant"),
        (
            "code_verifier",
            "wrong-wrong-wrong-wrong-wrong-wrong-wrong-wrong",
            "invalid_grant",
        ),
        ("code_verifier", long.as_str(), "invalid_grant"),
        ("code_verifier", "", "invalid_request"),
        ("resource", hr.as_str(), "invalid_target"),
    ] {
        let code = w.code(&w.owner, &client, READ).await;
        let mut p: Vec<(&str, &str)> = good.iter().filter(|(k, _)| *k != key).copied().collect();
        p.push((key, value));
        p.push(("code", &code));
        let (s, v) = w.token(&p).await;
        assert_eq!(
            (s, &v["error"]),
            (StatusCode::BAD_REQUEST, &json!(error)),
            "{key}: {v}"
        );
        // Whatever was wrong, that code is gone.
        let (_, v) = w.redeem(&client, &code).await;
        assert_eq!(v["error"], "invalid_grant", "{key}");
    }
    let (_, v) = w.redeem(&client, "nope").await;
    assert_eq!(v["error"], "invalid_grant");
    for (params, error) in [
        (vec![], "invalid_request"),
        (vec![("grant_type", "password")], "unsupported_grant_type"),
        (
            vec![("grant_type", "authorization_code")],
            "invalid_request",
        ),
    ] {
        assert_eq!(w.token(&params).await.1["error"], error);
    }
    let (s, _, v) = w
        .app("/api/oauth/token", "application/json", "{}".into())
        .await;
    assert_eq!(
        (s, &v["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_request"))
    );

    let late = w.code(&w.owner, &client, READ).await;
    coll(&w.h.records.db, CODES)
        .update_one(
            doc! { "_id": mcp_access::hash(&late) },
            doc! { "$set": { "createdAt": DateTime::from_millis(store::now_ms() - 61_000) } },
        )
        .await
        .unwrap();
    assert_eq!(w.redeem(&client, &late).await.1["error"], "invalid_grant");
    assert_eq!(w.connections(&w.owner, "").await["total"], 0);

    let code = w.code(&w.owner, &client, READ).await;
    let (s, t) = w.redeem(&client, &code).await;
    assert_eq!(s, StatusCode::OK);
    w.sync().await;
    assert_eq!(
        tool(&w.crm, &t["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(w.redeem(&client, &code).await.1["error"], "invalid_grant");
    w.sync().await;
    assert_eq!(
        tool(&w.crm, &t["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (_, v) = w
        .refresh(&client, t["refresh_token"].as_str().unwrap())
        .await;
    assert_eq!(v["error"], "invalid_grant");
    let row = &w.connections(&w.owner, "").await["items"][0];
    assert_eq!(row["status"], "revoked");
    assert!(row["endedWhy"].as_str().unwrap().contains("used twice"));
    // Nothing about the secrets is kept.
    let kept = coll(&w.h.records.db, CODES)
        .find_one(doc! {})
        .await
        .unwrap();
    assert!(!kept.unwrap().to_string().contains(&code));
    w.drop().await;
}

/// A code used a second time while its first use is still making the connection: both lose.
#[tokio::test]
async fn two_uses_of_a_code_at_once_leave_no_connection() {
    let w = world().await;
    let client = w.client().await;
    let code = w.code(&w.owner, &client, READ).await;
    coll(&w.h.records.db, CODES)
        .update_one(
            doc! { "_id": mcp_access::hash(&code) },
            doc! { "$set": { "reused": true } },
        )
        .await
        .unwrap();
    assert_eq!(w.redeem(&client, &code).await.1["error"], "invalid_grant");
    assert_eq!(w.connections(&w.owner, "f.status=active").await["total"], 0);
    w.drop().await;
}

/// Refresh tokens change at every use, never give more than the person allowed, and a copied one ends the connection.
#[tokio::test]
async fn refresh_tokens_rotate_and_notice_a_second_use() {
    let w = world().await;
    let (client, first) = w.connect(&w.owner, READ).await;
    assert_eq!(first["scope"], "mcp:read");
    let old = first["refresh_token"].as_str().unwrap().to_owned();
    let more = [
        ("grant_type", "refresh_token"),
        ("refresh_token", old.as_str()),
        ("client_id", client.as_str()),
        ("scope", "mcp:read mcp:write"),
    ];
    assert_eq!(w.token(&more).await.1["error"], "invalid_scope");
    let other = w.client().await;
    assert_eq!(w.refresh(&other, &old).await.1["error"], "invalid_grant");
    assert_eq!(w.refresh(&client, "nope").await.1["error"], "invalid_grant");
    let hr = mcp_access::resource(&w.h.state.cfg, "hr");
    let elsewhere = [
        ("grant_type", "refresh_token"),
        ("refresh_token", old.as_str()),
        ("client_id", client.as_str()),
        ("resource", hr.as_str()),
    ];
    assert_eq!(w.token(&elsewhere).await.1["error"], "invalid_target");

    let (s, second) = w.refresh(&client, &old).await;
    assert_eq!(s, StatusCode::OK, "{second}");
    let new = second["refresh_token"].as_str().unwrap().to_owned();
    assert_ne!(new, old);
    assert_eq!(
        tool(&w.crm, &second["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    // Somebody uses the old one again: the whole connection ends, the new tokens too.
    assert_eq!(w.refresh(&client, &old).await.1["error"], "invalid_grant");
    assert_eq!(w.refresh(&client, &new).await.1["error"], "invalid_grant");
    w.sync().await;
    assert_eq!(
        tool(&w.crm, &second["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    w.drop().await;
}

/// An app that was allowed to write may ask for a read-only token; signing in again replaces the older connection.
#[tokio::test]
async fn narrower_tokens_and_a_second_sign_in() {
    let w = world().await;
    let (client, first) = w.connect(&w.owner, WRITE).await;
    let less = [
        ("grant_type", "refresh_token"),
        ("refresh_token", first["refresh_token"].as_str().unwrap()),
        ("client_id", client.as_str()),
        ("scope", "mcp:read"),
    ];
    let (_, narrow) = w.token(&less).await;
    assert_eq!(narrow["scope"], "mcp:read");
    let (_, v) = tool(
        &w.crm,
        &narrow["access_token"],
        "create_record",
        json!({ "module": "deals", "values": { "name": "X" }, "reason": "a test" }),
    )
    .await;
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("may only read")
    );

    let code = w.code(&w.owner, &client, READ).await;
    let (s, again) = w.redeem(&client, &code).await;
    assert_eq!(s, StatusCode::OK);
    w.sync().await;
    let list = w.connections(&w.owner, "f.status=active").await;
    assert_eq!(list["total"], 1);
    assert_eq!(
        tool(&w.crm, &narrow["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        tool(&w.crm, &again["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    // The app signs out by itself.
    let give = |client: &str| {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("token", again["refresh_token"].as_str().unwrap()),
                ("client_id", client),
            ])
            .finish()
    };
    let form = "application/x-www-form-urlencoded";
    let (s, _, _) = w.app("/api/oauth/revoke", form, give("app_other")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.connections(&w.owner, "f.status=active").await["total"], 1);
    let (s, _, _) = w.app("/api/oauth/revoke", form, give(&client)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.connections(&w.owner, "f.status=active").await["total"], 0);
    w.drop().await;
}

/// Rules that got stricter, a removed member and a suspended organization stop new access tokens too.
#[tokio::test]
async fn refreshing_checks_the_person_and_the_rules_again() {
    let w = world().await;
    let (client, t) = w.connect(&w.owner, WRITE).await;
    let refresh = t["refresh_token"].as_str().unwrap();
    w.save_rules(&w.owner, json!({ "trustedHosts": ["chatgpt.com"] }))
        .await;
    let (_, v) = w.refresh(&client, refresh).await;
    assert_eq!(v["error"], "invalid_grant");
    assert!(
        v["error_description"]
            .as_str()
            .unwrap()
            .contains("claude.ai")
    );
    // The token was not used up by that: when the rule goes, the app goes on.
    w.save_rules(&w.owner, json!({ "trustedHosts": [] })).await;
    let (s, t) = w.refresh(&client, refresh).await;
    assert_eq!(s, StatusCode::OK);

    let mut off = org_event("acme", 2, "Acme");
    off.data["status"] = json!("suspended");
    w.h.send(off).await;
    let refresh = t["refresh_token"].as_str().unwrap();
    assert_eq!(
        w.refresh(&client, refresh).await.1["error"],
        "invalid_grant"
    );
    w.h.send(org_event("acme", 3, "Acme")).await;
    let (s, t) = w.refresh(&client, refresh).await;
    assert_eq!(s, StatusCode::OK);

    // A removed member's connections end for good, also when they come back later.
    w.h.send(Envelope::new(
        "superadmin.member.removed",
        "superadmin",
        "acme",
        "",
        0,
        json!({ "org": "acme", "email": OWNER }),
    ))
    .await;
    w.h.send(member_event("acme", OWNER, "owner", &[], 9)).await;
    let refresh = t["refresh_token"].as_str().unwrap();
    assert_eq!(
        w.refresh(&client, refresh).await.1["error"],
        "invalid_grant"
    );
    w.sync().await;
    assert_eq!(
        tool(&w.crm, &t["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let row = &w.connections(&w.owner, "").await["items"][0];
    assert_eq!(
        (&row["status"], &row["endedWhy"]),
        (&json!("revoked"), &json!("No longer a member."))
    );
    w.drop().await;
}

/// A personal token is shown once, kept as a hash, and works in the picked portals as its person.
#[tokio::test]
async fn personal_tokens() {
    let w = world().await;
    let path = "/api/o/acme/mcp/tokens";
    let good = json!({ "name": "Laptop", "portals": ["crm"], "write": false, "days": 30 });
    for (change, field) in [
        (json!({ "name": " " }), "name"),
        (json!({ "portals": [] }), "portals"),
        (json!({ "portals": ["crm", "nope"] }), "portals"),
        (json!({ "days": 4000 }), "days"),
        (json!({ "days": 0 }), "days"),
    ] {
        let mut body = good.clone();
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, v) = w.call(&w.owner, Method::POST, path, Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let (s, v) = w
        .call(&w.member, Method::POST, path, Some(good.clone()))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        v["fields"]["portals"]
            .as_str()
            .unwrap()
            .contains("Only owners and admins")
    );

    let (s, v) = w
        .call(&w.owner, Method::POST, path, Some(good.clone()))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let secret = v["token"].clone();
    assert!(secret.as_str().unwrap().starts_with("dash_pat_"));
    assert_eq!(v["connection"]["kind"], "token");
    let id = v["connection"]["id"].as_str().unwrap().to_owned();
    let events = queued(&w.h).await;
    assert!(
        events
            .iter()
            .all(|e| !e.data.to_string().contains(secret.as_str().unwrap()))
    );
    for e in events {
        w.crm.send(e).await;
    }
    let grants = coll(&w.h.records.db, mcp_access::GRANTS);
    let kept = grants.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    assert!(!kept.to_string().contains(secret.as_str().unwrap()));
    let (s, v) = tool(&w.crm, &secret, "whoami", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (&said(&v)["access"], &said(&v)["connection"]),
        (&json!("read only"), &json!("Laptop"))
    );
    // Not for the MCP portal itself: it was not picked.
    assert_eq!(
        tool(&w.h, &secret, "whoami", json!({})).await.0,
        StatusCode::FORBIDDEN
    );

    w.save_rules(&w.owner, json!({ "readOnly": true, "who": "everyone" }))
        .await;
    let mut body = good.clone();
    body["write"] = json!(true);
    let (_, v) = w.call(&w.owner, Method::POST, path, Some(body)).await;
    assert!(v["fields"]["write"].as_str().unwrap().contains("only read"));
    // Another member cannot see or end it; the owner ends it and it stops at once.
    let end = format!("/api/o/acme/mcp/connections/{id}/revoke");
    let (s, _) = w.call(&w.member, Method::POST, &end, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(w.connections(&w.member, "").await["total"], 0);
    let (s, v) = w.call(&w.owner, Method::POST, &end, None).await;
    assert_eq!(
        (s, &v["status"], &v["endedBy"]),
        (StatusCode::OK, &json!("revoked"), &json!(OWNER))
    );
    let (s, again) = w.call(&w.owner, Method::POST, &end, None).await;
    assert_eq!((s, &again["status"]), (StatusCode::OK, &json!("revoked")));
    w.sync().await;
    assert_eq!(
        tool(&w.crm, &secret, "whoami", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    w.drop().await;
}

/// At most twenty tokens a person, and no more than thirty new ones an hour.
#[tokio::test]
async fn a_person_has_a_limited_number_of_tokens() {
    let w = world().await;
    let body = json!({ "name": "One", "portals": ["crm"], "write": false, "days": 7 });
    let make = async || {
        w.call(
            &w.owner,
            Method::POST,
            "/api/o/acme/mcp/tokens",
            Some(body.clone()),
        )
        .await
    };
    for _ in 0..20 {
        assert_eq!(make().await.0, StatusCode::CREATED);
    }
    let (s, v) = make().await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("20 tokens"));
    for _ in 0..9 {
        make().await;
    }
    assert_eq!(make().await.0, StatusCode::TOO_MANY_REQUESTS);
    w.drop().await;
}

/// Owners and admins see everyone's connections and end them; members only their own.
#[tokio::test]
async fn owners_manage_everyones_connections() {
    let w = world().await;
    w.save_rules(&w.owner, json!({ "who": "everyone" })).await;
    let (_, t) = w.connect(&w.member, READ).await;
    w.connect(&w.owner, READ).await;
    assert_eq!(w.connections(&w.owner, "").await["total"], 2);
    assert_eq!(w.connections(&w.owner, "mine=1").await["total"], 1);
    assert_eq!(w.connections(&w.owner, "f.kind=token").await["total"], 0);
    let hers = w.connections(&w.member, "").await;
    assert_eq!((&hers["total"], &hers["all"]), (&json!(1), &json!(false)));
    // The generic records API holds the same line, and nobody writes connections through it.
    let (_, generic) = w
        .call(&w.member, Method::GET, "/api/o/acme/m/connections", None)
        .await;
    assert_eq!(generic["total"], 1);
    let body = json!({ "values": { "name": "X", "kind": "app", "person": MEMBER, "portals": ["crm"], "access": "write", "status": "active" } });
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/api/o/acme/m/connections",
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let id = hers["items"][0]["id"].as_str().unwrap();
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            &format!("/api/o/acme/mcp/connections/{id}/revoke"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    w.sync().await;
    assert_eq!(
        tool(&w.crm, &t["access_token"], "whoami", json!({}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // Someone of another organization sees nothing here.
    let (s, _) = w
        .call(
            &sso("eve@globex.com", false),
            Method::GET,
            "/api/o/acme/mcp/connections",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.drop().await;
}

/// The rules: owners save them, versions protect them, and the CRM follows them at once.
#[tokio::test]
async fn rules_are_saved_by_owners_and_followed_everywhere() {
    let w = world().await;
    let path = "/api/o/acme/mcp/settings";
    let (_, rules) = w.call(&w.member, Method::GET, path, None).await;
    assert_eq!(
        (&rules["enabled"], &rules["who"], &rules["perHour"]),
        (&json!(true), &json!("admins"), &json!(1000))
    );
    let (s, _) = w
        .call(&w.member, Method::PUT, path, Some(rules.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, t) = w.connect(&w.owner, WRITE).await;
    let (s, saved) = w
        .save_rules(
            &w.owner,
            json!({ "readOnly": true, "blockedTools": ["crm.summary"] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (&saved["version"], &saved["savedBy"]),
        (&json!(1), &json!(OWNER))
    );
    let access = &t["access_token"];
    let (_, v) = tool(
        &w.crm,
        access,
        "create_record",
        json!({ "module": "deals", "values": { "name": "X" }, "reason": "a test" }),
    )
    .await;
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("only read")
    );
    let (_, v) = tool(&w.crm, access, "summary", json!({})).await;
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("switched summary off")
    );
    // An old version loses.
    let (s, v) = w.call(&w.owner, Method::PUT, path, Some(rules)).await;
    assert_eq!(
        (s, &v["current"]["version"]),
        (StatusCode::CONFLICT, &json!(1))
    );
    let (s, v) = w.save_rules(&w.owner, json!({ "perHour": 1 })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["perHour"].is_string());
    w.save_rules(&w.owner, json!({ "enabled": false })).await;
    assert_eq!(
        tool(&w.crm, access, "whoami", json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    w.drop().await;
}

/// What the Logs portal hears of a change of the rules.
#[tokio::test]
async fn a_change_of_the_rules_is_told() {
    let w = world().await;
    let path = "/api/o/acme/mcp/settings";
    let (_, mut rules) = w.call(&w.owner, Method::GET, path, None).await;
    rules["perHour"] = json!(50);
    w.call(&w.owner, Method::PUT, path, Some(rules)).await;
    let events = queued(&w.h).await;
    let told = events
        .iter()
        .find(|e| e.kind == "mcp.settings.updated")
        .unwrap();
    assert_eq!((told.org_id.as_str(), told.actor.as_str()), ("acme", OWNER));
    assert_eq!(told.data["changed"], json!(["perHour"]));
    w.drop().await;
}

/// The addresses of the portals a person may open, with why one cannot be connected.
#[tokio::test]
async fn the_connect_page_says_what_works() {
    let w = world().await;
    let path = "/api/o/acme/mcp/connect";
    let (_, v) = w.call(&w.owner, Method::GET, path, None).await;
    let portals = v["portals"].as_array().unwrap();
    assert_eq!(portals.len(), portal_engine::catalog::catalog().apps.len());
    let crm = portals.iter().find(|p| p["id"] == "crm").unwrap();
    assert_eq!(
        (&crm["url"], &crm["problem"]),
        (&json!(w.crm_url()), &Value::Null)
    );
    let (_, v) = w.call(&w.member, Method::GET, path, None).await;
    let ids: Vec<&Value> = v["portals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["id"])
        .collect();
    assert_eq!(ids, ["crm", "mcp"]);
    assert!(v["portals"][0]["problem"].is_string());
    let root = sso("root@dashapp.cloud", true);
    let (_, v) = w.call(&root, Method::GET, path, None).await;
    assert!(
        v["portals"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("only for members of Acme")
    );
    w.drop().await;
}

fn call_event(id: &str, org: &str, who: &str, days_ago: i64, values: Value) -> Envelope {
    let mut v = json!({ "tool": "list_records", "kind": "read", "ok": true, "ms": 20, "client": "Claude",
        "connection": "c1", "operator": false });
    v.as_object_mut()
        .unwrap()
        .extend(values.as_object().unwrap().clone());
    let mut ev = Envelope::new(
        "crm.mcp-calls.created",
        "crm",
        org,
        who,
        0,
        json!({ "values": v }),
    );
    ev.id = id.into();
    ev.occurred_at = store::iso(DateTime::from_millis(
        store::now_ms() - days_ago * 86_400_000,
    ));
    ev
}

/// Calls of every portal are kept once and counted; a member sees only their own.
#[tokio::test]
async fn the_log_and_the_figures() {
    let w = world().await;
    for ev in [
        call_event("1", "acme", OWNER, 0, json!({})),
        call_event("1", "acme", OWNER, 0, json!({})),
        call_event(
            "2",
            "acme",
            OWNER,
            1,
            json!({ "ok": false, "error": "No such record.", "tool": "get_record", "ms": 40 }),
        ),
        call_event(
            "3",
            "acme",
            MEMBER,
            2,
            json!({ "kind": "write", "tool": "create_record", "reason": "asked", "client": "Cursor" }),
        ),
        call_event("4", "acme", MEMBER, 20, json!({})),
        call_event("5", "globex", OWNER, 0, json!({})),
        call_event("6", "ghost", "mcp@crm", 0, json!({ "operator": true })),
    ] {
        w.h.send(ev).await;
    }
    let db = &w.h.records.db;
    assert_eq!(coll(db, CALLS).count_documents(doc! {}).await.unwrap(), 5);
    let get = async |who: &str, path: &str| {
        let (s, v) = w
            .call(who, Method::GET, &format!("/api/o/acme/mcp/{path}"), None)
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    };
    let all = get(&w.owner, "calls?pageSize=10").await;
    assert_eq!(
        (&all["total"], &all["pageSize"], &all["items"][0]["id"]),
        (&json!(4), &json!(10), &json!("1"))
    );
    for (query, total) in [
        ("result=failed", 1),
        ("result=ok", 3),
        ("kind=write&portal=crm", 1),
        ("tool=list_records", 2),
        ("person=ravi@acme.com", 2),
        ("connection=c1&portal=hr", 0),
    ] {
        assert_eq!(
            get(&w.owner, &format!("calls?{query}")).await["total"],
            total,
            "{query}"
        );
    }
    assert_eq!(
        get(&w.owner, "calls?page=2&pageSize=50").await["items"],
        json!([])
    );
    assert_eq!(get(&w.owner, "calls?pageSize=100").await["pageSize"], 100);
    // A member cannot look at someone else.
    let hers = get(&w.member, "calls?person=asha@acme.com").await;
    assert_eq!(hers["total"], 2);
    assert!(
        hers["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["person"] == MEMBER)
    );

    let month = get(&w.owner, "usage").await;
    assert_eq!(
        month["total"],
        json!({ "calls": 4, "failed": 1, "ms": 25.0, "people": 2,
            "measured": 0, "read": 0, "written": 0, "cost": null })
    );
    assert_eq!(month["perDay"].as_array().unwrap().len(), 30);
    assert_eq!(month["perDay"][29]["calls"], 1);
    assert_eq!(month["perDay"][28]["failed"], 1);
    assert_eq!(
        (&month["tools"][0]["name"], &month["tools"][0]["portal"]),
        (&json!("list_records"), &json!("crm"))
    );
    assert_eq!(month["portals"][0]["name"], "crm");
    assert_eq!(month["clients"][0]["name"], "Claude");
    assert_eq!(get(&w.owner, "usage?days=7").await["total"]["calls"], 3);
    assert_eq!(
        get(&w.owner, "usage?days=90").await["perDay"]
            .as_array()
            .unwrap()
            .len(),
        90
    );
    let hers = get(&w.member, "usage").await;
    assert_eq!(
        (&hers["total"]["calls"], &hers["all"]),
        (&json!(2), &json!(false))
    );
    assert_eq!(hers["people"][0]["name"], MEMBER);
    let (_, empty) = w
        .call(
            &sso("root@dashapp.cloud", true),
            Method::GET,
            "/api/o/globex/mcp/usage?portal=hr",
            None,
        )
        .await;
    assert_eq!(
        empty["total"],
        json!({ "calls": 0, "failed": 0, "ms": 0.0, "people": 0,
            "measured": 0, "read": 0, "written": 0, "cost": null })
    );
    w.drop().await;
}

/// Every portal's tools, for the portals a person may open; a stranger's list is not taken.
#[tokio::test]
async fn the_catalogue_of_tools() {
    let w = world().await;
    // The CRM answers when the MCP portal asks, as it did at the start.
    w.crm
        .send(Envelope::new(
            mcp_access::TOOLS_REQUEST,
            "mcp",
            "",
            "",
            0,
            Value::Null,
        ))
        .await;
    w.sync().await;
    let hr = json!({ "tools": [{ "name": "run_payroll", "description": "Pay everyone.", "inputSchema": { "$ref": "#/x" },
        "kind": "confirm", "managers": true, "generic": false }] });
    w.h.send(Envelope::new("hr.mcp-tools.snapshot", "hr", "", "", 0, hr))
        .await;
    w.h.send(Envelope::new(
        "ghost.mcp-tools.snapshot",
        "ghost",
        "",
        "",
        0,
        json!({ "tools": [] }),
    ))
    .await;
    w.h.send(Envelope::new(
        "logs.mcp-tools.snapshot",
        "logs",
        "",
        "",
        0,
        json!({}),
    ))
    .await;
    let (_, v) = w
        .call(&w.owner, Method::GET, "/api/o/acme/mcp/tools", None)
        .await;
    let common: Vec<&Value> = v["common"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["name"])
        .collect();
    assert!(common.contains(&&json!("list_records")) && common.contains(&&json!("whoami")));
    let ids: Vec<&Value> = v["portals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["id"])
        .collect();
    assert_eq!(ids, ["crm", "hr"]);
    assert_eq!(v["portals"][1]["tools"][0]["inputSchema"]["$ref"], "#/x");
    let (_, v) = w
        .call(&w.member, Method::GET, "/api/o/acme/mcp/tools", None)
        .await;
    assert_eq!(v["portals"].as_array().unwrap().len(), 1);
    w.drop().await;
}

/// The portal's own MCP tools hold a member to their own things, and an AI app cannot change its own rules.
#[tokio::test]
async fn own_tools_over_mcp() {
    let w = world().await;
    w.save_rules(&w.owner, json!({ "who": "everyone" })).await;
    w.connect(&w.member, READ).await;
    w.connect(&w.owner, READ).await;
    w.h.send(call_event("1", "acme", OWNER, 0, json!({}))).await;
    w.h.send(call_event("2", "acme", MEMBER, 0, json!({ "ok": false })))
        .await;
    w.h.send(Envelope::new("crm.mcp-tools.snapshot", "crm", "", "", 0, json!({ "tools": [
        { "name": "move_lead", "description": "Move a lead to another stage.", "kind": "confirm", "generic": false },
        { "name": "lead_stats", "description": "Figures.", "kind": "read", "generic": false }] }))).await;

    let mut hers = w.h.mcp_as("acme", MEMBER, true).await;
    let names: Vec<String> = hers
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(names.contains(&"end_ai_connection".to_owned()));
    assert!(
        !names
            .iter()
            .any(|n| n.contains("save") && n.contains("rule"))
    );
    let list = hers.call("list_ai_connections", json!({})).await.unwrap();
    assert_eq!(list["total"], 1);
    let mut owner = w.h.mcp_as("acme", OWNER, true).await;
    let all = owner
        .call("list_ai_connections", json!({ "ended": true, "page": 1 }))
        .await
        .unwrap();
    assert_eq!(all["total"], 2);
    let his = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["mine"] == true)
        .unwrap()["id"]
        .clone();
    let end = |id: &Value| json!({ "id": id, "reason": "not used any more", "confirm": true });
    assert_eq!(
        hers.call("end_ai_connection", end(&his)).await.unwrap_err(),
        "No such connection."
    );
    let own = &list["items"][0]["id"];
    assert_eq!(
        hers.call("end_ai_connection", end(own)).await.unwrap(),
        json!({ "ended": own })
    );
    owner.call("end_ai_connection", end(&his)).await.unwrap();

    assert_eq!(
        hers.call("ai_usage", json!({ "days": 7 })).await.unwrap()["total"]["calls"],
        1
    );
    assert_eq!(
        owner.call("ai_usage", json!({})).await.unwrap()["total"]["calls"],
        2
    );
    assert_eq!(
        hers.call("list_ai_calls", json!({})).await.unwrap()["total"],
        1
    );
    let failed = owner
        .call(
            "list_ai_calls",
            json!({ "failed": true, "portal": "crm", "page": 1 }),
        )
        .await
        .unwrap();
    assert_eq!(failed["total"], 1);
    let found = hers
        .call("search_ai_tools", json!({ "words": "move a lead" }))
        .await
        .unwrap();
    assert_eq!(
        (&found["total"], &found["items"][0]["name"]),
        (&json!(2), &json!("move_lead"))
    );
    let mut operator = w.h.mcp().await;
    let found = operator
        .call(
            "search_ai_tools",
            json!({ "org": "acme", "words": "payroll" }),
        )
        .await
        .unwrap();
    assert_eq!(found["total"], 0);
    let rules = hers.call("get_ai_rules", json!({})).await.unwrap();
    assert_eq!(rules["who"], "everyone");
    w.drop().await;
}

/// A portal that starts hears the key, the rules and every connection; many asking at once get one answer.
#[tokio::test]
async fn a_portal_that_starts_hears_everything() {
    let w = world().await;
    w.save_rules(&w.owner, json!({ "perHour": 77 })).await;
    let (_, t) = w.connect(&w.owner, READ).await;
    queued(&w.h).await;
    for _ in 0..3 {
        w.h.send(Envelope::new(
            "platform.snapshot.requested",
            "crm",
            "",
            "",
            0,
            json!({}),
        ))
        .await;
    }
    let mut events = Vec::new();
    for _ in 0..200 {
        events.extend(queued(&w.h).await);
        if events.len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // A second answer would follow within the same wait.
    tokio::time::sleep(crate::GATHER * 2).await;
    events.extend(queued(&w.h).await);
    assert_eq!(events.len(), 3, "{events:?}");
    assert!(events[0].data["settings"][0]["perHour"] == 77);
    assert!(events[1].data["grants"][0]["email"] == OWNER);
    assert!(events[2].data["keys"][0]["x"].is_string());
    let late = Harness::new(CRM, true, true).await;
    late.send(org_event("acme", 1, "Acme")).await;
    late.send(member_event("acme", OWNER, "owner", &[], 1))
        .await;
    assert_eq!(
        tool(&late, &t["access_token"], "whoami", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    for ev in events {
        late.send(ev).await;
    }
    let (s, v) = tool(&late, &t["access_token"], "whoami", json!({})).await;
    assert_eq!((s, &said(&v)["callsPerHour"]), (StatusCode::OK, &json!(77)));
    late.drop().await;
    w.drop().await;
}

/// The hourly tidying: what is over says so, unused apps are forgotten.
#[tokio::test]
async fn tidying_marks_what_is_over() {
    let w = world().await;
    let db = w.h.records.db.clone();
    let (_, _) = w.connect(&w.owner, READ).await;
    let body = json!({ "name": "Old token", "portals": ["crm"], "write": false, "days": 7 });
    let (_, v) = w
        .call(&w.owner, Method::POST, "/api/o/acme/mcp/tokens", Some(body))
        .await;
    let token = v["connection"]["id"].as_str().unwrap().to_owned();
    connections::tidy(&w.h.records).await.unwrap();
    assert_eq!(w.connections(&w.owner, "f.status=active").await["total"], 2);

    let long_ago = DateTime::from_millis(store::now_ms() - 40 * 86_400_000);
    let records = coll(&db, "connections");
    records
        .update_one(
            doc! { "_id": &token },
            doc! { "$set": { "values.expiresAt": store::iso(long_ago) } },
        )
        .await
        .unwrap();
    records
        .update_one(
            doc! { "_id": { "$ne": &token } },
            doc! { "$set": { "createdAt": long_ago } },
        )
        .await
        .unwrap();
    coll(&db, REFRESH).delete_many(doc! {}).await.unwrap();
    w.client().await;
    let clients = coll(&db, CLIENTS);
    clients
        .update_many(
            doc! { "usedAt": null },
            doc! { "$set": { "createdAt": long_ago } },
        )
        .await
        .unwrap();
    assert_eq!(clients.count_documents(doc! {}).await.unwrap(), 2);
    w.h.run_schedules().await;
    assert_eq!(clients.count_documents(doc! {}).await.unwrap(), 1);
    let over = w.connections(&w.owner, "f.status=expired").await;
    assert_eq!(over["total"], 2, "{over}");
    let why: Vec<&Value> = over["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["endedWhy"])
        .collect();
    assert!(
        why.contains(&&json!("Its time was over."))
            && why.contains(&&json!("It was not used for 30 days."))
    );
    w.h.send(Envelope::new(
        "superadmin.org.deleted",
        "superadmin",
        "acme",
        "",
        0,
        json!({ "slug": "acme" }),
    ))
    .await;
    w.drop().await;
}

/// The signing key is sealed with the server's secret; a key that cannot be opened is replaced.
#[tokio::test]
async fn the_signing_key_is_sealed() {
    let w = world().await;
    let db = &w.h.records.db;
    let secret = "a-server-secret-of-many-characters";
    let first = store::signer(db, secret).await.unwrap();
    let row = coll(db, SIGNING).find_one(doc! {}).await.unwrap().unwrap();
    assert!(row.get_bool("sealed").unwrap());
    let again = store::signer(db, secret).await.unwrap();
    assert_eq!(first.kid(), again.kid());
    let other = store::signer(db, "another-server-secret-of-many")
        .await
        .unwrap();
    assert_ne!(first.kid(), other.kid());
    assert!(Mcp::default().signer().unwrap_err().contains("not loaded"));
    w.drop().await;
}

#[test]
fn listens_to_what_it_needs() {
    let keys = Mcp::default().bindings();
    for key in [
        "platform.snapshot.requested",
        "*.mcp-calls.created",
        "*.mcp-tools.snapshot",
    ] {
        assert!(keys.contains(&key.to_owned()), "{key}");
    }
}
