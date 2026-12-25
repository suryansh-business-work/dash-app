//! The portal's own routes, under `/api/o/{org}`. Bots, numbers, settings and the logs are for owners and admins to
//! change (the AI tools' log also to read); every member may read the rest, answer chats, start a bot for one person
//! and stop a run.

use crate::bots::{self, LinkInput, SaveInput, VersionInput};
use crate::chats::{self, Query as Filter, SayInput, SeenInput, StartInput};
use crate::flow::{self, Graph, TestInput, Vars};
use crate::report::{self, ReportInput};
use crate::store::{self, Settings, text};
use crate::templates;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::Actor;
use serde::Deserialize;
use serde_json::{Map, Value, json};

type At = Path<(String, String)>;
type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/bots", get(bot_list).post(bot_create))
        .route("/o/{org}/bots/check", post(bot_check))
        .route(
            "/o/{org}/bots/{id}",
            get(bot_read).put(bot_save).delete(bot_delete),
        )
        .route("/o/{org}/bots/{id}/status", post(bot_status))
        .route("/o/{org}/bots/{id}/publish", post(bot_publish))
        .route("/o/{org}/bots/{id}/discard", post(bot_discard))
        .route("/o/{org}/bots/{id}/duplicate", post(bot_duplicate))
        .route("/o/{org}/bots/{id}/test", post(bot_test))
        .route("/o/{org}/bots/{id}/start", post(bot_start))
        .route("/o/{org}/numbers", get(number_list))
        .route("/o/{org}/numbers/{id}", put(number_link))
        .route("/o/{org}/templates", get(template_list))
        .route("/o/{org}/chats", get(chat_list))
        .route("/o/{org}/chats/{id}", get(chat_read))
        .route("/o/{org}/chats/{id}/reply", post(chat_reply))
        .route("/o/{org}/chats/{id}/pause", post(chat_pause))
        .route("/o/{org}/chats/{id}/release", post(chat_release))
        .route(
            "/o/{org}/waiting-chats",
            get(waiting_read).put(waiting_seen),
        )
        .route("/o/{org}/report", get(report_read))
        .route("/o/{org}/runs", get(run_list))
        .route("/o/{org}/runs/{id}", get(run_read))
        .route("/o/{org}/runs/{id}/cancel", post(run_cancel))
        .route("/o/{org}/log", get(log_list))
        .route("/o/{org}/tool-log", get(tool_log))
        .route(
            "/o/{org}/bot-settings",
            get(settings_read).put(settings_save),
        )
}

async fn member(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<User> {
    Ok(state.org(headers, org).await?.0)
}

async fn admin(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Actor> {
    let (user, access) = state.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(
            "Only an owner or admin of this organization can do this.",
        ));
    }
    Ok(Actor::person(&user.email))
}

// ---- Bots ----

async fn bot_list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "items": bots::list(&s.records, &org).await? }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    #[serde(default)]
    values: Map<String, Value>,
    #[serde(default)]
    graph: Option<Graph>,
}

async fn bot_create(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CreateInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = admin(&s, &headers, &org).await?;
    let bot = bots::create(&s.records, &org, &input.values, input.graph, &actor).await?;
    Ok((StatusCode::CREATED, Json(bot.json())))
}

/// What is wrong with steps and settings that are not saved yet.
async fn bot_check(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CreateInput>,
) -> Answer {
    member(&s, &headers, &org).await?;
    let graph = input.graph.unwrap_or_default();
    let found = bots::problems(&s.records, &org, &input.values, &graph).await?;
    Ok(Json(json!({ "issues": found })))
}

async fn bot_read(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): At) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(bots::read(&s.records, &org, &id).await?))
}

async fn bot_save(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<SaveInput>,
) -> Answer {
    let actor = admin(&s, &headers, &org).await?;
    Ok(Json(
        bots::save(&s.records, &org, &id, input, &actor).await?,
    ))
}

async fn bot_delete(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
) -> ApiResult<StatusCode> {
    let actor = admin(&s, &headers, &org).await?;
    bots::delete(&s.records, &org, &id, &actor).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusInput {
    status: String,
}

async fn bot_status(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<StatusInput>,
) -> Answer {
    let actor = admin(&s, &headers, &org).await?;
    let bot = bots::set_status(&s.records, &org, &id, &input.status, &actor).await?;
    Ok(Json(bot.json()))
}

async fn bot_publish(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<VersionInput>,
) -> Answer {
    let actor = admin(&s, &headers, &org).await?;
    Ok(Json(
        bots::publish(&s.records, &org, &id, &input, &actor).await?,
    ))
}

async fn bot_discard(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<VersionInput>,
) -> Answer {
    let actor = admin(&s, &headers, &org).await?;
    Ok(Json(
        bots::discard(&s.records, &org, &id, &input, &actor).await?,
    ))
}

async fn bot_duplicate(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = admin(&s, &headers, &org).await?;
    let bot = bots::duplicate(&s.records, &org, &id, &actor).await?;
    Ok((StatusCode::CREATED, Json(bot.json())))
}

#[derive(Deserialize)]
struct TryInput {
    /// Steps that are not saved yet; left out, the saved ones.
    #[serde(default)]
    graph: Option<Graph>,
    #[serde(default)]
    input: TestInput,
}

/// A test run: nothing is sent and no model is asked.
async fn bot_test(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(body): Json<TryInput>,
) -> Answer {
    member(&s, &headers, &org).await?;
    let run = try_out(&s, &org, &id, body.graph, &body.input).await?;
    Ok(Json(json!(run)))
}

pub async fn try_out(
    s: &AppState,
    org: &str,
    id: &str,
    graph: Option<Graph>,
    input: &TestInput,
) -> ApiResult<flow::TestRun> {
    let bot = bots::one(&s.records, org, id).await?;
    let graph = match graph {
        Some(g) => g,
        None => bots::drawn(&s.records, org, id).await?,
    };
    let vars: Vars = [
        ("bot", text(&bot.values, "name").to_owned()),
        ("business", store::business(&s.records, org).await?),
        (
            "number",
            store::tags(&bot.values, "numbers")
                .next()
                .unwrap_or_default()
                .to_owned(),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    Ok(flow::simulate(&graph, input, vars))
}

async fn bot_start(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<StartInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = member(&s, &headers, &org).await?;
    let started = chats::start(&s.records, &org, &id, &input, &user.email).await?;
    Ok((StatusCode::ACCEPTED, Json(started)))
}

// ---- Numbers ----

async fn number_list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "items": bots::numbers(&s.records, &org).await? }),
    ))
}

async fn number_link(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<LinkInput>,
) -> Answer {
    let actor = admin(&s, &headers, &org).await?;
    Ok(Json(
        bots::link(&s.records, &org, &id, &input, &actor).await?,
    ))
}

async fn template_list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Filter>,
) -> Answer {
    member(&s, &headers, &org).await?;
    let words = q.get("q").map_or("", String::as_str);
    Ok(Json(templates::list(&s.records, &org, words).await?))
}

// ---- Chats ----

async fn chat_list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Filter>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(chats::list(&s.records, &org, &q).await?))
}

#[derive(Deserialize)]
struct Before {
    #[serde(default)]
    before: Option<i64>,
}

async fn chat_read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Query(q): Query<Before>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(chats::read(&s.records, &org, &id, q.before).await?))
}

async fn chat_reply(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<SayInput>,
) -> Answer {
    let user = member(&s, &headers, &org).await?;
    Ok(Json(
        chats::say(&s.records, &org, &id, &input, &user.email).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct PauseInput {
    hours: Option<f64>,
}

async fn chat_pause(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
    Json(input): Json<PauseInput>,
) -> Answer {
    let user = member(&s, &headers, &org).await?;
    Ok(Json(
        chats::pause(&s.records, &org, &id, input.hours, &user.email).await?,
    ))
}

async fn chat_release(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): At,
) -> Answer {
    let user = member(&s, &headers, &org).await?;
    Ok(Json(
        chats::release(&s.records, &org, &id, &user.email).await?,
    ))
}

/// Who waits for a person, for the bell.
async fn waiting_read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let user = member(&s, &headers, &org).await?;
    Ok(Json(chats::waiting(&s.records, &org, &user.email).await?))
}

async fn waiting_seen(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SeenInput>,
) -> Answer {
    let user = member(&s, &headers, &org).await?;
    Ok(Json(
        chats::seen(&s.records, &org, &user.email, &input).await?,
    ))
}

// ---- History ----

/// What the bots did in a range of days.
async fn report_read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<ReportInput>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(report::read(&s.records, &org, &q).await?))
}

async fn run_list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Filter>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(chats::runs(&s.records, &org, &q).await?))
}

async fn run_read(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): At) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(chats::run(&s.records, &org, &id).await?))
}

async fn run_cancel(State(s): State<AppState>, headers: HeaderMap, Path((org, id)): At) -> Answer {
    let user = member(&s, &headers, &org).await?;
    Ok(Json(
        chats::cancel(&s.records, &org, &id, &user.email).await?,
    ))
}

async fn log_list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Filter>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(chats::events(&s.records, &org, &q).await?))
}

async fn tool_log(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Filter>,
) -> Answer {
    admin(&s, &headers, &org).await?;
    Ok(Json(chats::tool_log(&s.records, &org, &q).await?))
}

async fn settings_read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    member(&s, &headers, &org).await?;
    Ok(Json(json!(store::settings(&s.records, &org).await?)))
}

async fn settings_save(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Settings>,
) -> Answer {
    admin(&s, &headers, &org).await?;
    Ok(Json(json!(
        store::save_settings(&s.records, &org, input).await?
    )))
}
