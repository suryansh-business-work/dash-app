//! One banner with what came of it: its picture's public address, and the posts, links and campaigns that use it.
//! And AI's first draft of a banner's words and look, from a short brief.

use crate::ai_studio::{ask_as, brief};
use crate::api_planner::picture_address;
use crate::common::{live, viewer};
use crate::media;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use portal_engine::ai::PromptDef;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Where the text of a banner sits.
const TEXT_AT: [&str; 3] = ["top", "middle", "bottom"];

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct BannerId {
    /// A `banners` record.
    id: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/banners/{id}/detail", get(detail_route))
        .route("/o/{org}/banners/design", post(design_route))
}

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::user(
            "banner-design",
            "Banner design",
            "Plan one banner of {{size}} about:\n{{brief}}\n\nGive the headline (at most 60 characters, no quotes), the \
             text of its button (at most 18 characters, empty when a button does not help), the look that fits best from \
             this list ({{looks}}, give its id) and where the text sits: top, middle or bottom.",
        )
        .describe("The words and the look of a new banner, from a short brief.")
        .require(&["brief", "size", "looks"]),
    ]
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct DesignInput {
    /// What the banner is for, in up to 2,000 characters.
    pub brief: String,
    /// The banner's size: portrait, square, story or landscape. Portrait when left out.
    #[serde(default)]
    pub size: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Said {
    headline: String,
    button: String,
    look: String,
    text_at: String,
}

/// AI's draft of a banner's words and look; nothing is saved, the editor fills its form with it.
pub async fn design(records: &Records, org: &str, i: &DesignInput, by: &str) -> ApiResult<Value> {
    let wanted = brief(&i.brief, "brief")?;
    let sizes = records.offered(org, "banners", "size");
    let size = i.size.as_deref().unwrap_or("portrait");
    let Some((size, size_name)) = sizes.iter().find(|(v, _)| v == size) else {
        return Err(ApiError::bad_request(
            "Pick portrait, square, story or landscape.",
        ));
    };
    let looks = records.offered(org, "banners", "style");
    let names: Vec<String> = looks.iter().map(|(v, l)| format!("{v} ({l})")).collect();
    let ask = ask_as(records, org, "social-rules", "banner-design", by)
        .await?
        .var("brief", wanted)
        .var("size", size_name.clone())
        .var("looks", names.join(", "));
    let said: Said = crate::spend::ask_json(records, org, "banner-design", by, ask).await?;
    let cut = |s: &str, most: usize| {
        s.trim()
            .trim_matches('"')
            .chars()
            .take(most)
            .collect::<String>()
    };
    let look = looks
        .iter()
        .map(|(v, _)| v)
        .find(|v| **v == said.look.trim());
    let at = TEXT_AT
        .iter()
        .find(|a| **a == said.text_at.trim().to_lowercase());
    Ok(json!({
        "size": size, "headline": cut(&said.headline, 60), "ctaText": cut(&said.button, 18),
        "style": look.or_else(|| looks.first().map(|(v, _)| v)), "textAt": at.unwrap_or(&TEXT_AT[0]),
    }))
}

async fn design_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<DesignInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(design(&st.records, &org, &i, &who.email).await?))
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
    vec![
        McpTool::read(
            "get_banner",
            "One banner with the public address of its picture (for compose_posts or a link's preview) and the posts, links, campaigns and approvals that use it.",
            |c: ToolCall, a: BannerId| async move { detail(&c.state, &c.org, &a.id).await },
        ),
        McpTool::write(
            "suggest_banner_design",
            "Asks AI for the headline, button text, look and text position of a new banner from a short brief. Nothing is saved: create a `banners` record with the words, then draw it in the studio.",
            |c: ToolCall, a: DesignInput| async move {
                design(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
    ]
}
