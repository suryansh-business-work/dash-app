//! One banner with what came of it: its picture's public address, and the posts, links and campaigns that use it.

use crate::api_planner::picture_address;
use crate::common::{live, viewer};
use crate::media;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct BannerId {
    /// A `banners` record.
    id: String,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/banners/{id}/detail", get(detail_route))
}

async fn detail(st: &AppState, org: &str, id: &str) -> ApiResult<Value> {
    let b = live(&st.records, org, "banners", id).await?;
    // A banner whose picture was never drawn has no address.
    let address = if b.values.get("image").is_some_and(Value::is_object) {
        let origin = &st.cfg.public_origin;
        picture_address(&st.records, org, origin, "banners", &b).await?["url"].clone()
    } else {
        Value::Null
    };
    let ids = [id.to_owned()];
    let used = media::usage(&st.records, org, "banners", &ids)
        .await?
        .remove(id);
    Ok(json!({ "banner": b.json(), "address": address, "usedIn": used.unwrap_or_default() }))
}

async fn detail_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(detail(&st, &org, &id).await?))
}

pub fn tools() -> Vec<McpTool> {
    vec![McpTool::read(
        "get_banner",
        "One banner with the public address of its picture (for compose_posts or a link's preview) and the posts, links, campaigns and approvals that use it.",
        |c: ToolCall, a: BannerId| async move { detail(&c.state, &c.org, &a.id).await },
    )]
}
