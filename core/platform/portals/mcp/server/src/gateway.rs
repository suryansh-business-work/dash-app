//! One connector for every portal. An AI app that is connected to this portal finds the tools of all the portals the
//! person may use (`search_ai_tools`, `list_portal_tools`, `describe_ai_tool`) and runs them (`call_portal_tool` to
//! read, `change_in_portal` to change). Each call goes to that portal's own `/mcp` as the same person, with a signed
//! token of one minute for that portal alone. So the portal checks everything it always checks: the person's access, the
//! organization's rules, the limits, the reason, the yes for risky steps, and it writes the call in its own log.
//! What the gateway adds: the connection must have been made for that portal, and the guard looks at what is sent and
//! at what comes back ([`crate::guard`]).

use crate::coverage::ENGINES;
use crate::{Mcp, guard, tools as catalogue};
use axum::http::StatusCode;
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::BoxFuture;
use portal_engine::http::AppState;
use portal_engine::mcp::ToolCall;
use portal_engine::mcp_access::{self, Claims, SCOPE_READ, SCOPE_WRITE};
use portal_engine::seal::token;
use serde_json::{Map, Value, json};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// How long the token for one call works, in seconds.
const TTL: u64 = 60;
/// The protocol version the portals' `/mcp` is spoken in.
const PROTOCOL: &str = "2025-11-25";
/// The engine's tools that have no `org`.
const WITHOUT_ORG: [&str; 2] = ["list_organizations", "whoami"];

/// One request to a portal's `/mcp`.
pub struct Hit {
    pub url: String,
    pub token: String,
    pub body: Value,
}

/// Sends it and answers the status and the text of the answer. The portals' own address in production; a test points
/// it at a portal that runs in the same process.
pub type Hop = Arc<dyn Fn(Hit) -> BoxFuture<'static, Result<(u16, String), String>> + Send + Sync>;

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
});

/// Over the network.
pub fn web() -> Hop {
    Arc::new(|hit: Hit| {
        Box::pin(async move {
            let res = CLIENT
                .post(&hit.url)
                .bearer_auth(&hit.token)
                .header("accept", "application/json, text/event-stream")
                .header("mcp-protocol-version", PROTOCOL)
                .json(&hit.body)
                .send()
                .await
                .map_err(|e| e.without_url().to_string())?;
            let status = res.status().as_u16();
            let text = res.text().await.map_err(|e| e.to_string())?;
            Ok((status, text))
        })
    })
}

/// What a caller asks the gateway to run.
pub struct Ask {
    pub portal: String,
    pub tool: String,
    pub arguments: Map<String, Value>,
    /// It changes data.
    pub writes: bool,
    /// The user said yes to this exact change.
    pub confirm: bool,
}

/// The name of a portal that tools can be run in.
fn named(id: &str) -> ApiResult<String> {
    if id == "mcp" {
        return Err(ApiError::bad_request(
            "These are the tools of this portal: call them directly.",
        ));
    }
    catalog().app(id).map(|a| a.name.clone()).ok_or_else(|| {
        ApiError::bad_request(format!(
            "There is no portal {id}. search_ai_tools shows the portals."
        ))
    })
}

/// A portal's tools as it told them, and the ones every portal has: `(name, tools)`.
async fn told(call: &ToolCall, portal: &str) -> ApiResult<(String, Vec<Value>)> {
    let name = named(portal)?;
    let person = call.person.as_ref();
    if person.is_some_and(|p| !p.access.portals.iter().any(|a| a == portal)) {
        return Err(ApiError::forbidden(format!(
            "You have no access to {name} in {}.",
            person.map_or("", |p| p.access.name.as_str())
        )));
    }
    let all = catalogue::catalogue(&call.state.records, &[portal.to_owned()]).await?;
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let own = list(&all["portals"][0]["tools"]);
    if all["portals"][0].is_null() {
        return Err(ApiError::not_found(format!(
            "{name} has not told its tools yet. Try again in a minute."
        )));
    }
    Ok((name, [own, list(&all["common"])].concat()))
}

async fn find(call: &ToolCall, portal: &str, tool: &str) -> ApiResult<Value> {
    let (name, tools) = told(call, portal).await?;
    tools
        .into_iter()
        .find(|t| t["name"] == tool)
        .ok_or_else(|| {
            ApiError::not_found(format!(
                "{name} has no tool {tool}. list_portal_tools shows what it has."
            ))
        })
}

/// The tools of one portal: name, kind and what it does in a line.
pub async fn list(call: &ToolCall, portal: &str) -> ApiResult<Value> {
    let (name, tools) = told(call, portal).await?;
    let items: Vec<Value> = tools
        .iter()
        .map(|t| {
            let about = t["description"].as_str().unwrap_or_default();
            json!({ "name": t["name"], "kind": t["kind"], "managers": t["managers"],
                "about": about.lines().next().unwrap_or_default() })
        })
        .collect();
    Ok(json!({ "portal": portal, "name": name, "total": items.len(), "tools": items }))
}

/// One tool with the values it takes. The gateway fills in `org`, `reason` and `confirm`.
pub async fn describe(call: &ToolCall, portal: &str, tool: &str) -> ApiResult<Value> {
    let t = find(call, portal, tool).await?;
    let mut schema = t["inputSchema"].clone();
    if let Some(props) = schema["properties"].as_object_mut() {
        props.retain(|k, _| !ENGINES.contains(&k.as_str()));
    }
    if let Some(required) = schema["required"].as_array_mut() {
        required.retain(|k| !ENGINES.iter().any(|e| k == e));
    }
    let how = if t["kind"] == "read" {
        "call_portal_tool"
    } else {
        "change_in_portal"
    };
    Ok(
        json!({ "portal": portal, "name": t["name"], "description": t["description"], "kind": t["kind"],
        "managers": t["managers"], "arguments": schema,
        "use": format!("{how} with portal, tool and these values as arguments. org, reason and confirm are filled in for you.") }),
    )
}

/// The answer of a portal's `/mcp`: JSON, or the one event of an event stream.
fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok().or_else(|| {
        text.lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
            .find(|v| v["id"] == 1)
    })
}

/// What a refusal of a portal says, when it says anything.
fn why(text: &str) -> Option<String> {
    let v: Value = serde_json::from_str(text).ok()?;
    ["error_description", "error", "message"]
        .iter()
        .find_map(|k| v[*k].as_str())
        .map(str::to_owned)
}

/// The tool's answer from what the portal sent back.
fn answer(name: &str, status: u16, text: &str) -> ApiResult<Value> {
    if matches!(status, 401 | 403) {
        let said = why(text).unwrap_or_else(|| format!("{name} did not let this call in."));
        return Err(ApiError::forbidden(said));
    }
    let rpc = parse(text).filter(|_| (200..300).contains(&status));
    let Some(rpc) = rpc else {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!("{name} gave no usable answer ({status})."),
        ));
    };
    if let Some(e) = rpc.get("error") {
        let said = e["message"].as_str().unwrap_or("The call was refused.");
        return Err(ApiError::bad_request(said));
    }
    let said = rpc["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    if rpc["result"]["isError"] == true {
        return Err(ApiError::bad_request(said));
    }
    Ok(serde_json::from_str(said).unwrap_or_else(|_| Value::String(said.to_owned())))
}

fn seconds() -> u64 {
    u64::try_from(crate::store::now_ms() / 1000).unwrap_or(0)
}

/// Runs a tool of another portal as the person who called, and answers what the portal answered.
pub async fn run(me: &Mcp, call: &ToolCall, ask: Ask) -> ApiResult<Value> {
    let Some(person) = call.person.as_ref() else {
        return Err(ApiError::forbidden(
            "The gateway works for signed-in people. The operator's token uses each portal's own address.",
        ));
    };
    let records = &call.state.records;
    let t = find(call, &ask.portal, &ask.tool).await?;
    let name = named(&ask.portal)?;
    let grant = mcp_access::grant(&records.db, &person.connection)
        .await?
        .filter(|g| !g.revoked && g.org == call.org)
        .ok_or_else(|| ApiError::forbidden("This connection no longer works."))?;
    if !grant.portals.contains(&ask.portal) {
        return Err(ApiError::forbidden(format!(
            "This connection was not made for {name}. Connect again with {name} ticked, or make a token for it."
        )));
    }
    let kind = t["kind"].as_str().unwrap_or("read");
    if (kind != "read") != ask.writes {
        let (right, use_it) = if ask.writes {
            ("only reads", "call_portal_tool")
        } else {
            ("changes data", "change_in_portal")
        };
        return Err(ApiError::bad_request(format!(
            "{} {right}: use {use_it}.",
            ask.tool
        )));
    }
    if t["managers"] == true && !person.manages() {
        return Err(ApiError::forbidden(format!(
            "{} is for owners and admins of {}.",
            ask.tool, person.access.name
        )));
    }
    if ask.writes && !person.write {
        return Err(ApiError::forbidden(if person.read_only {
            "The organization allows AI apps only to read.".to_owned()
        } else {
            "This connection may only read. Connect again and allow changes, or make a token that may change data."
                .to_owned()
        }));
    }
    let reason = call.reason.as_deref();
    let relayed = Relay {
        org: &call.org,
        email: &person.user.email,
        name: &person.user.name,
        gid: &person.connection,
        client: &person.client,
        portal: &ask.portal,
        portal_name: &name,
        tool: &ask.tool,
        kind,
        arguments: ask.arguments,
        writes: ask.writes,
        confirm: ask.confirm,
        reason,
    };
    relay(me, &call.state, relayed).await
}

/// One call to send to a portal's `/mcp` as a person, with a signed token of one minute for that portal alone.
pub struct Relay<'a> {
    pub org: &'a str,
    pub email: &'a str,
    pub name: &'a str,
    /// The connection or shared connector the portal writes in its log.
    pub gid: &'a str,
    pub client: &'a str,
    pub portal: &'a str,
    pub portal_name: &'a str,
    pub tool: &'a str,
    /// `read`, `write` or `confirm`, as the portal told it.
    pub kind: &'a str,
    pub arguments: Map<String, Value>,
    pub writes: bool,
    pub confirm: bool,
    pub reason: Option<&'a str>,
}

/// Looks at what is sent (the guard), sends it, looks at what comes back, and answers the portal's answer.
pub async fn relay(me: &Mcp, state: &AppState, r: Relay<'_>) -> ApiResult<Value> {
    let (name, kind, ask_portal, ask_tool) = (r.portal_name, r.kind, r.portal, r.tool);
    let records = &state.records;
    let (writes, confirm) = (r.writes, r.confirm);
    let mode = guard::mode(records, r.org).await?;
    let sent = if mode == guard::Mode::Off {
        Vec::new()
    } else {
        guard::scan(&Value::Object(r.arguments.clone()))
    };
    if mode == guard::Mode::Block && sent.iter().any(|f| f.blocking) {
        return Err(guard::refusal(&sent));
    }

    let mut args = r.arguments;
    for engine in ENGINES {
        args.remove(engine);
    }
    if !WITHOUT_ORG.contains(&ask_tool) {
        args.insert("org".into(), json!(r.org));
    }
    if writes {
        args.insert("reason".into(), json!(r.reason));
    }
    if kind == "confirm" && confirm {
        args.insert("confirm".into(), json!(true));
    }
    let now = seconds();
    let scope = if writes {
        format!("{SCOPE_READ} {SCOPE_WRITE}")
    } else {
        SCOPE_READ.to_owned()
    };
    let claims = Claims {
        iss: mcp_access::issuer(&state.cfg),
        aud: mcp_access::resource(&state.cfg, ask_portal),
        sub: r.email.to_owned(),
        name: r.name.to_owned(),
        org: r.org.to_owned(),
        scope,
        gid: r.gid.to_owned(),
        client_id: "gateway".into(),
        client: r.client.to_owned(),
        iat: now,
        exp: now + TTL,
        jti: token(12),
    };
    let signed = me
        .signer()
        .and_then(|s| s.sign(&claims))
        .map_err(|e| ApiError::internal(&e))?;
    let hit = Hit {
        url: claims.aud,
        token: signed,
        body: json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": ask_tool, "arguments": args } }),
    };
    let hop = me.hop.clone().unwrap_or_else(web);
    let (status, text) = hop(hit).await.map_err(|e| {
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!("{name} could not be reached: {e}"),
        )
    })?;
    let result = answer(name, status, &text)?;

    let (result, stripped, found) = if mode == guard::Mode::Off {
        (result, 0, Vec::new())
    } else {
        let (result, stripped) = guard::clean(result);
        let found = guard::scan(&result);
        (result, stripped, found)
    };
    let mut note = guard::report(&found, stripped);
    if !sent.is_empty() {
        if note.is_null() {
            note = json!({});
        }
        note["sent"] = json!(sent);
    }
    let mut out = json!({ "portal": ask_portal, "tool": ask_tool, "result": result });
    if !note.is_null() {
        out["guard"] = note;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_from_json_or_a_stream() {
        let said =
            |text: &str| json!({ "result": { "content": [{ "type": "text", "text": text }] } });
        let one = said("{\"a\":1}");
        let streamed = format!(
            "event: message\nid: 0\ndata: {}\n\n",
            one.clone()
                .to_string()
                .replace("\"result\"", "\"id\":1,\"result\"")
        );
        assert_eq!(parse(&one.to_string()), Some(one));
        assert_eq!(
            parse(&streamed).unwrap()["result"]["content"][0]["text"],
            "{\"a\":1}"
        );
        assert_eq!(parse("nonsense"), None);

        let ok = |text: &str| answer("CRM", 200, &said(text).to_string());
        assert_eq!(ok("{\"a\":1}").unwrap(), json!({ "a": 1 }));
        assert_eq!(ok("plain words").unwrap(), json!("plain words"));
        let refused = json!({ "result": { "isError": true, "content": [{ "text": "Fill in the reason." }] } });
        assert_eq!(
            answer("CRM", 200, &refused.to_string())
                .unwrap_err()
                .message,
            "Fill in the reason."
        );
        let rpc = json!({ "error": { "message": "No such tool." } });
        assert_eq!(
            answer("CRM", 200, &rpc.to_string()).unwrap_err().message,
            "No such tool."
        );
        assert_eq!(
            answer("CRM", 200, &json!({ "error": {} }).to_string())
                .unwrap_err()
                .message,
            "The call was refused."
        );

        let denied = answer("CRM", 403, "{\"error\":\"HR is off.\"}").unwrap_err();
        assert_eq!(
            (denied.status, denied.message.as_str()),
            (StatusCode::FORBIDDEN, "HR is off.")
        );
        assert_eq!(
            answer("CRM", 401, "").unwrap_err().message,
            "CRM did not let this call in."
        );
        for (status, text) in [(502, ""), (200, "not json"), (500, "{}")] {
            let e = answer("CRM", status, text).unwrap_err();
            assert_eq!(e.status, StatusCode::BAD_GATEWAY);
        }
    }

    #[test]
    fn only_portals_that_exist_have_tools_to_run() {
        assert!(named("mcp").unwrap_err().message.contains("directly"));
        assert!(named("nowhere").unwrap_err().message.contains("no portal"));
        assert_eq!(named("crm").unwrap(), "CRM");
    }
    /// Over the network: a POST with the token, the protocol and both answer types; a redirect is not followed, and a
    /// portal that cannot be reached says so without its address.
    #[tokio::test]
    async fn the_web_hop_posts_as_the_person_and_follows_no_redirect() {
        use axum::http::HeaderMap;
        use axum::routing::post;
        let echo = |headers: HeaderMap, body: String| async move {
            let h = |k: &str| headers[k].to_str().unwrap_or_default().to_owned();
            let said = json!({ "auth": h("authorization"), "version": h("mcp-protocol-version"),
                "accept": h("accept"), "body": body });
            (StatusCode::ACCEPTED, said.to_string())
        };
        let moved = || async { (StatusCode::TEMPORARY_REDIRECT, [("location", "/mcp")], "") };
        let app = axum::Router::new()
            .route("/mcp", post(echo))
            .route("/old", post(moved));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let hit = |path: &str| Hit {
            url: format!("http://{at}{path}"),
            token: "t-1".into(),
            body: json!({ "jsonrpc": "2.0", "id": 1 }),
        };
        let hop = web();
        let (status, text) = hop(hit("/mcp")).await.unwrap();
        let said: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(status, 202);
        assert_eq!(
            (&said["auth"], &said["version"], &said["accept"]),
            (
                &json!("Bearer t-1"),
                &json!(PROTOCOL),
                &json!("application/json, text/event-stream")
            )
        );
        let body: Value = serde_json::from_str(said["body"].as_str().unwrap()).unwrap();
        assert_eq!(body, json!({ "jsonrpc": "2.0", "id": 1 }));
        assert_eq!(hop(hit("/old")).await.unwrap(), (307, String::new()));

        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gone = closed.local_addr().unwrap();
        drop(closed);
        let e = hop(Hit {
            url: format!("http://{gone}/mcp"),
            token: "t-1".into(),
            body: json!({}),
        })
        .await
        .unwrap_err();
        assert!(!e.is_empty() && !e.contains(&gone.to_string()), "{e}");
    }
}
