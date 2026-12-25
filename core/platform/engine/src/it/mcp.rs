//! An extension's own MCP tools next to the engine's (`Extension::mcp_tools`): listed with their schemas, called
//! with the engine's checks (organization, reason), audited, and their errors answered like the engine's.

use super::Harness;
use crate::error::ApiError;
use crate::extension::Extension;
use crate::mcp::{McpTool, ToolCall};
use mongodb::bson::{Document, doc};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// A CRM extension with a read tool (using the extension's own state), a write tool and a tool that always fails.
struct DealTools {
    /// Rupees per score point.
    per_point: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ScoreArgs {
    /// The deal's value in rupees.
    value: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WinArgs {
    /// Name of the deal to record as won.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

impl Extension for DealTools {
    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        vec![
            McpTool::read(
                "score_deal",
                "Score a deal from 0 to 100 by its value.",
                move |call: ToolCall, a: ScoreArgs| {
                    let tools = self.clone();
                    async move {
                        Ok(
                            json!({ "org": call.org, "score": (a.value / tools.per_point).min(100.0),
                            "actor": call.actor.email, "reason": call.reason }),
                        )
                    }
                },
            ),
            McpTool::write(
                "win_deal",
                "Record a deal as won.",
                |call: ToolCall, a: WinArgs| async move {
                    let values = json!({ "name": a.name, "stage": "won" });
                    call.state
                        .records
                        .create(
                            &call.org,
                            "deals",
                            values.as_object().unwrap(),
                            None,
                            &call.actor,
                        )
                        .await
                },
            ),
            McpTool::read(
                "always_conflicts",
                "Fails the way a stale write fails.",
                |_call: ToolCall, _a: NoArgs| async move {
                    Err::<Value, _>(ApiError::conflict(json!({ "version": 3 })))
                },
            ),
        ]
    }
}

async fn harness() -> Harness {
    Harness::with_ext(
        crate::testdata::SAMPLE,
        false,
        false,
        Some(Arc::new(DealTools { per_point: 1000.0 })),
    )
    .await
}

async fn audit(h: &Harness, tool: &str) -> Vec<Document> {
    use futures::TryStreamExt;
    h.records
        .db
        .collection::<Document>("_mcp_audit")
        .find(doc! { "tool": tool })
        .await
        .unwrap()
        .try_collect()
        .await
        .unwrap()
}

/// tools/list shows the engine's tools and the extension's, each extension tool with its own arguments plus `org`
/// (and `reason` for a write tool); describe_portal names them; tools/call runs them as `mcp@<portal>`.
#[tokio::test]
async fn extension_tools_are_listed_described_and_called() {
    let h = harness().await;
    let mut mcp = h.mcp().await;
    let tools = mcp.tools().await;
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for name in [
        "list_organizations",
        "describe_portal",
        "get_org_lists",
        "save_org_list",
        "list_records",
        "get_record",
        "create_record",
        "update_record",
        "delete_record",
        "summary",
        "score_deal",
        "win_deal",
        "always_conflicts",
    ] {
        assert!(names.contains(&name), "{name} missing from {names:?}");
    }
    let tool = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap().clone();
    let score = tool("score_deal");
    assert_eq!(
        score["description"],
        "Score a deal from 0 to 100 by its value."
    );
    let schema = &score["inputSchema"];
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["properties"]["value"]["type"], "number");
    assert_eq!(
        schema["properties"]["value"]["description"],
        "The deal's value in rupees."
    );
    assert_eq!(schema["properties"]["org"]["type"], "string");
    assert!(schema["properties"].get("reason").is_none());
    let required = schema["required"].as_array().unwrap();
    assert!(required.contains(&json!("value")) && required.contains(&json!("org")));
    assert_eq!(score["annotations"]["readOnlyHint"], true);
    let win = tool("win_deal");
    let required = win["inputSchema"]["required"].as_array().unwrap();
    assert!(required.contains(&json!("reason")) && required.contains(&json!("name")));
    assert_eq!(win["annotations"]["readOnlyHint"], false);

    let described = mcp.call("describe_portal", json!({})).await.unwrap();
    assert_eq!(
        described["tools"],
        json!([
            { "name": "score_deal", "description": "Score a deal from 0 to 100 by its value.", "writes": false },
            { "name": "win_deal", "description": "Record a deal as won.", "writes": true },
            { "name": "always_conflicts", "description": "Fails the way a stale write fails.", "writes": false }
        ])
    );

    let scored = mcp
        .call("score_deal", json!({ "org": "demo", "value": 25000 }))
        .await
        .unwrap();
    assert_eq!(
        scored,
        json!({ "org": "demo", "score": 25.0, "actor": "mcp@crm", "reason": null })
    );
    // The engine's tools still work next to them.
    let orgs = mcp.call("list_organizations", json!({})).await.unwrap();
    assert_eq!(orgs[0]["slug"], "demo");
    h.drop().await;
}

/// The organization is checked like the engine's tools check it, before the extension's code runs.
#[tokio::test]
async fn extension_tools_check_the_organization() {
    let h = harness().await;
    let mut mcp = h.mcp().await;
    let err = mcp
        .call("score_deal", json!({ "org": "nope", "value": 1 }))
        .await
        .unwrap_err();
    assert_eq!(err, "No organization nope. Use list_organizations.");
    let err = mcp
        .call("score_deal", json!({ "value": 1 }))
        .await
        .unwrap_err();
    assert!(err.contains("missing field `org`"), "{err}");
    // Refused before the tool ran: nothing audited.
    assert!(audit(&h, "score_deal").await.is_empty());
    h.drop().await;
}

/// Write tools need a reason like the engine's write tools; every call that reaches the tool is audited with its
/// organization, reason and outcome (not its other arguments).
#[tokio::test]
async fn extension_write_tools_need_a_reason_and_are_audited() {
    let h = harness().await;
    let mut mcp = h.mcp().await;
    let err = mcp
        .call("win_deal", json!({ "org": "demo", "name": "Alpha" }))
        .await
        .unwrap_err();
    assert!(err.contains("missing field `reason`"), "{err}");
    let err = mcp
        .call(
            "win_deal",
            json!({ "org": "demo", "name": "Alpha", "reason": "no" }),
        )
        .await
        .unwrap_err();
    assert_eq!(err, "reason must be 3 to 500 characters");
    assert_eq!(h.get("/api/o/demo/m/deals").await.1["total"], 0);

    let won = mcp
        .call(
            "win_deal",
            json!({ "org": "demo", "name": "Alpha", "reason": "  The customer signed today.  " }),
        )
        .await
        .unwrap();
    assert_eq!(won["values"]["stage"], "won");
    assert_eq!(won["createdBy"], "mcp@crm");
    let (_, list) = h.get("/api/o/demo/m/deals").await;
    assert_eq!(list["items"][0]["values"]["name"], "Alpha");

    let entries = audit(&h, "win_deal").await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].get_str("outcome").unwrap(), "ok");
    let args = entries[0].get_document("args").unwrap();
    assert_eq!(args.get_str("org").unwrap(), "demo");
    assert_eq!(
        args.get_str("reason").unwrap(),
        "The customer signed today."
    );
    assert!(args.get("name").is_none());
    assert!(entries[0].get_datetime("at").is_ok());

    // A read tool is audited too, and a failed call with its outcome.
    mcp.call("score_deal", json!({ "org": "demo", "value": 1 }))
        .await
        .unwrap();
    let reads = audit(&h, "score_deal").await;
    assert_eq!(reads.len(), 1);
    assert!(
        reads[0]
            .get_document("args")
            .unwrap()
            .get("reason")
            .is_none()
    );
    mcp.call("always_conflicts", json!({ "org": "demo" }))
        .await
        .unwrap_err();
    let failed = audit(&h, "always_conflicts").await;
    assert!(
        failed[0]
            .get_str("outcome")
            .unwrap()
            .starts_with("failed: Someone else changed this record"),
        "{failed:?}"
    );
    h.drop().await;
}

/// A handler's `ApiError` is answered like the engine's tools answer one (message, then its extra value); arguments
/// that do not parse come back as a tool result marked `isError`, as rmcp answers them for the engine's tools.
#[tokio::test]
async fn extension_tool_errors_are_answered_like_the_engines() {
    let h = harness().await;
    let mut mcp = h.mcp().await;
    let res = mcp
        .request(
            "tools/call",
            json!({ "name": "always_conflicts", "arguments": { "org": "demo" } }),
        )
        .await;
    assert_eq!(res["error"]["code"], -32602, "{res}");
    assert_eq!(
        res["error"]["message"],
        "Someone else changed this record. Review the latest version and try again. (current: {\"version\":3})"
    );
    let res = mcp
        .request(
            "tools/call",
            json!({ "name": "score_deal", "arguments": { "org": "demo", "value": "lots" } }),
        )
        .await;
    assert_eq!(res["result"]["isError"], true, "{res}");
    let text = res["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("failed to deserialize parameters:"),
        "{text}"
    );
    let err = mcp
        .call(
            "score_deal",
            json!({ "org": "demo", "value": 1, "extra": true }),
        )
        .await
        .unwrap_err();
    assert!(err.contains("unknown field `extra`"), "{err}");
    // Same shape as an engine tool's bad arguments.
    let res = mcp
        .request(
            "tools/call",
            json!({ "name": "list_records", "arguments": { "org": "demo" } }),
        )
        .await;
    assert_eq!(res["result"]["isError"], true, "{res}");
    h.drop().await;
}

#[tokio::test]
async fn a_deleted_record_is_restored() {
    let h = harness().await;
    let mut mcp = h.mcp().await;
    let why = "A test";
    let made = mcp
        .call("create_record", json!({ "org": "demo", "module": "deals", "values": { "name": "Alpha" }, "reason": why }))
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap();
    mcp.call("delete_record", json!({ "org": "demo", "module": "deals", "id": id, "expected_version": made["version"], "reason": why }))
        .await
        .unwrap();
    let back = mcp
        .call(
            "restore_record",
            json!({ "org": "demo", "module": "deals", "id": id, "reason": why }),
        )
        .await
        .unwrap();
    assert!(back["deletedAt"].is_null(), "{back}");
    assert_eq!(h.get("/api/o/demo/m/deals").await.1["total"], 1);
    let gone = json!({ "org": "demo", "module": "deals", "id": "000000000000000000000000", "reason": why });
    assert_eq!(
        mcp.call("restore_record", gone).await.unwrap_err(),
        "No such record."
    );
    h.drop().await;
}
