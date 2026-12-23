//! Ready-made prompts, the coverage of tools and the prices of tokens.

use super::*;
use crate::prompts;

const PROMPTS: &str = "/api/o/acme/mcp/prompts";
const RECORDS: &str = "/api/o/acme/m/prompts";
const PRICES: &str = "/api/o/acme/mcp/prices";

/// Owners write the organization's prompts, everybody uses them, and nobody else sees them.
#[tokio::test]
async fn an_organizations_own_prompts() {
    let w = world().await;
    let text = "Write to {{Customer}} about {{topic|the last order}}.";
    let body = json!({ "values": { "name": "Write to a customer", "about": "A friendly mail.", "text": text } });
    let (s, v) = w
        .call(&w.member, Method::POST, RECORDS, Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let (s, made) = w
        .call(&w.owner, Method::POST, RECORDS, Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let (s, v) = w.call(&w.owner, Method::POST, RECORDS, Some(body)).await;
    assert!(!s.is_success(), "the name is taken: {v}");
    let bad = json!({ "values": { "name": "Broken", "text": "Call {{customer" } });
    let (s, v) = w.call(&w.owner, Method::POST, RECORDS, Some(bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"]["text"], "A {{ has no }} after it.");

    let (_, hers) = w.call(&w.member, Method::GET, PROMPTS, None).await;
    let first = &hers["items"][0];
    assert_eq!(
        (&hers["manage"], &first["own"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(
        first["parts"][1],
        json!({ "value": "customer", "fallback": null })
    );
    let id = made["id"].as_str().or(made["record"]["id"].as_str());
    let path = format!("{RECORDS}/{}", id.expect("an id"));
    let (s, _) = w.call(&w.member, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Another organization of the same owner has the built-in ones only.
    let (_, root) = w
        .call(
            &sso("root@dashapp.cloud", true),
            Method::GET,
            "/api/o/globex/mcp/prompts",
            None,
        )
        .await;
    let items = root["items"].as_array().unwrap();
    assert!(!items.is_empty() && items.iter().all(|p| p["own"] == false));

    w.save_rules(&w.owner, json!({ "who": "everyone" })).await;
    let mut app = w.h.mcp_as("acme", MEMBER, true).await;
    let list = app.call("list_ai_prompts", json!({})).await.unwrap();
    assert_eq!(list["items"][0]["name"], "Write to a customer");
    assert_eq!(list["items"][0]["values"].as_array().unwrap().len(), 2);
    let filled = app
        .call(
            "get_ai_prompt",
            json!({ "id": first["id"], "values": { "customer": "Ravi" } }),
        )
        .await
        .unwrap();
    let text = filled["text"].as_str().unwrap();
    assert!(text.starts_with("Write to Ravi about the last order.\n\nText inside"));
    let missing = app
        .call("get_ai_prompt", json!({ "id": first["id"] }))
        .await
        .unwrap_err();
    assert!(missing.contains("Fill this in."), "{missing}");
    let mut other = w.h.mcp().await;
    let stranger = json!({ "org": "globex", "id": first["id"], "values": { "customer": "Ravi" } });
    assert!(
        other
            .call("get_ai_prompt", stranger)
            .await
            .unwrap_err()
            .contains("No such prompt")
    );
    w.drop().await;
}

/// A built-in prompt only names tools that exist, or a model would look for them in vain.
#[tokio::test]
async fn built_in_prompts_name_real_tools() {
    let w = world().await;
    let mut app = w.h.mcp().await;
    let known: Vec<String> = app
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    let mut named = 0;
    for (id, text) in prompts::built_in_texts() {
        let words = text
            .split(|c: char| !(c.is_ascii_lowercase() || c == '_'))
            .filter(|w| w.contains('_'));
        for tool in words {
            named += 1;
            assert!(known.iter().any(|k| k == tool), "{id} names {tool}");
        }
    }
    assert!(named > 15, "{named}");
    w.drop().await;
}

/// Owners see where AI apps cannot work well, for the portals they may open.
#[tokio::test]
async fn coverage_of_the_portals() {
    let w = world().await;
    w.h.send(Envelope::new(
        "crm.mcp-tools.snapshot",
        "crm",
        "",
        "",
        0,
        json!({ "tools": [
        { "name": "list_records", "description": "Lists.", "kind": "read", "generic": true },
        { "name": "move_lead", "description": "Moves.", "kind": "write", "managers": true, "generic": false,
            "inputSchema": { "properties": { "id": {} } } }] }),
    ))
    .await;
    w.save_rules(
        &w.owner,
        json!({ "blockedTools": ["crm.move_lead"], "who": "everyone" }),
    )
    .await;
    let path = "/api/o/acme/mcp/coverage";
    let (s, _) = w.call(&w.member, Method::GET, path, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = w.call(&w.owner, Method::GET, path, None).await;
    let of = |id: &str| {
        let rows = v["portals"].as_array().unwrap();
        rows.iter().find(|p| p["id"] == id).unwrap().clone()
    };
    let crm = of("crm");
    assert_eq!(
        (&v["common"], &crm["tools"], &crm["off"]),
        (&json!(1), &json!(1), &json!(1))
    );
    assert_eq!(crm["unclear"][0]["values"], json!(["id"]));
    assert_eq!(of("hr")["at"], Value::Null);
    let mut app = w.h.mcp_as("acme", OWNER, true).await;
    let same = app.call("ai_tool_coverage", json!({})).await.unwrap();
    assert_eq!(same["portals"], v["portals"]);
    let mut hers = w.h.mcp_as("acme", MEMBER, true).await;
    assert!(hers.call("ai_tool_coverage", json!({})).await.is_err());
    w.drop().await;
}

/// Prices turn the length of calls into a cost; two people saving at once do not overwrite each other.
#[tokio::test]
async fn prices_give_the_cost_of_calls() {
    let w = world().await;
    let (s, v) = w.call(&w.member, Method::GET, PRICES, None).await;
    assert_eq!(
        (s, &v["version"], &v["currency"]),
        (StatusCode::OK, &json!(0), &json!(""))
    );
    let put = async |who: &str, body: Value| w.call(who, Method::PUT, PRICES, Some(body)).await;
    let usd = |input: f64, version: i64| json!({ "input": input, "output": 10, "currency": "USD", "version": version });
    let (s, _) = put(&w.member, usd(2.0, 0)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (a, b) = tokio::join!(put(&w.owner, usd(2.0, 0)), put(&w.owner, usd(3.0, 0)));
    let mut said = [a.0.as_u16(), b.0.as_u16()];
    said.sort_unstable();
    assert_eq!(said, [200, 409], "{} {}", a.1, b.1);
    let (s, v) = put(&w.owner, usd(2.0, 1)).await;
    assert_eq!(
        (s, &v["version"], &v["savedBy"]),
        (StatusCode::OK, &json!(2), &json!(OWNER))
    );
    let (s, v) = put(&w.owner, usd(9.0, 1)).await;
    assert_eq!(
        (s, &v["current"]["input"]),
        (StatusCode::CONFLICT, &json!(2.0))
    );
    let (s, v) = put(
        &w.owner,
        json!({ "input": 1, "currency": "USD", "version": 2 }),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["output"].is_string());
    let (s, v) = w.call(&w.member, Method::GET, PRICES, None).await;
    assert_eq!(
        (s, &v["input"], &v["version"], &v["savedBy"]),
        (StatusCode::OK, &json!(2.0), &json!(2), &json!(OWNER))
    );
    let root = sso("root@dashapp.cloud", true);
    let other = w
        .call(&root, Method::GET, "/api/o/globex/mcp/prices", None)
        .await;
    assert_eq!((other.0, &other.1["version"]), (StatusCode::OK, &json!(0)));
    let (s, _) = w
        .call(&w.owner, Method::GET, "/api/o/nowhere/mcp/prices", None)
        .await;
    assert!(s.is_client_error(), "{s}");

    let long = json!({ "askedChars": 400_000, "answerChars": 4_000_000 });
    w.h.send(call_event("1", "acme", OWNER, 0, long)).await;
    w.h.send(call_event("2", "acme", MEMBER, 0, json!({})))
        .await;
    let usage = async |who: &str, org: &str| {
        let path = format!("/api/o/{org}/mcp/usage");
        w.call(who, Method::GET, &path, None).await.1
    };
    let v = usage(&w.owner, "acme").await;
    let total = &v["total"];
    assert_eq!(
        (
            &total["calls"],
            &total["measured"],
            &total["read"],
            &total["written"]
        ),
        (&json!(2), &json!(1), &json!(1_000_000), &json!(100_000))
    );
    assert_eq!(
        (&total["cost"], &v["currency"]),
        (&json!(3.0), &json!("USD"))
    );
    assert_eq!(usage(&w.member, "acme").await["total"]["cost"], 0.0);
    // Another organization has no prices of its own yet.
    let root = sso("root@dashapp.cloud", true);
    assert_eq!(usage(&root, "globex").await["total"]["cost"], Value::Null);
    w.drop().await;
}
