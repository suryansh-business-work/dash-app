//! The routes and MCP tools of contests, points and leaderboards: everybody of the portal reads, writes drafts and asks
//! for approval; owners and admins open contests, publish winners, set what counts and give points by hand.

use super::points::{self, Give, Plan, Search};
use super::{
    Contest, act, ask, board, copy, forget, forget_template, list, may_change, results, save,
};
use super::{save_template, templates};
use crate::common::{manager, viewer};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post, routing::put};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

type Res = ApiResult<Json<Value>>;
type One = Path<(String, String)>;
type Two = Path<(String, String, String)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/contests", get(list_route).post(create_route))
        .route(
            "/o/{org}/contests/{id}",
            get(detail_route).put(change_route),
        )
        .route("/o/{org}/contests/{id}/entries", get(entries_route))
        .route(
            "/o/{org}/contests/{id}/entries/{entry}/out",
            post(out_route),
        )
        .route("/o/{org}/contests/{id}/ask", post(ask_route))
        .route("/o/{org}/contests/{id}/{action}", post(act_route))
        .route(
            "/o/{org}/contest-templates",
            get(templates_route).post(new_template_route),
        )
        .route("/o/{org}/contest-templates/{id}", put(template_route))
        .route(
            "/o/{org}/contest-templates/{id}/remove",
            post(drop_template_route),
        )
        .route("/o/{org}/contest-results/publish", post(publish_route))
        .route("/o/{org}/contest-results/ask", post(ask_results_route))
        .route("/o/{org}/contest-results/given", post(given_route))
        .route("/o/{org}/points/plan", get(plan_route).put(keep_plan_route))
        .route("/o/{org}/points/history", get(history_route))
        .route("/o/{org}/points/person", get(person_route))
        .route("/o/{org}/points/give", post(give_route))
        .route("/o/{org}/points/boards/{board}", get(board_route))
}

/// A contest as a form sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    contest: Contest,
    /// The revision the change started from.
    #[serde(default)]
    rev: Option<i64>,
}

async fn list_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(list(&st.records, &org).await?))
}

async fn detail_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(results::detail(&st.records, &org, &id).await?))
}

async fn create_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Change>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        save(&st.records, &org, None, i.contest, None, &who.email).await?,
    ))
}

async fn change_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Change>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    may_change(&st.records, &org, &id, &who).await?;
    let saved = save(&st.records, &org, Some(&id), i.contest, i.rev, &who.email);
    Ok(Json(saved.await?))
}

async fn entries_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(results::entries(&st.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct Why {
    /// Empty puts them back in.
    #[serde(default)]
    why: String,
}

async fn out_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, entry)): Two,
    Json(i): Json<Why>,
) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(
        results::take_out(&st.records, &org, &id, &entry, &i.why).await?,
    ))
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
    Ok(Json(
        ask(&st.records, &org, &id, &i.reviewer, &i.note, &who.email).await?,
    ))
}

/// copy, which everybody may; start, recall, pause, resume, end, cancel, archive and remove for owners and admins.
async fn act_route(State(st): State<AppState>, h: HeaderMap, Path((org, id, action)): Two) -> Res {
    let records = &st.records;
    if action == "copy" {
        let who = viewer(&st, &h, &org).await?;
        return Ok(Json(copy(records, &org, &id, &who.email).await?));
    }
    let who = manager(&st, &h, &org).await?;
    Ok(Json(match action.as_str() {
        "remove" => forget(records, &org, &id, &who.email).await?,
        _ => act(records, &org, &id, &action, &who.email).await?,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shape {
    name: String,
    contest: Contest,
}

async fn templates_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(templates(&st.records, &org).await?))
}

async fn new_template_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Shape>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        save_template(&st.records, &org, None, &i.name, i.contest, &who.email).await?,
    ))
}

async fn template_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Shape>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let saved = save_template(&st.records, &org, Some(&id), &i.name, i.contest, &who.email);
    Ok(Json(saved.await?))
}

async fn drop_template_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
) -> Res {
    manager(&st, &h, &org).await?;
    Ok(Json(forget_template(&st.records, &org, &id).await?))
}

/// What winners are published of, and why a published result is corrected.
#[derive(Deserialize)]
struct Say {
    /// `contest:<id>` or `board:<board>:<month or year>`.
    about: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    reviewer: String,
}

async fn publish_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Say>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        results::publish(&st.records, &org, &i.about, &i.reason, &who.email).await?,
    ))
}

async fn ask_results_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Say>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let asked = results::ask(
        &st.records,
        &org,
        &i.about,
        &i.reviewer,
        &i.reason,
        &who.email,
    );
    Ok(Json(asked.await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Given {
    /// `contest:<id>`, or `board:<board>:<month or year>`.
    about: String,
    /// `who` of a row of the published result.
    who: String,
    /// True when they got their reward.
    given: bool,
}

async fn given_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Given>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let kept = results::hand_over(&st.records, &org, &i.about, &i.who, i.given, &who.email);
    Ok(Json(kept.await?))
}

async fn plan_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(json!(points::plan(&st.records, &org).await?)))
}

async fn keep_plan_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Plan>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(json!(
        points::keep_plan(&st.records, &org, p, &who.email).await?
    )))
}

async fn history_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Search>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(points::history(&st.records, &org, &q).await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Whose {
    email: String,
}

async fn person_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Whose>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(points::person(&st.records, &org, &q.email).await?))
}

async fn give_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(g): Json<Give>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(points::give(&st.records, &org, g, &who.email).await?))
}

async fn board_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Query(q): Query<board::Asked>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(board::show(&st.records, &org, &id, &q.period).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct IdArgs {
    /// The contest's id, from list_contests.
    contest_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    /// Empty to make a new draft; the id of the one to change otherwise.
    #[serde(default)]
    contest_id: String,
    /// All its details: what is left out goes back to the default.
    contest: Contest,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ActArgs {
    contest_id: String,
    /// start, recall (back to draft before it opens), pause, resume, end, cancel, archive, copy, or remove (with its
    /// entries and results).
    action: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AskArgs {
    /// A contest that is a draft, from list_contests.
    contest_id: String,
    /// The email of who should decide; empty for any owner or admin.
    #[serde(default)]
    reviewer: String,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct OutArgs {
    contest_id: String,
    /// From list_contest_entries.
    entry_id: String,
    /// Why they are out; empty puts them back in.
    #[serde(default)]
    why: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PublishArgs {
    /// `contest:<id>` for a contest that ended, or `board:<board>:<2026-11 or 2026>` for a month or year that is over.
    about: String,
    /// What was wrong; needed to correct a result that is published.
    #[serde(default)]
    correction: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AskPublishArgs {
    /// `contest:<id>` for a contest that ended, or `board:<board>:<2026-11 or 2026>` for a month or year that is over.
    about: String,
    #[serde(default)]
    correction: String,
    /// The email of who should decide; empty for any owner or admin.
    #[serde(default)]
    reviewer: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TemplateArgs {
    /// Empty to make a new one.
    #[serde(default)]
    template_id: String,
    name: String,
    /// What new contests start with; dates are left out.
    contest: Contest,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TemplateId {
    template_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct BoardArgs {
    /// The board's id, from get_points_settings.
    board: String,
    /// month, year, all, or one like 2026-11 or 2026.
    #[serde(default)]
    period: String,
}

pub fn tools() -> Vec<McpTool> {
    let mut all = contest_tools();
    all.extend(point_tools());
    all
}

fn contest_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_contests",
            "The quizzes, polls, votes, ratings and prize draws with their state, dates and number of people.",
            |c: ToolCall, _: Nothing| async move { list(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "get_contest",
            "One contest: its questions, people, counts, how it stands and every published result.",
            |c: ToolCall, a: IdArgs| async move {
                results::detail(&c.state.records, &c.org, &a.contest_id).await
            },
        ),
        McpTool::read(
            "list_contest_entries",
            "Who takes part in a contest with their answers and score, the best first.",
            |c: ToolCall, a: IdArgs| async move {
                results::entries(&c.state.records, &c.org, &a.contest_id).await
            },
        ),
        McpTool::write(
            "save_contest",
            "Makes a contest as a draft, or changes one. Once people took part its questions stay. Open it with change_contest, or send it to submit_contest_for_approval.",
            |c: ToolCall, a: SaveArgs| async move {
                let id = Some(a.contest_id.as_str()).filter(|i| !i.is_empty());
                save(&c.state.records, &c.org, id, a.contest, None, &c.actor.email).await
            },
        ),
        McpTool::write(
            "change_contest",
            "Opens a contest, takes it back, pauses, resumes, ends, cancels, archives, copies or deletes it.",
            |c: ToolCall, a: ActArgs| async move {
                let (records, org, id, by) = (&c.state.records, &c.org, &a.contest_id, &c.actor.email);
                match a.action.as_str() {
                    "copy" => copy(records, org, id, by).await,
                    "remove" => forget(records, org, id, by).await,
                    other => act(records, org, id, other, by).await,
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "submit_contest_for_approval",
            "Sends a draft contest to the approval queue; approving it opens it on its day.",
            |c: ToolCall, a: AskArgs| async move {
                ask(&c.state.records, &c.org, &a.contest_id, &a.reviewer, &a.note, &c.actor.email).await
            },
        ),
        McpTool::write(
            "take_out_contest_entry",
            "Takes somebody out of a contest with the reason, or puts them back in. Their answers stay on file.",
            |c: ToolCall, a: OutArgs| async move {
                results::take_out(&c.state.records, &c.org, &a.contest_id, &a.entry_id, &a.why).await
            },
        )
        .confirmed(),
        McpTool::write(
            "publish_contest_results",
            "Publishes the winners of a contest that ended, or of a finished month or year of a leaderboard, for everybody, and tells the winners of a contest. Again with a correction it makes a new version.",
            |c: ToolCall, a: PublishArgs| async move {
                results::publish(&c.state.records, &c.org, &a.about, &a.correction, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "submit_contest_results_for_approval",
            "Asks an owner or admin to publish the winners of a contest, or of a finished month or year of a leaderboard.",
            |c: ToolCall, a: AskPublishArgs| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                results::ask(records, &c.org, &a.about, &a.reviewer, &a.correction, by).await
            },
        ),
        McpTool::write(
            "mark_contest_reward_given",
            "Notes that a winner got their reward, or that it was a mistake.",
            |c: ToolCall, a: Given| async move {
                results::hand_over(&c.state.records, &c.org, &a.about, &a.who, a.given, &c.actor.email).await
            },
        ),
        McpTool::read(
            "list_contest_templates",
            "The organization's own contests to start from.",
            |c: ToolCall, _: Nothing| async move { templates(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "save_contest_template",
            "Keeps a contest to start new ones from, or changes a template.",
            |c: ToolCall, a: TemplateArgs| async move {
                let id = Some(a.template_id.as_str()).filter(|i| !i.is_empty());
                save_template(&c.state.records, &c.org, id, &a.name, a.contest, &c.actor.email).await
            },
        ),
        McpTool::write(
            "delete_contest_template",
            "Deletes a template. Contests made from it stay.",
            |c: ToolCall, a: TemplateId| async move {
                forget_template(&c.state.records, &c.org, &a.template_id).await
            },
        )
        .confirmed(),
    ]
}

fn point_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_points_settings",
            "The leaderboards, what each action counts and what the places of a month or year bring.",
            |c: ToolCall, _: Nothing| async move { Ok(json!(points::plan(&c.state.records, &c.org).await?)) },
        ),
        McpTool::write(
            "update_points_settings",
            "Sets the leaderboards, what each action counts and the rewards. It counts from now on; points given before stay.",
            |c: ToolCall, p: Plan| async move {
                Ok(json!(points::keep_plan(&c.state.records, &c.org, p, &c.actor.email).await?))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_points_history",
            "Every time somebody got or lost points, the newest first. Nothing in it is ever changed.",
            |c: ToolCall, s: Search| async move { points::history(&c.state.records, &c.org, &s).await },
        ),
        McpTool::read(
            "get_points_of_person",
            "What one person has on each board and their last lines.",
            |c: ToolCall, a: Whose| async move { points::person(&c.state.records, &c.org, &a.email).await },
        ),
        McpTool::read(
            "get_leaderboard",
            "The places of a leaderboard in a month, a year or all time, with what the places bring.",
            |c: ToolCall, a: BoardArgs| async move {
                board::show(&c.state.records, &c.org, &a.board, &a.period).await
            },
        ),
        McpTool::write(
            "give_points",
            "Gives somebody points by hand, or takes some away with a number below zero. The note is kept in the history.",
            |c: ToolCall, g: Give| async move { points::give(&c.state.records, &c.org, g, &c.actor.email).await },
        )
        .confirmed(),
    ]
}
