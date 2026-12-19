//! MCP for signed-in people (`mcp_access`): the door of `/mcp`, whose tokens open it, and that a call never does more
//! than the person may do in the portal.

use super::{Harness, member_event, org_event, sso};
use crate::error::{ApiError, ApiResult};
use crate::events::Envelope;
use crate::extension::{BoxFuture, Draft, Extension, Via, WriteKind};
use crate::jobs::{JobKind, NewJob};
use crate::mcp::{McpTool, ToolCall};
use crate::mcp_access::{self, Claims, Signer};
use crate::records::{Actor, Records};
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use mongodb::bson::{Document, doc};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const OWNER: &str = "asha@acme.com";
const MEMBER: &str = "ravi@acme.com";

/// Claims of the person in `employee`, and a module only the platform team opens.
fn definition() -> String {
    crate::testdata::OWNED
        .replacen(
            r#"}],
      "kpis""#,
            r#"}, {
        "id": "servers", "name": "Servers", "singular": "Server", "description": "The platform's own.", "titleField": "name",
        "defaultSort": { "field": "createdAt", "dir": "desc" },
        "fields": [{ "key": "name", "label": "Name", "type": "text", "required": true, "list": true },
                   { "key": "region", "label": "Region", "type": "text" }]
      }],
      "kpis""#,
            1,
        )
        .replacen(
            r#""group": "Money" }]"#,
            r#""group": "Money" }, { "id": "servers", "label": "Servers", "kind": "module", "module": "servers", "admin": true }]"#,
            1,
        )
}

/// Nobody writes a claim titled "no" in the web app; the operator's tools may.
struct Desk;

impl Extension for Desk {
    fn before_write<'a>(
        &'a self,
        _records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            if draft.via == Via::Api
                && draft.kind != WriteKind::Delete
                && draft.text("title") == "no"
            {
                return Err(ApiError::forbidden("Not in the web app."));
            }
            Ok(())
        })
    }

    fn jobs(self: Arc<Self>) -> Vec<JobKind> {
        vec![JobKind::manual("tidy-up")]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        vec![
            McpTool::raw(
                "all_claims",
                "Every claim of the organization.",
                json!({ "type": "object" }),
                false,
                |call: ToolCall, _a: Map<String, Value>| async move {
                    Ok(json!({ "by": call.actor.email, "person": call.person.is_some() }))
                },
            ),
            McpTool::raw(
                "my_name",
                "The caller.",
                json!({ "type": "object" }),
                false,
                |call: ToolCall, _a: Map<String, Value>| async move {
                    let p = call.person.expect("a person");
                    Ok(json!({ "email": p.user.email, "manages": p.manages() }))
                },
            )
            .for_members(),
            McpTool::raw(
                "wipe",
                "Wipes it.",
                json!({ "type": "object" }),
                true,
                |_call: ToolCall, _a: Map<String, Value>| async move { Ok(json!("wiped")) },
            )
            .confirmed(),
        ]
    }
}

fn signer() -> Signer {
    Signer::from_seed(&[9; 32]).unwrap()
}

/// `mcp.access.snapshot` as the MCP portal sends it.
pub(super) fn access(data: Value) -> Envelope {
    Envelope::new(mcp_access::EVENT, "mcp", "", "", 0, data)
}

pub(super) async fn harness() -> Harness {
    let h = Harness::with_ext(&definition(), true, true, Some(Arc::new(Desk))).await;
    h.send(org_event("acme", 1, "Acme")).await;
    h.send(org_event("globex", 1, "Globex")).await;
    h.send(member_event("acme", OWNER, "owner", &[], 1)).await;
    h.send(member_event("acme", MEMBER, "member", &["employee"], 1))
        .await;
    h.send(access(json!({ "keys": [signer().public_key()],
        "settings": [{ "org": "acme", "who": "everyone", "version": 1 }] })))
        .await;
    h
}

fn now() -> u64 {
    jsonwebtoken::get_current_timestamp()
}

/// A good access token of `email` in acme for this portal.
fn claims(h: &Harness, email: &str, scope: &str) -> Claims {
    Claims {
        iss: mcp_access::issuer(&h.state.cfg),
        aud: mcp_access::resource(&h.state.cfg, "employee"),
        sub: email.into(),
        name: "Asha".into(),
        org: "acme".into(),
        scope: scope.into(),
        gid: "g1".into(),
        client_id: "c1".into(),
        client: "Claude".into(),
        iat: now(),
        exp: now() + 600,
        jti: "j1".into(),
    }
}

pub(super) fn token(h: &Harness, email: &str, scope: &str) -> String {
    signer().sign(&claims(h, email, scope)).unwrap()
}

fn grant(id: &str, secret: &str, over: Value) -> Value {
    let mut g = json!({ "id": id, "org": "acme", "email": OWNER, "name": "Asha", "client": "Laptop",
        "portals": ["employee"], "write": true, "hash": mcp_access::hash(secret),
        "expiresAt": i64::try_from(now()).unwrap() * 1000 + 60_000, "revoked": false, "version": 1 });
    g.as_object_mut()
        .unwrap()
        .extend(over.as_object().unwrap().clone());
    g
}

/// One JSON-RPC request to `/mcp` over HTTP, as a client without a session sends it.
async fn http(h: &Harness, bearer: Option<&str>, method: &str, params: Value) -> Response {
    let mut req = Request::post("/mcp")
        .header(header::HOST, "localhost")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", "2025-11-25");
    if let Some(t) = bearer {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    h.app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap()
}

async fn text(res: Response) -> String {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// `tools/call` over HTTP: the JSON-RPC answer.
async fn tool(h: &Harness, bearer: &str, name: &str, args: Value) -> Value {
    let res = http(
        h,
        Some(bearer),
        "tools/call",
        json!({ "name": name, "arguments": args }),
    )
    .await;
    let status = res.status();
    let body = text(res).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .find(|v| v["id"] == 1)
        .unwrap_or_else(|| serde_json::from_str(&body).unwrap_or_else(|_| panic!("{body}")))
}

fn answer(v: &Value) -> Value {
    serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap_or("null")).unwrap()
}

pub(super) async fn status(h: &Harness, bearer: &str) -> (StatusCode, String) {
    let res = http(h, Some(bearer), "tools/list", json!({})).await;
    (res.status(), text(res).await)
}

/// Without a token a client learns where to sign in, and nothing else.
#[tokio::test]
async fn says_where_to_sign_in() {
    let h = harness().await;
    let res = http(&h, None, "tools/list", json!({})).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let www = res.headers()[header::WWW_AUTHENTICATE]
        .to_str()
        .unwrap()
        .to_owned();
    let base = h.state.cfg.app_url("employee");
    assert!(
        www.contains(&format!(
            "resource_metadata=\"{base}/.well-known/oauth-protected-resource/mcp\""
        )) && !www.contains("error="),
        "{www}"
    );
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ] {
        let (s, meta) = h.get(path).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(meta["resource"], format!("{base}/mcp"));
        assert_eq!(
            meta["authorization_servers"],
            json!([h.state.cfg.app_url("mcp")])
        );
        assert_eq!(meta["scopes_supported"], json!(["mcp:read", "mcp:write"]));
    }
    // Other discovery names are answered with 404, not with the web app.
    let (s, _) = h.get("/.well-known/openid-configuration").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    h.drop().await;
}

/// Only a token of our key, our issuer, this portal and this moment opens the door.
#[tokio::test]
async fn refuses_tokens_that_are_not_for_here_and_now() {
    let h = harness().await;
    let good = token(&h, OWNER, "mcp:read mcp:write");
    assert_eq!(status(&h, &good).await.0, StatusCode::OK);
    let bad = |change: fn(&mut Claims)| {
        let mut c = claims(&h, OWNER, "mcp:read");
        change(&mut c);
        signer().sign(&c).unwrap()
    };
    let stranger = Signer::from_seed(&[1; 32]).unwrap();
    for (what, t) in [
        ("expired", bad(|c| c.exp = c.iat - 60)),
        (
            "another portal's",
            bad(|c| c.aud = c.aud.replace("9115", "9105")),
        ),
        (
            "another issuer's",
            bad(|c| c.iss = "https://evil.example".into()),
        ),
        (
            "another key's",
            stranger.sign(&claims(&h, OWNER, "mcp:read")).unwrap(),
        ),
        ("a sign-in cookie", sso(OWNER, true)),
        ("garbage", "garbage".to_owned()),
        ("an unknown personal token", "dash_pat_nope".to_owned()),
        ("a changed token", format!("{}x", &good[..good.len() - 1])),
    ] {
        let res = http(&h, Some(&t), "tools/list", json!({})).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{what}");
        let www = res.headers()[header::WWW_AUTHENTICATE].to_str().unwrap();
        assert!(www.contains("error=\"invalid_token\""), "{what}: {www}");
    }
    // An MCP token is no sign-in to the portal itself.
    let (s, _) = h
        .call_with(
            axum::http::Method::GET,
            "/api/session",
            None,
            None,
            &[("authorization", &format!("Bearer {good}"))],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    h.drop().await;
}

/// A new list of keys replaces the old one: a token signed with a key that is gone opens nothing.
#[tokio::test]
async fn a_replaced_key_stops_working() {
    let h = harness().await;
    let asha = token(&h, OWNER, "mcp:read");
    assert_eq!(status(&h, &asha).await.0, StatusCode::OK);
    let fresh = Signer::from_seed(&[5; 32]).unwrap();
    h.send(access(json!({ "keys": [fresh.public_key()] })))
        .await;
    assert_eq!(status(&h, &asha).await.0, StatusCode::UNAUTHORIZED);
    h.drop().await;
}

/// Only the MCP portal may hand out keys, settings and connections.
#[tokio::test]
async fn believes_only_the_mcp_portal() {
    let h = harness().await;
    let stranger = Signer::from_seed(&[1; 32]).unwrap();
    let mut ev = access(json!({ "keys": [stranger.public_key()] }));
    ev.source = "crm".into();
    h.send(ev.clone()).await;
    assert!(crate::events::check_sender(&ev, mcp_access::EVENT).is_err());
    let t = stranger.sign(&claims(&h, OWNER, "mcp:read")).unwrap();
    assert_eq!(status(&h, &t).await.0, StatusCode::UNAUTHORIZED);
    // An older version never brings back what a newer one changed.
    h.send(access(
        json!({ "settings": [{ "org": "acme", "enabled": false, "version": 5 }] }),
    ))
    .await;
    h.send(access(
        json!({ "settings": [{ "org": "acme", "enabled": true, "version": 4 }] }),
    ))
    .await;
    assert!(
        !mcp_access::settings(&h.records.db, "acme")
            .await
            .unwrap()
            .enabled
    );
    h.drop().await;
}

#[tokio::test]
async fn personal_tokens_work_until_they_expire_or_are_revoked() {
    let h = harness().await;
    let list = json!({ "grants": [
        grant("p1", "dash_pat_good", json!({})),
        grant("p2", "dash_pat_old", json!({ "expiresAt": 1 })),
        grant("p3", "dash_pat_gone", json!({ "revoked": true })),
        grant("p4", "dash_pat_hr", json!({ "portals": ["hr"] })),
        grant("p5", "dash_pat_read", json!({ "write": false })),
        grant("p6", "dash_pat_globex", json!({ "org": "globex" })),
    ] });
    h.send(access(list)).await;
    let me = answer(&tool(&h, "dash_pat_good", "whoami", json!({})).await);
    assert_eq!(me["person"]["email"], OWNER);
    assert_eq!(me["organization"]["role"], "owner");
    assert_eq!(me["access"], "read and write");
    assert_eq!(me["connection"], "Laptop");
    assert_eq!(status(&h, "dash_pat_old").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        status(&h, "dash_pat_gone").await.0,
        StatusCode::UNAUTHORIZED
    );
    let (s, why) = status(&h, "dash_pat_hr").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(why.contains("not for Employee"), "{why}");
    // A token for an organization the person is not in opens nothing.
    assert_eq!(status(&h, "dash_pat_globex").await.0, StatusCode::FORBIDDEN);
    let no = tool(
        &h,
        "dash_pat_read",
        "create_record",
        json!({ "module": "claims", "values": { "title": "Taxi" }, "reason": "trying to write" }),
    )
    .await;
    assert!(
        no["error"]["message"]
            .as_str()
            .unwrap()
            .contains("may only read"),
        "{no}"
    );

    // Revoked in the MCP portal: stops with the event, whatever arrives late.
    h.send(access(json!({ "grants": [grant("p1", "dash_pat_good", json!({ "revoked": true, "version": 2 }))] })))
        .await;
    h.send(access(
        json!({ "grants": [grant("p1", "dash_pat_good", json!({}))] }),
    ))
    .await;
    assert_eq!(
        status(&h, "dash_pat_good").await.0,
        StatusCode::UNAUTHORIZED
    );
    // The token itself is stored nowhere.
    let stored = h
        .records
        .db
        .collection::<Document>(mcp_access::GRANTS)
        .find_one(doc! { "_id": "p1" })
        .await
        .unwrap()
        .unwrap();
    assert!(!stored.to_string().contains("dash_pat_good"));
    h.drop().await;
}

/// A revoked connection stops before its access token runs out, and one for someone else never works.
#[tokio::test]
async fn revoked_connections_stop_at_once() {
    let h = harness().await;
    let t = token(&h, OWNER, "mcp:read mcp:write");
    assert_eq!(status(&h, &t).await.0, StatusCode::OK);
    h.send(access(
        json!({ "grants": [grant("g1", "x", json!({ "hash": null, "write": false }))] }),
    ))
    .await;
    // What the connection was granted wins over what a token says.
    let me = answer(&tool(&h, &t, "whoami", json!({})).await);
    assert_eq!(me["access"], "read only");
    h.send(access(
        json!({ "grants": [grant("g1", "x", json!({ "hash": null, "revoked": true, "version": 2 }))] }),
    ))
    .await;
    let (s, why) = status(&h, &t).await;
    assert_eq!(
        (s, why.as_str()),
        (StatusCode::UNAUTHORIZED, "This connection was removed.")
    );
    h.drop().await;
}

/// Membership, the portal and the organization's state are looked up on every call.
#[tokio::test]
async fn removed_members_and_suspended_organizations_are_out() {
    let h = harness().await;
    let (asha, ravi) = (token(&h, OWNER, "mcp:read"), token(&h, MEMBER, "mcp:read"));
    assert_eq!(status(&h, &ravi).await.0, StatusCode::OK);
    h.send(member_event("acme", MEMBER, "member", &["crm"], 2))
        .await;
    assert_eq!(
        status(&h, &ravi).await.0,
        StatusCode::FORBIDDEN,
        "lost the portal"
    );
    h.send(member_event("acme", MEMBER, "member", &["employee"], 3))
        .await;
    assert_eq!(status(&h, &ravi).await.0, StatusCode::OK);
    h.send(Envelope::new(
        "superadmin.member.removed",
        "superadmin",
        "acme",
        "",
        0,
        json!({ "org": "acme", "email": MEMBER }),
    ))
    .await;
    assert_eq!(status(&h, &ravi).await.0, StatusCode::FORBIDDEN, "removed");

    let mut off = org_event("acme", 2, "Acme");
    off.data["status"] = json!("suspended");
    h.send(off).await;
    assert_eq!(
        status(&h, &asha).await.0,
        StatusCode::FORBIDDEN,
        "suspended"
    );

    // A platform admin without a membership has no access over MCP.
    let root = token(&h, "root@dashapp.cloud", "mcp:read");
    assert_eq!(status(&h, &root).await.0, StatusCode::FORBIDDEN);
    h.drop().await;
}

#[tokio::test]
async fn an_organization_closes_mcp_for_portals_people_or_writes() {
    let h = harness().await;
    let (asha, ravi) = (
        token(&h, OWNER, "mcp:read mcp:write"),
        token(&h, MEMBER, "mcp:read"),
    );
    let set = async |version: i64, mut s: Value| {
        s["org"] = json!("acme");
        s["version"] = json!(version);
        h.send(access(json!({ "settings": [s] }))).await;
    };
    set(2, json!({ "who": "admins" })).await;
    assert_eq!(status(&h, &asha).await.0, StatusCode::OK);
    let (s, why) = status(&h, &ravi).await;
    assert!(
        s == StatusCode::FORBIDDEN && why.contains("Only owners and admins of Acme"),
        "{why}"
    );
    set(3, json!({ "portals": ["crm"] })).await;
    assert!(
        status(&h, &asha)
            .await
            .1
            .contains("does not allow AI apps in Employee")
    );
    set(4, json!({ "enabled": false })).await;
    assert!(
        status(&h, &asha)
            .await
            .1
            .contains("turned AI apps (MCP) off")
    );
    set(5, json!({ "readOnly": true })).await;
    let no = tool(&h, &asha, "create_record",
        json!({ "module": "claims", "values": { "title": "Taxi", "employee": OWNER }, "reason": "a taxi ride" })).await;
    assert_eq!(
        no["error"]["message"],
        "Acme lets AI apps only read. Nothing was changed."
    );
    set(
        6,
        json!({ "blockedTools": ["*.create_record", "crm.refund"] }),
    )
    .await;
    let no = tool(&h, &asha, "create_record",
        json!({ "module": "claims", "values": { "title": "Taxi", "employee": OWNER }, "reason": "a taxi ride" })).await;
    assert_eq!(
        no["error"]["message"],
        "Acme has switched create_record off for AI apps."
    );
    set(7, json!({ "perHour": 2 })).await;
    let mut last = Value::Null;
    for _ in 0..4 {
        last = tool(&h, &asha, "whoami", json!({})).await;
    }
    assert!(
        last["error"]["message"]
            .as_str()
            .unwrap()
            .contains("2 calls"),
        "{last}"
    );
    h.drop().await;
}

/// Reads and writes of a member are exactly theirs: own records, stamped with their name, under the web app's rules.
#[tokio::test]
async fn a_member_has_their_own_access_and_no_more() {
    let h = harness().await;
    let claim = |title: &str, who: &str| {
        json!({ "title": title, "employee": who })
            .as_object()
            .unwrap()
            .clone()
    };
    let hers = h
        .records
        .create(
            "acme",
            "claims",
            &claim("Hotel", OWNER),
            None,
            &Actor::person(OWNER),
        )
        .await
        .unwrap();
    let other = h
        .records
        .create(
            "globex",
            "claims",
            &claim("Secret", MEMBER),
            None,
            &Actor::person("x@globex.com"),
        )
        .await
        .unwrap();
    let mut mcp = h.mcp_as("acme", MEMBER, true).await;
    // Someone else's name is replaced by their own, as in the web app, and history names them.
    let mine = mcp
        .call(
            "create_record",
            json!({ "module": "claims", "reason": "my taxi",
            "values": { "title": "Taxi", "employee": OWNER } }),
        )
        .await
        .unwrap();
    assert_eq!(mine["values"]["employee"], MEMBER);
    assert_eq!(mine["createdBy"], MEMBER);
    let list = mcp
        .call("list_records", json!({ "module": "claims" }))
        .await
        .unwrap();
    assert_eq!(list["total"], 1, "{list}");
    assert_eq!(list["items"][0]["values"]["title"], "Taxi");
    for id in [&hers.id, &other.id] {
        let args = |more: Value| {
            let mut a = json!({ "module": "claims", "id": id });
            a.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            a
        };
        let why = "not my record";
        assert_eq!(
            mcp.call("get_record", args(json!({}))).await.unwrap_err(),
            "No such record."
        );
        assert_eq!(
            mcp.call(
                "update_record",
                args(json!({ "values": { "title": "x" }, "expected_version": 1, "reason": why }))
            )
            .await
            .unwrap_err(),
            "No such record."
        );
        assert_eq!(
            mcp.call(
                "delete_record",
                args(json!({ "expected_version": 1, "reason": why, "confirm": true }))
            )
            .await
            .unwrap_err(),
            "No such record."
        );
    }
    let total = mcp.call("summary", json!({})).await.unwrap();
    assert_eq!(total["kpis"][0]["value"], 0.0, "{total}");
    // The portal's own rules for people hold.
    let err = mcp
        .call(
            "create_record",
            json!({ "module": "claims", "reason": "try it", "values": { "title": "no" } }),
        )
        .await
        .unwrap_err();
    assert_eq!(err, "Not in the web app.");
    // Deleting needs the user's yes.
    let id = mine["id"].as_str().unwrap();
    let del =
        json!({ "module": "claims", "id": id, "expected_version": 1, "reason": "made twice" });
    assert!(
        mcp.call("delete_record", del.clone())
            .await
            .unwrap_err()
            .contains("hard to undo")
    );
    let mut yes = del;
    yes["confirm"] = json!(true);
    mcp.call("delete_record", yes).await.unwrap();

    // Not another organization, not the platform's own records, not tools for owners and admins.
    let err = mcp
        .call(
            "list_records",
            json!({ "org": "globex", "module": "claims" }),
        )
        .await
        .unwrap_err();
    assert!(err.contains("only in the organization acme"), "{err}");
    let err = mcp
        .call("list_records", json!({ "module": "servers" }))
        .await
        .unwrap_err();
    assert!(err.contains("platform team only"), "{err}");
    assert!(
        mcp.call(
            "create_record",
            json!({ "module": "servers", "values": { "name": "s" }, "reason": "try it" })
        )
        .await
        .unwrap_err()
        .contains("platform team only")
    );
    for name in ["get_org_lists", "all_claims"] {
        let err = mcp.call(name, json!({})).await.unwrap_err();
        assert!(
            err.contains("Only owners and admins of Acme"),
            "{name}: {err}"
        );
    }
    assert_eq!(
        mcp.call("my_name", json!({})).await.unwrap(),
        json!({ "email": MEMBER, "manages": false })
    );
    let orgs = mcp.call("list_organizations", json!({})).await.unwrap();
    assert_eq!(
        orgs,
        json!([{ "slug": "acme", "name": "Acme", "status": "active", "role": "member" }])
    );
    let about = mcp.call("describe_portal", json!({})).await.unwrap();
    assert_eq!(about["modules"].as_array().unwrap().len(), 1);
    assert!(!about["tools"].to_string().contains("all_claims"));
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(names.contains(&"my_name".into()) && names.contains(&"create_record".into()));
    for hidden in ["all_claims", "wipe", "save_org_list"] {
        assert!(!names.contains(&hidden.into()), "{hidden}");
    }
    h.drop().await;
}

/// Background jobs over MCP: a member sees and stops their own.
#[tokio::test]
async fn members_see_only_their_own_jobs() {
    let h = harness().await;
    let job = h
        .records
        .jobs()
        .start("acme", NewJob::new("tidy-up", "Tidy", OWNER))
        .await
        .unwrap();
    let own = h
        .records
        .jobs()
        .start("acme", NewJob::new("tidy-up", "Mine", MEMBER))
        .await
        .unwrap();
    let mut mcp = h.mcp_as("acme", MEMBER, true).await;
    assert_eq!(mcp.call("list_jobs", json!({})).await.unwrap()["total"], 1);
    assert!(
        mcp.call("get_job_status", json!({ "id": job.id }))
            .await
            .is_err()
    );
    let stop = |id: &str| json!({ "id": id, "reason": "no longer needed", "confirm": true });
    assert!(mcp.call("cancel_job", stop(&job.id)).await.is_err());
    assert_eq!(
        mcp.call("cancel_job", stop(&own.id)).await.unwrap()["status"],
        "cancelled"
    );
    let mut all = h.mcp_as("acme", OWNER, false).await;
    assert_eq!(all.call("list_jobs", json!({})).await.unwrap()["total"], 2);
    h.drop().await;
}

/// An owner gets the portal's own tools; a read connection is never shown or given a write tool.
#[tokio::test]
async fn scopes_decide_which_tools_there_are() {
    let h = harness().await;
    let mut read = h.mcp_as("acme", OWNER, false).await;
    let tools = read.tools().await;
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true),
        "{tools:?}"
    );
    let list = tools.iter().find(|t| t["name"] == "list_records").unwrap();
    assert!(
        !list["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("org"))
    );
    let said = read.call("all_claims", json!({})).await.unwrap();
    assert_eq!(said, json!({ "by": OWNER, "person": true }));
    let wipe = json!({ "reason": "asked to", "confirm": true });
    assert!(
        read.call("wipe", wipe.clone())
            .await
            .unwrap_err()
            .contains("may only read")
    );
    let mut write = h.mcp_as("acme", OWNER, true).await;
    let tools = write.tools().await;
    let wipe_tool = tools.iter().find(|t| t["name"] == "wipe").unwrap();
    assert_eq!(wipe_tool["annotations"]["destructiveHint"], true);
    assert!(
        write
            .call("wipe", json!({ "reason": "asked to" }))
            .await
            .unwrap_err()
            .contains("hard to undo")
    );
    assert_eq!(write.call("wipe", wipe).await.unwrap(), "wiped");
    h.drop().await;
}

/// The operator's token works as before: every organization, as `mcp@<portal>`, under the operator's rules.
#[tokio::test]
async fn the_operator_keeps_working() {
    let h = harness().await;
    let mut state = h.state.clone();
    let secret = "an-operator-token-of-48-characters-or-so";
    let mut cfg = (*state.cfg).clone();
    cfg.mcp_token = Some(secret.into());
    state.cfg = Arc::new(cfg);
    let h = Harness {
        app: crate::app(state.clone()),
        state,
        records: h.records.clone(),
    };
    let orgs = answer(&tool(&h, secret, "list_organizations", json!({})).await);
    assert_eq!(orgs.as_array().unwrap().len(), 2);
    assert_eq!(
        status(&h, "another-operator-token-of-48-characters")
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let made = answer(
        &tool(
            &h,
            secret,
            "create_record",
            json!({ "org": "globex", "module": "claims", "reason": "asked by mail",
            "values": { "title": "no", "employee": "x@globex.com" } }),
        )
        .await,
    );
    assert_eq!(made["createdBy"], "mcp@employee");
    let gone = tool(
        &h,
        secret,
        "delete_record",
        json!({ "org": "globex", "module": "claims", "id": made["id"],
        "expected_version": 1, "reason": "asked by mail" }),
    )
    .await;
    assert_eq!(answer(&gone)["deleted"], made["id"]);
    h.drop().await;
}

/// Every call is told to the MCP portal: who, which app, what and how it went, never the arguments.
#[tokio::test]
async fn calls_are_noted_without_their_arguments() {
    let h = harness().await;
    let mut mcp = h.mcp_as("acme", MEMBER, true).await;
    mcp.call(
        "create_record",
        json!({ "module": "claims", "reason": "my taxi",
        "values": { "title": "Top secret taxi" } }),
    )
    .await
    .unwrap();
    mcp.call("all_claims", json!({})).await.unwrap_err();
    use futures::TryStreamExt;
    let rows: Vec<Document> = h
        .records
        .db
        .collection::<Document>(crate::events::OUTBOX)
        .find(doc! { "routingKey": "employee.mcp-calls.created" })
        .sort(doc! { "createdAt": 1 })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    let ev: Envelope = serde_json::from_str(rows[0].get_str("body").unwrap()).unwrap();
    assert_eq!((ev.org_id.as_str(), ev.actor.as_str()), ("acme", MEMBER));
    let v = &ev.data["values"];
    assert_eq!(v["tool"], "create_record");
    assert_eq!(
        (&v["kind"], &v["module"], &v["ok"]),
        (&json!("write"), &json!("claims"), &json!(true))
    );
    assert_eq!(
        (&v["client"], &v["reason"]),
        (&json!("Harness"), &json!("my taxi"))
    );
    // How long both were is told, for what the call costs.
    assert!(v["askedChars"].as_u64().unwrap() > 60, "{v}");
    assert!(v["answerChars"].as_u64().unwrap() > 60, "{v}");
    assert!(!rows[0].to_string().contains("Top secret"));
    assert!(rows[1].to_string().contains("Only owners and admins"));
    let audit = h
        .records
        .db
        .collection::<Document>("_mcp_audit")
        .find_one(doc! { "tool": "create_record" })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(audit.get_str("by").unwrap(), MEMBER);
    h.drop().await;
}

/// The MCP portal asks for the tools of every portal and gets them all, marked.
#[tokio::test]
async fn portals_tell_their_tools() {
    let h = harness().await;
    h.send(Envelope::new(
        mcp_access::TOOLS_REQUEST,
        "mcp",
        "",
        "",
        0,
        json!({}),
    ))
    .await;
    let row = h
        .records
        .db
        .collection::<Document>(crate::events::OUTBOX)
        .find_one(doc! { "routingKey": "employee.mcp-tools.snapshot" })
        .await
        .unwrap()
        .unwrap();
    let ev: Envelope = serde_json::from_str(row.get_str("body").unwrap()).unwrap();
    let tools = ev.data["tools"].as_array().unwrap();
    let of = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap();
    assert_eq!(
        (&of("list_records")["kind"], &of("list_records")["generic"]),
        (&json!("read"), &json!(true))
    );
    assert_eq!(of("delete_record")["kind"], "confirm");
    assert_eq!(
        (&of("wipe")["kind"], &of("wipe")["managers"]),
        (&json!("confirm"), &json!(true))
    );
    assert_eq!(of("my_name")["managers"], false);
    assert_eq!(of("list_jobs")["generic"], false);
    assert_eq!(
        of("wipe")["inputSchema"]["properties"]["confirm"]["type"],
        "boolean"
    );
    h.drop().await;
}
