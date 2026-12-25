//! The portal's own API, under `/api/o/{org}`. Anyone who can open Tests in the organization reads everything, runs
//! cases and raises bugs; tokens, settings and deleting test runs are for its owners and admins. The MCP tools call
//! the same functions.

use crate::bug_share::{self, NewShare};
use crate::bugs::{self, NewBug};
use crate::case_files::{self, Delete};
use crate::desk::{self, NewComment};
use crate::errors::{self, ScreenQuery};
use crate::manual::{self, Assign, EditRun, Executed, NewRun};
use crate::runs::{self, Pick, TestQuery};
use crate::settings::{self, Save};
use crate::tokens::{self, NewToken};
use crate::util::{Who, who};
use crate::{bug_page, case_log, code, confidence, intake, load, overview, scenarios, tickets};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};
use std::collections::HashMap;

type Params = Query<HashMap<String, String>>;
type Answer = ApiResult<Json<Value>>;
type Made = ApiResult<(StatusCode, Json<Value>)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(crate::platform::router())
        .route("/o/{org}/front", get(front))
        .route("/o/{org}/quality", get(quality))
        .route("/o/{org}/code-quality", get(code_quality))
        .route("/o/{org}/inventory", get(inventory_page))
        .route("/o/{org}/screens", get(screens))
        .route("/o/{org}/scenarios", get(scenario_list))
        .route("/o/{org}/figures", get(figures))
        .route("/o/{org}/speed", get(speed))
        .route("/o/{org}/run-choices", get(choices))
        .route("/o/{org}/trend", get(trend))
        .route("/o/{org}/flaky", get(flaky))
        .route("/o/{org}/history/{test}", get(history))
        .route("/o/{org}/runs/{id}", get(run).delete(remove_run))
        .route("/o/{org}/runs/{id}/tests", get(tests))
        .route("/o/{org}/runs/{id}/compare", get(compare))
        .route("/o/{org}/runs/{id}/bugs", post(bug_of_test))
        .route("/o/{org}/ci/tokens", get(list_tokens).post(new_token))
        .route("/o/{org}/ci/tokens/{id}", delete(revoke_token))
        .route(
            "/o/{org}/tests-settings",
            get(read_settings).put(save_settings),
        )
        .route("/o/{org}/cases/{id}/page", get(case))
        .route("/o/{org}/cases/{id}/changes", get(case_changes))
        .route("/o/{org}/cases/{id}/delete", post(delete_case))
        .route("/o/{org}/case-deletions", get(case_deletions))
        .route("/o/{org}/bugs/{id}/page", get(bug))
        .route("/o/{org}/bugs/{id}/ticket", post(ticket_of_bug))
        .route("/o/{org}/bugs/{id}/share", post(share_bug))
        .route("/o/{org}/cases/{id}/comments", post(comment))
        .route(
            "/o/{org}/cases/{id}/comments/{comment}",
            put(recomment).delete(uncomment),
        )
        .route("/o/{org}/manual-runs", post(start))
        .route(
            "/o/{org}/manual-runs/{id}",
            get(manual_run).put(edit_run).delete(remove_manual),
        )
        .route("/o/{org}/manual-runs/{id}/assign", post(assign))
        .route("/o/{org}/manual-runs/{id}/finish", post(finish))
        .route("/o/{org}/manual-runs/{id}/reopen", post(reopen))
        .route("/o/{org}/case-results/{id}", put(record))
        .route("/o/{org}/case-results/{id}/bug", post(bug_of_result))
}

fn param<'a>(q: &'a HashMap<String, String>, key: &str) -> &'a str {
    q.get(key).map_or("", |v| v.trim())
}

fn pick(q: &HashMap<String, String>) -> Pick {
    Pick {
        project: param(q, "project").to_owned(),
        kind: param(q, "kind").to_owned(),
        branch: param(q, "branch").to_owned(),
    }
}

async fn quality(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(match param(&q, "project") {
        "" => confidence::of_all(&s.records, &org).await?,
        id => confidence::of_project(&s.records, &org, id).await?,
    }))
}

async fn front(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(overview::page(&s.records, &org).await?))
}

async fn code_quality(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    let (project, branch) = (param(&q, "project"), param(&q, "branch"));
    Ok(Json(
        code::of_project(&s.records, &org, project, branch).await?,
    ))
}

async fn inventory_page(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    let project = param(&q, "project");
    Ok(Json(
        crate::inventory::of_project(&s.records, &org, project).await?,
    ))
}

async fn screens(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    let query = ScreenQuery {
        app: param(&q, "app").to_owned(),
        crashed: param(&q, "crashed") == "true",
        days: param(&q, "days").parse().unwrap_or(30),
    };
    Ok(Json(errors::screens(&s.records, &org, &query).await?))
}

async fn scenario_list(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(scenarios::list(&s.records, &org, &pick(&q)).await?))
}

async fn figures(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    let days = param(&q, "days").parse().unwrap_or(30);
    Ok(Json(
        load::figures(&s.records, &org, &pick(&q), days).await?,
    ))
}

async fn speed(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(load::speed(&s.records, &org, &pick(&q)).await?))
}

async fn case_changes(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(case_log::list(&s.records, &org, &id).await?))
}

async fn choices(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(
        runs::choices(&s.records, &org, param(&q, "project")).await?,
    ))
}

async fn trend(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    let days = param(&q, "days").parse().unwrap_or(30);
    Ok(Json(
        json!({ "items": runs::trend(&s.records, &org, &pick(&q), days).await? }),
    ))
}

async fn flaky(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(runs::flaky(&s.records, &org, &pick(&q)).await?))
}

async fn history(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, test)): Path<(String, String)>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(
        runs::history(&s.records, &org, param(&q, "project"), &test).await?,
    ))
}

async fn run(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(runs::detail(&s.records, &org, &id).await?))
}

async fn remove_run(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(runs::remove_by(&s.records, &org, &who, &id).await?))
}

async fn tests(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    let query = TestQuery {
        status: param(&q, "status").to_owned(),
        q: param(&q, "q").to_owned(),
        suite: q.get("suite").cloned(),
        slowest: param(&q, "sort") == "slowest",
        page: param(&q, "page").parse().unwrap_or(1),
    };
    Ok(Json(runs::page(&s.records, &org, &id, &query).await?))
}

async fn compare(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Params,
) -> Answer {
    who(&s, &h, &org).await?;
    let with = Some(param(&q, "with")).filter(|w| !w.is_empty());
    Ok(Json(runs::compare(&s.records, &org, &id, with).await?))
}

/// A raised bug; `created` is false when the failure already had one.
pub fn raised((bug, created): (RecordView, bool)) -> Value {
    json!({ "bug": bug.json(), "created": created })
}

fn made(v: Value) -> (StatusCode, Json<Value>) {
    let code = if v["created"] == json!(false) {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    (code, Json(v))
}

async fn bug_of_test(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<NewBug>,
) -> Made {
    let who = who(&s, &h, &org).await?;
    raise(&s.records, &org, &who, Failure::Test(&id), &input)
        .await
        .map(made)
}

async fn bug_of_result(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<NewBug>,
) -> Made {
    let who = who(&s, &h, &org).await?;
    raise(&s.records, &org, &who, Failure::Case(&id), &input)
        .await
        .map(made)
}

/// What failed: a test of an automated run (by the run's id), or a case of a manual run (by the result's id).
pub enum Failure<'a> {
    Test(&'a str),
    Case(&'a str),
}

pub async fn raise(
    records: &Records,
    org: &str,
    who: &Who,
    of: Failure<'_>,
    input: &NewBug,
) -> ApiResult<Value> {
    bugs::check_severity(records, org, &input.severity)?;
    Ok(raised(match of {
        Failure::Test(run) => bugs::raise_for_test(records, org, who, run, input).await?,
        Failure::Case(result) => bugs::raise_for_result(records, org, who, result, input).await?,
    }))
}

async fn list_tokens(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    let project = Some(param(&q, "project")).filter(|p| !p.is_empty());
    let items = tokens::list(&s.records, &org, project).await?;
    Ok(Json(json!({ "items": items, "manages": who.manages,
        "address": format!("{}/api/ci", s.cfg.public_origin), "chunkBytes": intake::CHUNK_BYTES })))
}

async fn new_token(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<NewToken>,
) -> Made {
    let who = who(&s, &h, &org).await?;
    Ok(made(tokens::create(&s.records, &org, &who, &input).await?))
}

async fn revoke_token(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(tokens::revoke(&s.records, &org, &who, &id).await?))
}

async fn read_settings(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(json!(settings::get(&s.records, &org).await?)))
}

async fn save_settings(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Save>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(json!(
        settings::save(&s.records, &org, &who, &input).await?
    )))
}

async fn case(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(desk::case(&s.records, &org, &id).await?))
}

async fn bug(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(bug_page::page(&s.records, &org, &id).await?))
}

async fn ticket_of_bug(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    let bug = tickets::want(&s.records, &org, &who, &id).await?;
    Ok(Json(bug.json()))
}

async fn delete_case(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Delete>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        case_files::delete(&s.records, &org, &who, &id, &input).await?,
    ))
}

async fn case_deletions(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    who(&s, &h, &org).await?;
    Ok(Json(case_files::list(&s.records, &org, 50).await?))
}

async fn comment(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<NewComment>,
) -> Made {
    let who = who(&s, &h, &org).await?;
    Ok(made(
        desk::add_comment(&s.records, &org, &who, &id, &input.body).await?,
    ))
}

async fn recomment(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, comment)): Path<(String, String, String)>,
    Json(input): Json<NewComment>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        desk::edit_comment(&s.records, &org, &who, (&id, &comment), &input.body).await?,
    ))
}

async fn share_bug(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<NewShare>,
) -> Made {
    let who = who(&s, &h, &org).await?;
    Ok(made(
        bug_share::create(&s.records, &org, &who, &id, &input).await?,
    ))
}

async fn uncomment(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, comment)): Path<(String, String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        desk::remove_comment(&s.records, &org, &who, &id, &comment).await?,
    ))
}

async fn start(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<NewRun>,
) -> Made {
    let who = who(&s, &h, &org).await?;
    Ok(made(manual::start(&s.records, &org, &who, &input).await?))
}

async fn manual_run(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    let mut v = manual::detail(&s.records, &org, &id).await?;
    v["owns"] = json!(who.manages || v["run"]["createdBy"] == json!(who.email));
    Ok(Json(v))
}

async fn edit_run(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<EditRun>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        manual::edit(&s.records, &org, &who, &id, &input).await?,
    ))
}

async fn remove_manual(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(manual::remove(&s.records, &org, &who, &id).await?))
}

async fn assign(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Assign>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        manual::assign(&s.records, &org, &who, &id, &input).await?,
    ))
}

async fn finish(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        manual::finish(&s.records, &org, &who, &id, true).await?,
    ))
}

async fn reopen(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        manual::finish(&s.records, &org, &who, &id, false).await?,
    ))
}

async fn record(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Executed>,
) -> Answer {
    let who = who(&s, &h, &org).await?;
    Ok(Json(
        manual::record(&s.records, &org, &who, &id, &input).await?,
    ))
}
