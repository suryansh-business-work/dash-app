//! The MCP tools of the services in `services.rs`, and of file storage.

use crate::routes::store_file;
use crate::{Integrations, dispatch, lookups, services, store};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "lowercase")]
enum Media {
    Photos,
    Videos,
    Music,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct StockArgs {
    /// photos, videos or music.
    media: Media,
    /// What to look for, in a few English words.
    query: String,
    /// At most this many, up to 20; 10 when left out.
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ListenArgs {
    /// The https address of the recording. The speech provider fetches it from there.
    link: String,
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "lowercase")]
enum Number {
    Pan,
    Gstin,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NumberArgs {
    /// pan or gstin.
    kind: Number,
    number: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FileArgs {
    /// The storage connection's id, from `list_connections`.
    connection: String,
    /// The id of a file that was uploaded to this portal.
    file: String,
    /// The folder it goes to; empty for the top.
    #[serde(default)]
    folder: String,
}

/// Asks a default connection by hand. What costs money leaves a line in Deliveries, without the question.
async fn ask(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    by: &str,
    kind: &str,
    query: &str,
    limit: u32,
) -> ApiResult<Value> {
    let records = &state.records;
    let (slot, name) = lookups::slot(kind)
        .ok_or_else(|| ApiError::bad_request(format!("Unknown lookup \"{kind}\".")))?;
    let doc = dispatch::pick(records, org, "integrations", "Integrations", slot)
        .await
        .map_err(ApiError::bad_request)?;
    let conn = store::open(&ext.vault, &doc).map_err(ApiError::bad_request)?;
    let limit = usize::try_from(limit).unwrap_or(10);
    let found = lookups::run(&ext.ctx, &conn, kind, query, limit).await;
    if !kind.starts_with("stock-") {
        let mut d = Map::new();
        for (k, v) in [
            ("summary", json!(name)),
            ("channel", json!("lookup")),
            ("person", json!(by)),
            ("requestedBy", json!("Integrations")),
            ("provider", json!(conn.provider.name)),
            ("connection", json!(conn.name)),
            ("connectionId", json!(conn.id)),
            ("sentAt", json!(dispatch::now_iso())),
        ] {
            d.insert(k.into(), v);
        }
        match &found {
            Ok(_) => d.insert("status".into(), json!("completed")),
            Err(f) => {
                d.insert(
                    "error".into(),
                    json!(crate::http::truncate(&f.message, 400)),
                );
                d.insert("status".into(), json!("failed"))
            }
        };
        records
            .create(org, dispatch::MODULE, &d, None, &Actor::person(by))
            .await?;
    }
    found.map_err(|f| ApiError::bad_request(f.message))
}

pub fn tools(ext: &Arc<Integrations>) -> Vec<McpTool> {
    let (e1, e2, e3, e4) = (ext.clone(), ext.clone(), ext.clone(), ext.clone());
    vec![
        McpTool::read(
            "search_stock_media",
            "Find free photos, videos or music at the connected stock provider: links to the file, its page and its \
             author, who should be named where it is used.",
            move |call: ToolCall, a: StockArgs| {
                let ext = e1.clone();
                let kind = match a.media {
                    Media::Photos => "stock-photos",
                    Media::Videos => "stock-videos",
                    Media::Music => "stock-music",
                };
                async move {
                    let by = &call.actor.email;
                    let n = a.limit.unwrap_or(10);
                    ask(&ext, &call.state, &call.org, by, kind, &a.query, n).await
                }
            },
        ),
        McpTool::write(
            "transcribe_recording",
            "Have the connected speech provider write down what is said in a recording. It charges for that.",
            move |call: ToolCall, a: ListenArgs| {
                let ext = e2.clone();
                async move {
                    let by = &call.actor.email;
                    ask(&ext, &call.state, &call.org, by, "transcript", &a.link, 1).await
                }
            },
        ),
        McpTool::write(
            "check_tax_number",
            "Check an Indian PAN or GSTIN with the connected KYC provider: whether it exists and whose it is. The \
             provider charges for it. Only with the consent of the person or business.",
            move |call: ToolCall, a: NumberArgs| {
                let ext = e3.clone();
                let kind = match a.kind {
                    Number::Pan => "kyc-pan",
                    Number::Gstin => "kyc-gstin",
                };
                async move {
                    let by = &call.actor.email;
                    ask(&ext, &call.state, &call.org, by, kind, &a.number, 1).await
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "upload_file_to_storage",
            "Put a file of this portal into a storage connection or Google Drive, and get its address there.",
            move |call: ToolCall, a: FileArgs| {
                let ext = e4.clone();
                async move {
                    let by = &call.actor.email;
                    let (c, f) = (&a.connection, &a.file);
                    store_file(&ext, &call.state.records, &call.org, by, c, f, &a.folder).await
                }
            },
        ),
    ]
}

/// The sign-in buttons an organization can show: each provider with its public client id.
pub async fn sign_in_options(
    ext: &Integrations,
    records: &Records,
    org: &str,
    portal: &str,
    requester: &str,
) -> Value {
    let mut items = Vec::new();
    for (kind, slot, _) in services::KINDS {
        let Some(provider) = kind.strip_prefix("sign-in-") else {
            continue;
        };
        if let Ok(d) = dispatch::pick(records, org, portal, requester, slot).await
            && let Ok(conn) = store::open(&ext.vault, &d)
        {
            let mut item = json!({ "provider": provider, "clientId": conn.cfg("client_id") });
            // The page opens the Truecaller app itself, which shows this name.
            if provider == "truecaller" {
                item["name"] = json!(conn.cfg("app_name"));
            }
            items.push(item);
        }
    }
    json!({ "items": items })
}
