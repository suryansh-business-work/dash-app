//! MCP tools of this portal: what its pages do, for a person's AI app. They are for the organization's owners and
//! admins. A key or a signing secret is never answered here: those are made on the pages, where a person copies them.

use crate::common::{CLIENTS, DELIVERIES, KEYS, text, today, words};
use crate::hooks::{self, Change};
use crate::{Developers, api, catalogue, clients, deliveries, health, issue, stats};
use portal_engine::error::ApiError;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::{ListQuery, RecordView};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct OneId {
    /// Its id, from the list.
    id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SetStatus {
    /// The id of the client, from list_api_clients.
    id: String,
    /// active, suspended or revoked. Revoked is for good and ends its keys.
    status: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct OnePortal {
    /// Only the events of one portal, such as crm.
    #[serde(default)]
    portal: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ChangeHook {
    /// The id of the webhook, from list_webhooks.
    id: String,
    /// What changes; what is left out stays as it is.
    change: Change,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FindDeliveries {
    /// Only those of one webhook, by its id.
    #[serde(default)]
    webhook: Option<String>,
    /// pending, retrying, delivered or dead (given up).
    #[serde(default)]
    status: Option<String>,
    /// Starts at 1; 25 to a page.
    #[serde(default)]
    page: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TestEndpoint {
    /// The id of an endpoint from get_api_reference; only GET ones can be tested.
    id: String,
    /// Its parameters by name; examples are used for what is left out.
    #[serde(default)]
    params: HashMap<String, String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Days {
    /// The last so many days, 1 to 90; 7 when left out.
    #[serde(default)]
    days: Option<i64>,
}

fn key(k: &RecordView) -> Value {
    let v = &k.values;
    json!({
        "id": k.id, "name": text(v, "name"), "prefix": text(v, "keyPrefix"), "scopes": words(v, "scopes"),
        "records": crate::records::of(v), "recordsBy": v.get("recordsBy"),
        "status": v.get("status"), "client": v.get("client"), "expiresOn": v.get("expiresOn"),
        "lastUsedAt": v.get("lastUsedAt"), "createdAt": k.created_at, "createdBy": k.created_by,
    })
}

fn listed(items: Vec<Value>) -> Value {
    json!({ "total": items.len(), "items": items })
}

pub fn tools(ext: &Arc<Developers>) -> Vec<McpTool> {
    let (one, two, three, four) = (ext.clone(), ext.clone(), ext.clone(), ext.clone());
    vec![
        McpTool::read(
            "list_api_keys",
            "The API keys: name, first characters, scopes, the portals whose records it may read or change, client, expiry and last use. Never the key itself",
            |c: ToolCall, _: NoArgs| async move {
                let keys = c.state.records.all(&c.org, KEYS, &Map::new()).await?;
                Ok(listed(keys.iter().map(key).collect()))
            },
        ),
        McpTool::write(
            "revoke_api_key",
            "Revokes an API key now; apps that use it stop working. It cannot be undone",
            |c: ToolCall, a: OneId| async move {
                let done = issue::revoke(&c.state.records, &c.org, &a.id, &c.actor).await?;
                Ok(key(&done))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_api_clients",
            "The apps and partners that call the API, with their scopes, limit, and last success and failure",
            |c: ToolCall, _: NoArgs| async move {
                let all = c.state.records.all(&c.org, CLIENTS, &Map::new()).await?;
                Ok(listed(all.iter().map(clients::view).collect()))
            },
        ),
        McpTool::write(
            "set_api_client_status",
            "Suspends an API client (all its keys stop), makes it active again, or revokes it for good",
            |c: ToolCall, a: SetStatus| async move {
                let records = &c.state.records;
                let done = clients::set_status(records, &c.org, &a.id, &a.status, &c.actor).await?;
                Ok(clients::view(&done))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_webhooks",
            "The webhooks with their events, status, failures in a row and last error. Never the signing secret",
            |c: ToolCall, _: NoArgs| async move {
                let all = hooks::all(&c.state.records, &c.org).await?;
                Ok(listed(all.iter().map(hooks::view).collect()))
            },
        ),
        McpTool::read(
            "list_webhook_events",
            "Every event a webhook can get, by portal and module",
            |c: ToolCall, a: OnePortal| async move {
                let book = c.state.records.definitions();
                Ok(listed(catalogue::event_types(&book, a.portal.as_deref())))
            },
        ),
        McpTool::write(
            "change_webhook",
            "Changes the name, address or events of a webhook, pauses it or starts it again. New webhooks are made on the Webhooks page, where a person copies the secret",
            |c: ToolCall, a: ChangeHook| async move {
                let records = &c.state.records;
                let done = hooks::change(records, &c.org, &a.id, &a.change, &c.actor).await?;
                Ok(hooks::view(&done))
            },
        )
        .confirmed(),
        McpTool::write(
            "test_webhook",
            "Sends one signed sample event to a webhook now and says what its address answered",
            move |c: ToolCall, a: OneId| {
                let ext = one.clone();
                async move {
                    let (records, by) = (&c.state.records, &c.actor.email);
                    deliveries::test(records, &ext.net, &c.org, &a.id, by).await
                }
            },
        )
        .confirmed(),
        McpTool::read(
            "list_webhook_deliveries",
            "What was sent to webhooks, newest first: event, status, attempts, answer and error",
            |c: ToolCall, a: FindDeliveries| async move {
                let filters = [("webhook", a.webhook), ("status", a.status)];
                let filters = filters.into_iter().filter_map(|(k, v)| Some((k.to_owned(), v?)));
                let page = a.page.unwrap_or(1).max(1);
                let query = ListQuery {
                    page,
                    page_size: 25,
                    filters: filters.collect(),
                    ..ListQuery::default()
                };
                let (rows, total) = c.state.records.list(&c.org, DELIVERIES, &query).await?;
                let items: Vec<Value> = rows.iter().map(api::delivery).collect();
                Ok(json!({ "items": items, "total": total, "page": page }))
            },
        ),
        McpTool::write(
            "retry_webhook_delivery",
            "Sends a delivery that was given up again",
            |c: ToolCall, a: OneId| async move {
                deliveries::retry(&c.state.records, &c.org, &a.id).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_api_reference",
            "Every call of the API with its parameters, the scope it needs and a sample answer, and the error codes",
            |c: ToolCall, _: NoArgs| async move {
                Ok(json!({
                    "base": format!("{}{}", c.state.cfg.public_origin, catalogue::BASE), "header": crate::keys::HEADER,
                    "endpoints": catalogue::reference(), "scopes": catalogue::scopes(),
                    "recordScopes": catalogue::record_scopes(), "errors": catalogue::errors(),
                }))
            },
        ),
        McpTool::write(
            "test_api_endpoint",
            "Runs one read-only endpoint from the server without a key and answers its status, time and answer. The test is logged",
            move |c: ToolCall, a: TestEndpoint| {
                let ext = two.clone();
                async move {
                    let e = catalogue::by_id(&a.id)
                        .ok_or_else(|| ApiError::not_found("There is no endpoint like that."))?;
                    let (records, by) = (&c.state.records, &c.actor.email);
                    health::run_endpoint(records, &ext.net, &c.org, by, e, &a.params).await
                }
            },
        ),
        McpTool::write(
            "run_safe_api_tests",
            "Runs every read-only endpoint once and says which passed. The tests are logged",
            move |c: ToolCall, _: NoArgs| {
                let ext = three.clone();
                async move {
                    let (records, by) = (&c.state.records, &c.actor.email);
                    health::run_safe(records, &ext.net, &c.org, by).await
                }
            },
        ),
        McpTool::read(
            "get_connection_health",
            "How the API, AI apps, email, messages, website forms, every client and every webhook do, and how many deliveries wait or were given up",
            |c: ToolCall, _: NoArgs| async move {
                health::overview(&c.state.records, &c.org).await
            },
        ),
        McpTool::read(
            "run_setup_checks",
            "Checks keys, clients and webhooks and says what is right and what to put right",
            move |c: ToolCall, _: NoArgs| {
                let ext = four.clone();
                async move {
                    let origin = &c.state.cfg.public_origin;
                    health::checks(&c.state.records, &ext.net, &c.org, origin).await
                }
            },
        ),
        McpTool::read(
            "api_request_figures",
            "Calls, failures, and mean and 95th-percentile time of the key API, by day",
            |c: ToolCall, a: Days| async move {
                let days = a.days.unwrap_or(7);
                let figures = stats::of(&c.state.records, &c.org, &today(), days).await?;
                Ok(json!(figures))
            },
        ),
    ]
}
