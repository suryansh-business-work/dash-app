//! The AI API (under /api, behind the engine's write guard). Reading the organization's usage and changing limits,
//! features, flows and monitoring is for owners and admins ([`Desk`]); every member ([`Member`]) may see their own
//! allowance, ask for more, and use the prompt library.

use crate::allowances::{CheckInput, DecideInput, RequestInput, TargetInput};
use crate::automation::GraphInput;
use crate::budget::BudgetInput;
use crate::calls::CallInput;
use crate::desk::{Desk, Member, days_of, pick};
use crate::flows::TestInput;
use crate::library::{EventInput, ShareInput};
use crate::uploads::VerdictInput;
use axum::extract::Query as Params;
use axum::http::StatusCode;
use axum::routing::{MethodRouter, get, post, put};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

type Query = Params<HashMap<String, String>>;
type Answer = ApiResult<Json<Value>>;
type Made = ApiResult<(StatusCode, Json<Value>)>;

pub fn router() -> Router<AppState> {
    let routes: [(&str, MethodRouter<AppState>); 47] = [
        ("overview", get(overview)),
        ("features/dashboard", get(features_dashboard)),
        ("features/{id}", get(feature_detail)),
        ("features/{id}/switch", post(feature_switch)),
        ("calls", get(call_log).post(record_call)),
        ("calls/{id}", get(call_detail)),
        ("limits", get(limits_overview)),
        ("limits/me", get(my_limit)),
        ("limits/person", get(limit_person)),
        ("limits/check", post(limit_check)),
        ("limits/set", post(limit_set)),
        ("limits/extra", post(limit_extra)),
        ("limits/block", post(limit_block)),
        ("limits/reset", post(limit_reset)),
        ("limits/budget", post(limit_budget)),
        ("limits/history", get(history)),
        ("limits/subscriptions", get(own_apps)),
        ("limit-requests", post(request_more)),
        ("limit-requests/{id}/decide", post(decide)),
        ("models", get(spend)),
        ("rates/{id}/provider", post(follow_provider)),
        ("prompts", get(prompt_list)),
        ("prompts/dashboard", get(library_dashboard)),
        ("prompts/{id}", get(prompt_detail)),
        ("prompts/{id}/preview", post(prompt_preview)),
        ("prompts/{id}/versions", get(prompt_versions)),
        ("prompts/{id}/restore", post(prompt_restore)),
        ("prompts/{id}/reset", post(prompt_reset)),
        ("prompts/{id}/archive", post(prompt_archive)),
        ("prompts/{id}/duplicate", post(prompt_duplicate)),
        ("prompts/{id}/review", post(prompt_review)),
        ("prompts/{id}/events", post(prompt_event)),
        ("prompts/{id}/analytics", get(prompt_analytics)),
        ("prompts/{id}/share", post(prompt_share)),
        ("flows/options", get(flow_options)),
        ("flows/{id}/validate", post(flow_validate)),
        ("flows/{id}/graph", post(flow_graph)),
        ("flows/{id}/status", post(flow_status)),
        ("flows/{id}/test", post(flow_test)),
        ("flows/{id}/run", post(flow_run)),
        ("runs/{id}/cancel", post(run_cancel)),
        ("monitoring/notice", get(monitoring_notice)),
        ("monitoring/settings", get(monitoring_get)),
        ("monitoring/settings", put(monitoring_put)),
        ("checks/{id}/verdict", post(check_verdict)),
        ("checks/{id}/look", post(check_look)),
        ("checks/{id}/settle", post(check_settle)),
    ];
    routes.into_iter().fold(Router::new(), |r, (path, to)| {
        r.route(&format!("/o/{{org}}/{path}"), to)
    })
}

fn made(v: Value) -> Made {
    Ok((StatusCode::CREATED, Json(v)))
}

/* ------------------------------- dashboards ------------------------------- */

async fn overview(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.overview(days_of(&q)).await?))
}

async fn features_dashboard(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.features_dashboard(days_of(&q)).await?))
}

async fn feature_detail(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.feature_detail(days_of(&q)).await?))
}

#[derive(Deserialize)]
struct SwitchInput {
    enabled: bool,
}

async fn feature_switch(d: Desk, Json(input): Json<SwitchInput>) -> Answer {
    Ok(Json(d.switch_feature(input.enabled).await?.json()))
}

async fn history(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.history(&q).await?))
}

async fn own_apps(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.own_apps(days_of(&q)).await?))
}

async fn spend(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.spend(days_of(&q)).await?))
}

async fn follow_provider(d: Desk) -> Answer {
    Ok(Json(d.follow_provider().await?.json()))
}

async fn library_dashboard(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.library_dashboard(days_of(&q)).await?))
}

/* ---------------------------------- calls --------------------------------- */

async fn call_log(d: Desk, Params(q): Query) -> Answer {
    Ok(Json(d.call_log(&q).await?))
}

async fn record_call(d: Desk, Json(input): Json<CallInput>) -> Made {
    made(d.report_call(&input).await?.json())
}

async fn call_detail(d: Desk) -> Answer {
    Ok(Json(d.call_detail().await?))
}

/* --------------------------------- limits -------------------------------- */

async fn limits_overview(d: Desk) -> Answer {
    Ok(Json(d.limits_overview().await?))
}

async fn my_limit(Member(d): Member) -> Answer {
    Ok(Json(d.my_usage().await?))
}

async fn limit_person(d: Desk, Params(q): Query) -> Answer {
    let email = pick(&q, "email").unwrap_or_default();
    Ok(Json(d.person_usage(email, days_of(&q)).await?))
}

async fn limit_check(d: Desk, Json(input): Json<CheckInput>) -> Answer {
    Ok(Json(d.check(&input).await?))
}

async fn limit_set(d: Desk, Json(input): Json<TargetInput>) -> Answer {
    Ok(Json(d.set_limit(&input).await?))
}

async fn limit_extra(d: Desk, Json(input): Json<TargetInput>) -> Answer {
    Ok(Json(d.give_extra(&input).await?))
}

async fn limit_block(d: Desk, Json(input): Json<TargetInput>) -> Answer {
    Ok(Json(d.block(&input).await?))
}

async fn limit_reset(d: Desk, Json(input): Json<TargetInput>) -> Answer {
    Ok(Json(d.reset_limit(&input).await?))
}

async fn limit_budget(d: Desk, Json(input): Json<BudgetInput>) -> Answer {
    Ok(Json(d.set_budget(&input).await?))
}

async fn request_more(Member(d): Member, Json(input): Json<RequestInput>) -> Made {
    made(d.request_more(&input).await?.json())
}

async fn decide(d: Desk, Json(input): Json<DecideInput>) -> Answer {
    Ok(Json(d.decide(&input).await?))
}

/* -------------------------------- prompts -------------------------------- */

async fn prompt_list(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(d.prompt_list(&q).await?))
}

async fn prompt_detail(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(d.prompt_detail(days_of(&q)).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PreviewInput {
    vars: BTreeMap<String, String>,
}

async fn prompt_preview(Member(d): Member, Json(input): Json<PreviewInput>) -> Answer {
    Ok(Json(d.preview_prompt(&input.vars).await?))
}

async fn prompt_versions(Member(d): Member) -> Answer {
    Ok(Json(d.prompt_versions().await?))
}

#[derive(Deserialize)]
struct RestoreInput {
    version: i64,
}

async fn prompt_restore(Member(d): Member, Json(input): Json<RestoreInput>) -> Answer {
    Ok(Json(d.restore_prompt(input.version).await?.json()))
}

async fn prompt_reset(d: Desk) -> Answer {
    Ok(Json(d.reset_prompt().await?.json()))
}

#[derive(Deserialize)]
struct ArchiveInput {
    archived: bool,
}

async fn prompt_archive(Member(d): Member, Json(input): Json<ArchiveInput>) -> Answer {
    Ok(Json(d.archive_prompt(input.archived).await?.json()))
}

async fn prompt_duplicate(Member(d): Member) -> Made {
    made(d.duplicate_prompt().await?.json())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReviewInput {
    again: bool,
}

async fn prompt_review(Member(d): Member, Json(input): Json<ReviewInput>) -> Answer {
    Ok(Json(json!(d.review_prompt(input.again).await?)))
}

async fn prompt_event(Member(d): Member, Json(input): Json<EventInput>) -> Answer {
    Ok(Json(d.prompt_event(&input).await?))
}

async fn prompt_analytics(Member(d): Member, Params(q): Query) -> Answer {
    Ok(Json(d.prompt_analytics(days_of(&q)).await?))
}

async fn prompt_share(d: Desk, Json(input): Json<ShareInput>) -> Made {
    made(d.share_prompt(&input).await?)
}

/* --------------------------------- flows --------------------------------- */

async fn flow_options(d: Desk) -> Answer {
    Ok(Json(d.flow_options().await?))
}

async fn flow_validate(d: Desk) -> Answer {
    Ok(Json(d.check_flow().await?))
}

async fn flow_graph(d: Desk, Json(input): Json<GraphInput>) -> Answer {
    Ok(Json(d.save_graph(input).await?))
}

#[derive(Deserialize)]
struct StatusInput {
    status: String,
}

async fn flow_status(d: Desk, Json(input): Json<StatusInput>) -> Answer {
    Ok(Json(d.set_flow_status(&input.status).await?.json()))
}

async fn flow_run(d: Desk, Json(input): Json<TestInput>) -> Made {
    made(d.run_flow(&input).await?.json())
}

async fn run_cancel(d: Desk) -> Answer {
    Ok(Json(d.cancel_run().await?.json()))
}

async fn flow_test(d: Desk, Json(input): Json<TestInput>) -> Made {
    made(d.test_flow(&input).await?)
}

/* ------------------------------- monitoring ------------------------------ */

async fn monitoring_notice(Member(d): Member) -> Answer {
    Ok(Json(d.upload_notice().await?))
}

async fn monitoring_get(d: Desk) -> Answer {
    Ok(Json(d.monitoring_settings().await?))
}

async fn monitoring_put(d: Desk, Json(input): Json<Map<String, Value>>) -> Answer {
    Ok(Json(d.save_monitoring(&input).await?))
}

async fn check_look(d: Desk) -> Answer {
    Ok(Json(d.look_at_upload().await?.json()))
}

#[derive(Deserialize)]
struct Settle {
    allow: bool,
}

async fn check_settle(d: Desk, Json(input): Json<Settle>) -> Answer {
    Ok(Json(d.settle_upload(input.allow).await?.json()))
}

async fn check_verdict(d: Desk, Json(input): Json<VerdictInput>) -> Answer {
    Ok(Json(d.file_verdict(&input).await?.json()))
}
