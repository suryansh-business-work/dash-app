//! The routes and MCP tools of website campaigns: everybody of the portal reads, works on the leads, writes drafts and
//! asks for approval; owners and admins put campaigns on the website and take everything off it.

use super::results::{self, forget_lead, handle, health, leads, list};
use super::simulate::{self, Visit};
use super::{
    Safety, WebCampaign, act, ask, copy, decide, forget, keep_safety, may_change, restore, save,
};
use crate::common::{manager, viewer};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::Value;

type Res = ApiResult<Json<Value>>;
type One = Path<(String, String)>;
type Two = Path<(String, String, String)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/web-campaigns", get(list_route).post(create_route))
        .route(
            "/o/{org}/web-campaigns/{id}",
            get(detail_route).put(change_route),
        )
        .route("/o/{org}/web-campaigns/{id}/ask", post(ask_route))
        .route("/o/{org}/web-campaigns/{id}/{action}", post(act_route))
        .route(
            "/o/{org}/web-campaigns/{id}/winner/{variant}",
            post(win_route),
        )
        .route(
            "/o/{org}/web-campaigns/{id}/versions/{version}",
            post(restore_route),
        )
        .route("/o/{org}/web-visit", post(visit_route))
        .route("/o/{org}/web-issues", get(issues_route))
        .route("/o/{org}/web-leads", get(leads_route))
        .route("/o/{org}/web-leads/{id}/{action}", post(lead_route))
        .route("/o/{org}/web-safety", get(health_route).put(safety_route))
}

/// A campaign as a form sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    campaign: WebCampaign,
    /// The revision the change started from.
    #[serde(default)]
    rev: Option<i64>,
}

#[derive(Deserialize)]
struct Days {
    days: Option<i64>,
}

#[derive(Deserialize)]
struct Of {
    #[serde(default)]
    campaign: String,
}

async fn list_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(list(&st.records, &org).await?))
}

async fn create_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Change>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let r = save(&st.records, &org, None, i.campaign, None, &who.email);
    Ok(Json(r.await?))
}

async fn detail_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Query(q): Query<Days>,
) -> Res {
    viewer(&st, &h, &org).await?;
    let days = q.days.unwrap_or(30);
    Ok(Json(results::detail(&st.records, &org, &id, days).await?))
}

async fn change_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Change>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    may_change(&st.records, &org, &id, &who).await?;
    let r = save(&st.records, &org, Some(&id), i.campaign, i.rev, &who.email);
    Ok(Json(r.await?))
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    reviewer: String,
    #[serde(default)]
    note: String,
}

async fn ask_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Asked>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let asked = ask(&st.records, &org, &id, &i.reviewer, &i.note, &who.email);
    Ok(Json(asked.await?))
}

/// start, pause, stop, remove, test (shows every version again after one was picked), or copy, which everybody may.
async fn act_route(State(st): State<AppState>, h: HeaderMap, Path((org, id, action)): Two) -> Res {
    let records = &st.records;
    if action == "copy" {
        let who = viewer(&st, &h, &org).await?;
        return Ok(Json(copy(records, &org, &id, &who.email).await?));
    }
    let who = manager(&st, &h, &org).await?;
    Ok(Json(match action.as_str() {
        "remove" => forget(records, &org, &id).await?,
        "test" => decide(records, &org, &id, "").await?,
        _ => act(records, &org, &id, &action, &who.email).await?,
    }))
}

async fn win_route(State(st): State<AppState>, h: HeaderMap, Path((org, id, variant)): Two) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(decide(&st.records, &org, &id, &variant).await?))
}

async fn restore_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, version)): Two,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    may_change(&st.records, &org, &id, &who).await?;
    let r = restore(&st.records, &org, &id, &version, &who.email);
    Ok(Json(r.await?))
}

/// What a visit would show; it changes and counts nothing.
async fn visit_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(v): Json<Visit>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(simulate::visit(&st.records, &org, v).await?))
}

async fn issues_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(simulate::to_fix(&st.records, &org).await?))
}

async fn leads_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Of>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(leads(&st.records, &org, &q.campaign).await?))
}

/// done and open for everybody; remove for owners and admins.
async fn lead_route(State(st): State<AppState>, h: HeaderMap, Path((org, id, action)): Two) -> Res {
    if action == "remove" {
        manager(&st, &h, &org).await?;
        return Ok(Json(forget_lead(&st.records, &org, &id).await?));
    }
    viewer(&st, &h, &org).await?;
    let done = action == "done";
    Ok(Json(handle(&st.records, &org, &id, done).await?))
}

async fn health_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(health(&st.records, &org).await?))
}

async fn safety_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Safety>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(keep_safety(&st.records, &org, s, &who.email).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct GetArgs {
    /// The website campaign's id, from list_web_campaigns.
    web_campaign_id: String,
    /// Days of figures, 1 to 365; 30 when left out.
    #[serde(default)]
    days: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    /// Empty to make a new draft; the id of the one to change otherwise.
    #[serde(default)]
    web_campaign_id: String,
    /// All its details: what is left out goes back to the default.
    campaign: WebCampaign,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ActArgs {
    web_campaign_id: String,
    /// start, pause, stop, copy, or remove (with its figures and leads).
    action: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct WinArgs {
    web_campaign_id: String,
    /// The letter of the version everybody sees from now on; empty goes on testing.
    #[serde(default)]
    version: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct LeadsArgs {
    /// Only the leads of one website campaign.
    #[serde(default)]
    web_campaign_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct LeadArgs {
    lead_id: String,
    /// True when somebody dealt with it, false to put it back on the list.
    handled: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SafetyArgs {
    /// True takes everything off the website; the reason is shown to the team.
    off: bool,
    /// Pop-ups, corner cards and full pages one visit gets at most, 1 to 5.
    max_per_visit: i64,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_web_campaigns",
            "The bars, pop-ups, corner cards, banners, full pages and seasonal looks of the website, with their state and figures.",
            |c: ToolCall, _: Nothing| async move { list(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "get_web_campaign",
            "One website campaign: its versions and which does better, its figures per day and page, and what it was before.",
            |c: ToolCall, a: GetArgs| async move {
                let days = a.days.unwrap_or(30);
                results::detail(&c.state.records, &c.org, &a.web_campaign_id, days).await
            },
        ),
        McpTool::read(
            "simulate_website_visit",
            "What a visitor would see on a page of the website at a moment on a phone or computer, in the order it appears, and why the other campaigns stay away. Nothing is counted.",
            |c: ToolCall, v: Visit| async move { simulate::visit(&c.state.records, &c.org, v).await },
        ),
        McpTool::read(
            "list_website_issues",
            "What to look at on the website: campaigns in each other's way, ones nobody sees, drafts whose day has come, script errors and leads nobody answered.",
            |c: ToolCall, _: Nothing| async move { simulate::to_fix(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "list_web_leads",
            "People who sent a form of a website campaign, the newest first.",
            |c: ToolCall, a: LeadsArgs| async move {
                leads(&c.state.records, &c.org, &a.web_campaign_id).await
            },
        ),
        McpTool::read(
            "get_website_safety",
            "Whether everything is off the website, when its script was last seen and the errors of a week.",
            |c: ToolCall, _: Nothing| async move { health(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "save_web_campaign",
            "Makes a website campaign as a draft, or changes one; what it was stays as a version. Start it with change_web_campaign, or send it to submit_web_campaign_for_approval.",
            |c: ToolCall, a: SaveArgs| async move {
                let id = Some(a.web_campaign_id.as_str()).filter(|i| !i.is_empty());
                save(&c.state.records, &c.org, id, a.campaign, None, &c.actor.email).await
            },
        ),
        McpTool::write(
            "change_web_campaign",
            "Puts a website campaign on the website, pauses, stops, copies or deletes it.",
            |c: ToolCall, a: ActArgs| async move {
                let (records, org, id) = (&c.state.records, &c.org, &a.web_campaign_id);
                match a.action.as_str() {
                    "copy" => copy(records, org, id, &c.actor.email).await,
                    "remove" => forget(records, org, id).await,
                    other => act(records, org, id, other, &c.actor.email).await,
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "pick_web_campaign_version",
            "Ends the test of a website campaign: everybody sees one version from now on, or the test goes on.",
            |c: ToolCall, a: WinArgs| async move {
                decide(&c.state.records, &c.org, &a.web_campaign_id, &a.version).await
            },
        )
        .confirmed(),
        McpTool::write(
            "handle_web_lead",
            "Marks a lead of the website as dealt with, or puts it back on the list.",
            |c: ToolCall, a: LeadArgs| async move {
                handle(&c.state.records, &c.org, &a.lead_id, a.handled).await
            },
        ),
        McpTool::write(
            "update_website_safety",
            "Takes every campaign off the website at once (with the reason) or puts them back, and sets how many pop-ups one visit gets.",
            |c: ToolCall, a: SafetyArgs| async move {
                let s = Safety {
                    off: a.off,
                    reason: c.reason.filter(|_| a.off).unwrap_or_default(),
                    max_per_visit: a.max_per_visit,
                };
                keep_safety(&c.state.records, &c.org, s, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}
