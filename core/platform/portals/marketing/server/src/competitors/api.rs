//! The routes and MCP tools of the competitors. Everybody of the portal reads, writes down figures and works on the
//! suggestions; owners and admins keep the list, ask the searches and the AI, and change the settings.

use super::advice::{self, Decision};
use super::find::{self, Search};
use super::site;
use super::{
    Figures, Input, Setup, board, by_hand, change, create, detail, forget, setup, store_setup,
};
use crate::common::{manager, viewer};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post, routing::put};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::ratelimit::Limit;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

type Res = ApiResult<Json<Value>>;
type At = Path<(String, String)>;
/// Websites one organization may check in a minute.
const CHECKS: Limit = Limit::per_minute(10, 10);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/competitors", get(board_route).post(create_route))
        .route(
            "/o/{org}/competitors/{id}",
            get(detail_route).put(change_route),
        )
        .route("/o/{org}/competitors/{id}/remove", post(remove_route))
        .route("/o/{org}/competitors/{id}/figures", post(figures_route))
        .route("/o/{org}/competitors/{id}/refresh", post(refresh_route))
        .route("/o/{org}/competitors/{id}/analyse", post(analyse_route))
        .route("/o/{org}/competitors/{id}/website", post(site_route))
        .route(
            "/o/{org}/competitor-settings",
            get(setup_route).put(store_route),
        )
        .route(
            "/o/{org}/competitor-candidates",
            get(candidates_route).post(discover_route),
        )
        .route(
            "/o/{org}/competitor-candidates/{id}/{decision}",
            post(decide_route),
        )
        .route("/o/{org}/competitor-suggestions", get(suggestions_route))
        .route(
            "/o/{org}/competitor-suggestions/{id}",
            put(suggestion_route),
        )
}

async fn board_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(board(&st.records, &org).await?))
}

async fn create_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Input>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        create(&st.records, &org, &i, &who.email).await?.json(),
    ))
}

async fn detail_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(detail(&st.records, &org, &id).await?))
}

async fn change_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(i): Json<Input>,
) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(change(&st.records, &org, &id, &i).await?.json()))
}

async fn remove_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(forget(&st.records, &org, &id).await?))
}

async fn figures_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(f): Json<Figures>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(by_hand(&st.records, &org, &id, &f).await?))
}

async fn refresh_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        find::refresh(&st.records, &org, &id, &who.email).await?,
    ))
}

async fn analyse_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        advice::analyse(&st.records, &org, &id, &who.email).await?,
    ))
}

/// Opens the website once and keeps what the checks say.
async fn look(st: &AppState, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    st.limiter
        .check("marketing-competitor-site", None, org, CHECKS)?;
    site::check(&st.records, org, id, by).await?;
    detail(&st.records, org, id).await
}

async fn site_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): At) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(look(&st, &org, &id, &who.email).await?))
}

/// The settings, and which searches the organization connected.
async fn setup_view(records: &Records, org: &str) -> ApiResult<Value> {
    let mut v = json!(setup(records, org).await?);
    v["connected"] = json!(records.lookups().available(org).await);
    Ok(v)
}

async fn setup_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(setup_view(&st.records, &org).await?))
}

async fn store_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Setup>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    store_setup(&st.records, &org, s, &who.email).await?;
    Ok(Json(setup_view(&st.records, &org).await?))
}

async fn candidates_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(find::candidates(&st.records, &org).await?))
}

async fn discover_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Search>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        find::discover(&st.records, &org, &i, &who.email).await?,
    ))
}

async fn decide_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, decision)): Path<(String, String, String)>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    let add = decision == "add";
    Ok(Json(
        find::decide(&st.records, &org, &id, add, &who.email).await?,
    ))
}

async fn suggestions_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    viewer(&st, &h, &org).await?;
    let items = advice::suggestions(&st.records, &org, doc! {}).await?;
    Ok(Json(json!({ "items": items })))
}

async fn suggestion_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): At,
    Json(d): Json<Decision>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        advice::decide(&st.records, &org, &id, &d, &who.email).await?,
    ))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct One {
    /// The competitor's id, from list_competitors.
    competitor_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    /// Empty to add one; the id of the one to change otherwise.
    #[serde(default)]
    competitor_id: String,
    /// All its details: what is left out is emptied.
    competitor: Input,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FiguresArgs {
    competitor_id: String,
    figures: Figures,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FoundArgs {
    /// The id of a found business, from find_competitors.
    candidate_id: String,
    /// True puts it on the list, false takes it away for good.
    add: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SuggestionArgs {
    suggestion_id: String,
    change: Decision,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_competitors",
            "The competitors by score (reach, engagement, activity, growth, reputation, web presence), next to the organization itself and the average, and what moved in the last 30 days.",
            |c: ToolCall, _: Nothing| async move { board(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "get_competitor",
            "One competitor: scores, figures over time, pages and checks of its website, AI analyses and suggestions.",
            |c: ToolCall, a: One| async move { detail(&c.state.records, &c.org, &a.competitor_id).await },
        ),
        McpTool::read(
            "list_competitor_suggestions",
            "What was suggested from the competitors' figures, with who does it and how far it is.",
            |c: ToolCall, _: Nothing| async move {
                Ok(json!({ "items": advice::suggestions(&c.state.records, &c.org, doc! {}).await? }))
            },
        ),
        McpTool::read(
            "get_competitor_settings",
            "The weight of each score, how often competitors refresh and which searches are connected.",
            |c: ToolCall, _: Nothing| async move { setup_view(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "save_competitor",
            "Adds a competitor (or the organization itself, with own), or changes one.",
            |c: ToolCall, a: SaveArgs| async move {
                let (records, org) = (&c.state.records, &c.org);
                Ok(if a.competitor_id.is_empty() {
                    create(records, org, &a.competitor, &c.actor.email).await?
                } else {
                    change(records, org, &a.competitor_id, &a.competitor).await?
                }
                .json())
            },
        ),
        McpTool::write(
            "remove_competitor",
            "Deletes a competitor with its figures, pages, analyses and suggestions. This cannot be undone; archive it to keep them.",
            |c: ToolCall, a: One| async move { forget(&c.state.records, &c.org, &a.competitor_id).await },
        )
        .confirmed(),
        McpTool::write(
            "record_competitor_figures",
            "Writes down what a competitor's public page shows on a day: followers, engagement, posts a week, rating, reviews.",
            |c: ToolCall, a: FiguresArgs| async move {
                by_hand(&c.state.records, &c.org, &a.competitor_id, &a.figures).await
            },
        ),
        McpTool::write(
            "refresh_competitor",
            "Asks the connected places and web search about a competitor and keeps today's figures. Uses the search quota.",
            |c: ToolCall, a: One| async move {
                find::refresh(&c.state.records, &c.org, &a.competitor_id, &c.actor.email).await
            },
        ),
        McpTool::write(
            "analyse_competitor",
            "Lets AI compare a competitor with the organization from the kept figures; saves the analysis and up to five suggestions.",
            |c: ToolCall, a: One| async move {
                advice::analyse(&c.state.records, &c.org, &a.competitor_id, &c.actor.email).await
            },
        ),
        McpTool::write(
            "check_competitor_website",
            "Opens the first page of a competitor's website (or of our own, on the list as own) and checks twelve things visitors and search engines look for, next to ours.",
            |c: ToolCall, a: One| async move { look(&c.state, &c.org, &a.competitor_id, &c.actor.email).await },
        ),
        McpTool::write(
            "find_competitors",
            "Searches for businesses of a kind in an area that are not on the list yet. Decide on them with decide_found_competitor.",
            |c: ToolCall, a: Search| async move {
                find::discover(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
        McpTool::write(
            "decide_found_competitor",
            "Puts a found business on the list of competitors, or takes it away for good.",
            |c: ToolCall, a: FoundArgs| async move {
                find::decide(&c.state.records, &c.org, &a.candidate_id, a.add, &c.actor.email).await
            },
        ),
        McpTool::write(
            "update_competitor_suggestion",
            "Moves a suggestion on (planned, in-progress, done, dismissed) or gives it to somebody as a task.",
            |c: ToolCall, a: SuggestionArgs| async move {
                advice::decide(&c.state.records, &c.org, &a.suggestion_id, &a.change, &c.actor.email).await
            },
        ),
        McpTool::write(
            "update_competitor_settings",
            "Replaces the weights, the refresh and the search words. Read them with get_competitor_settings first.",
            |c: ToolCall, a: Setup| async move {
                store_setup(&c.state.records, &c.org, a, &c.actor.email).await?;
                setup_view(&c.state.records, &c.org).await
            },
        )
        .confirmed(),
    ]
}
