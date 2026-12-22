//! What AI apps can reach in each portal, and where its tools fall short: portals that never told their tools, portals
//! with nothing of their own, tools and values that do not say what they are for, tools the organization switched off.

use crate::tools::catalogue;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::mcp_access;
use portal_engine::records::Records;
use serde_json::{Value, json};

/// Values the engine adds to a portal's tools.
pub const ENGINES: [&str; 3] = ["org", "reason", "confirm"];

fn says(v: &Value) -> bool {
    v["description"]
        .as_str()
        .is_some_and(|d| !d.trim().is_empty())
}

/// The values of a tool that do not say what they are for.
fn silent(tool: &Value) -> Vec<&str> {
    let schema = &tool["inputSchema"];
    let explained = |v: &Value| {
        let named = v["$ref"].as_str().and_then(|r| r.rsplit('/').next());
        says(v) || named.is_some_and(|n| says(&schema["$defs"][n]))
    };
    schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| !ENGINES.contains(&k.as_str()) && !explained(v))
        .map(|(k, _)| k.as_str())
        .collect()
}

fn of_portal(id: &str, name: &str, told: Option<&Value>, blocked: &[String]) -> Value {
    let none = Vec::new();
    let tools = told.and_then(|t| t["tools"].as_array()).unwrap_or(&none);
    let count = |f: &dyn Fn(&Value) -> bool| tools.iter().filter(|t| f(t)).count();
    let off = |t: &Value| {
        let tool = t["name"].as_str().unwrap_or_default();
        blocked.contains(&format!("{id}.{tool}")) || blocked.contains(&format!("*.{tool}"))
    };
    let unclear: Vec<Value> = tools
        .iter()
        .filter(|t| !says(t) || !silent(t).is_empty())
        .map(|t| json!({ "tool": t["name"], "explained": says(t), "values": silent(t) }))
        .collect();
    json!({ "id": id, "name": name, "at": told.map(|t| &t["at"]), "tools": tools.len(),
        "read": count(&|t| t["kind"] == "read"), "write": count(&|t| t["kind"] == "write"),
        "confirm": count(&|t| t["kind"] == "confirm"), "managers": count(&|t| t["managers"] == true),
        "off": count(&off), "unclear": unclear })
}

/// Every portal of `portals`, with what AI apps can do there next to the tools every portal has.
pub async fn report(records: &Records, org: &str, portals: &[String]) -> ApiResult<Value> {
    let all = catalogue(records, portals).await?;
    let blocked = mcp_access::settings(&records.db, org).await?.blocked_tools;
    let told = |id: &str| all["portals"].as_array()?.iter().find(|p| p["id"] == id);
    let rows: Vec<Value> = catalog()
        .apps
        .iter()
        .filter(|a| portals.contains(&a.id))
        .map(|a| of_portal(&a.id, &a.name, told(&a.id), &blocked))
        .collect();
    let common = all["common"].as_array().map_or(0, Vec::len);
    Ok(json!({ "common": common, "portals": rows }))
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/o/{org}/mcp/coverage", get(read))
}

async fn read(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(format!(
            "Only owners and admins of {} see this.",
            access.name
        )));
    }
    Ok(Json(report(&state.records, &org, &access.portals).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_tools_and_names_what_they_do_not_explain() {
        let told = json!({ "at": "2026-12-01T10:00:00Z", "tools": [
            { "name": "move_lead", "description": "Moves a lead.", "kind": "write", "managers": true, "inputSchema": {
                "properties": { "org": {}, "reason": {}, "id": {}, "to": { "$ref": "#/$defs/To" },
                    "by": { "$ref": "#/$defs/By" }, "note": { "description": "Why." } },
                "$defs": { "To": { "description": "A stage." }, "By": {} } } },
            { "name": "lead_stats", "description": " ", "kind": "read", "managers": false },
            { "name": "drop_lead", "description": "Deletes.", "kind": "confirm", "managers": true }] });
        let blocked = ["*.drop_lead".to_owned(), "hr.move_lead".to_owned()];
        assert_eq!(
            of_portal("crm", "CRM", Some(&told), &blocked),
            json!({ "id": "crm", "name": "CRM", "at": "2026-12-01T10:00:00Z", "tools": 3, "read": 1, "write": 1,
                "confirm": 1, "managers": 2, "off": 1, "unclear": [
                    { "tool": "move_lead", "explained": true, "values": ["id", "by"] },
                    { "tool": "lead_stats", "explained": false, "values": [] }] })
        );
        let never = of_portal("hr", "HR", None, &blocked);
        assert_eq!((&never["at"], &never["tools"]), (&Value::Null, &json!(0)));
    }
}
