//! The routes over the logs, the composer, the dashboards, the sending rules, the notices and the ready-made
//! templates. Every one needs access to the organization in this portal; deleting logs and changing the sending rules
//! or which notices go out needs an owner or admin.

use crate::routes::{Params, TestBody, int, today, vars_of, viewer};
use crate::{campaigns, catalogue, compose, library, logs, notices, otp, outbox, slack, traffic};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::Actor;
use serde::Deserialize;
use serde_json::{Value, json};

pub type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/logs/{module}", get(list))
        .route("/o/{org}/logs/{module}/delete", post(delete))
        .route("/o/{org}/messages/retry", post(retry))
        .route("/o/{org}/messages/cancel", post(cancel))
        .route("/o/{org}/messages/{id}/delivery", get(delivery))
        .route(
            "/o/{org}/campaigns",
            get(campaign_list).post(campaign_create),
        )
        .route(
            "/o/{org}/campaigns/{id}",
            get(campaign).put(campaign_save).delete(campaign_delete),
        )
        .route("/o/{org}/campaigns/{id}/check", get(campaign_check))
        .route("/o/{org}/campaigns/{id}/test", post(campaign_test))
        .route("/o/{org}/campaigns/{id}/do/{action}", post(campaign_do))
        .route("/o/{org}/compose", get(compose_options))
        .route("/o/{org}/compose/check", post(compose_check))
        .route("/o/{org}/compose/send", post(compose_send))
        .route("/o/{org}/whatsapp/catalogue", get(provider_templates))
        .route("/o/{org}/otp/send", post(code_send))
        .route("/o/{org}/otp/rules", get(code_rules).put(save_code_rules))
        .route("/o/{org}/slack/workspace", get(slack_look).post(slack_sync))
        .route("/o/{org}/slack/channels", post(slack_create))
        .route("/o/{org}/slack/channels/{id}/history", get(slack_history))
        .route("/o/{org}/slack/channels/{id}/do/{action}", post(slack_do))
        .route(
            "/o/{org}/slack/channels/{id}/messages/{ts}",
            put(slack_edit).delete(slack_take_back),
        )
        .route("/o/{org}/notices", get(notice_list))
        .route("/o/{org}/notices/{kind}", put(notice_save))
        .route("/o/{org}/notices/{kind}/preview", get(notice_preview))
        .route("/o/{org}/traffic", get(dashboard))
        .route("/o/{org}/sending-rules", get(sending))
        .route("/o/{org}/sending-rules/{channel}", put(save_sending))
        .route("/o/{org}/library", get(library_list).post(library_install))
        .route(
            "/o/{org}/library/templates/{id}/reset",
            post(template_reset),
        )
        .route(
            "/o/{org}/library/fragments/{id}/reset",
            post(fragment_reset),
        )
        .route("/o/{org}/library/fragments/{id}/connect", post(connect))
        .route("/o/{org}/library/draft", post(draft))
        .route(
            "/o/{org}/library/templates/{id}/test-message",
            post(test_message),
        )
}

/// The signed-in owner, admin or platform admin.
pub async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Actor> {
    let (user, access) = state.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(
            "Only an owner or admin of the organization can do this.",
        ));
    }
    Ok(Actor::person(&user.email))
}

async fn person(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Actor> {
    Ok(Actor::person(&viewer(state, headers, org).await?))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Query(q): Params,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    let query = logs::LogQuery::from_params(&q)?;
    Ok(Json(
        logs::list(&state.records, &org, &module, &query).await?,
    ))
}

async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(b): Json<logs::DeleteInput>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        logs::delete(&state.records, &org, &module, &b, &actor).await?,
    ))
}

#[derive(Deserialize)]
struct RetryBody {
    ids: Vec<String>,
}

async fn retry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<RetryBody>,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    Ok(Json(
        logs::retry(&state.records, &org, &b.ids, &actor).await?,
    ))
}

async fn cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<RetryBody>,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    Ok(Json(
        logs::cancel(&state.records, &org, &b.ids, &actor).await?,
    ))
}

async fn compose_options(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(compose::options(&state.records, &org).await?))
}

async fn compose_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<compose::Compose>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(compose::check(&state.records, &org, &b).await?))
}

async fn compose_send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<compose::Compose>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = person(&state, &headers, &org).await?;
    let done = compose::send(&state.records, &org, &b, &actor).await?;
    Ok((StatusCode::CREATED, Json(done)))
}

async fn campaign_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(campaigns::list(&state.records, &org).await?))
}

async fn campaign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(campaigns::detail(&state.records, &org, &id).await?))
}

async fn campaign_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<campaigns::Draft>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = person(&state, &headers, &org).await?;
    let made = campaigns::save(&state.records, &org, None, &b, &actor).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

#[derive(Deserialize)]
struct CampaignBody {
    version: i64,
    campaign: campaigns::Draft,
}

async fn campaign_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<CampaignBody>,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    let at = Some((id.as_str(), Some(b.version)));
    Ok(Json(
        campaigns::save(&state.records, &org, at, &b.campaign, &actor).await?,
    ))
}

async fn campaign_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Params,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    let version = int(&q, "version");
    Ok(Json(
        campaigns::delete(&state.records, &org, &id, version, &actor).await?,
    ))
}

async fn campaign_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(campaigns::check(&state.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct CampaignTest {
    to: String,
}

async fn campaign_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<CampaignTest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = person(&state, &headers, &org).await?;
    let done = campaigns::test(&state.records, &org, &id, &b.to, &actor).await?;
    Ok((StatusCode::CREATED, Json(done)))
}

/// start, pause, resume, cancel, retry or copy.
async fn campaign_do(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> Answer {
    let (user, access) = state.org(&headers, &org).await?;
    let boss = !limited(&user, &access);
    let actor = Actor::person(&user.email);
    Ok(Json(
        campaigns::act(&state.records, &org, &id, &action, boss, &actor).await?,
    ))
}

async fn provider_templates(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    let text = |k: &str| q.get(k).cloned().unwrap_or_default();
    let query = catalogue::CatalogueQuery {
        status: text("status"),
        search: text("q"),
    };
    Ok(Json(catalogue::list(&state.records, &org, &query).await?))
}

async fn notice_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(notices::list(&state.records, &org).await?))
}

async fn notice_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(notices::preview(&state.records, &org, &kind).await?))
}

#[derive(Deserialize)]
struct NoticeBody {
    version: i64,
    enabled: bool,
}

async fn notice_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
    Json(b): Json<NoticeBody>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    let version = Some(b.version);
    let saved = notices::save(&state.records, &org, &kind, b.enabled, version, &actor);
    Ok(Json(saved.await?))
}

async fn delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(logs::delivery(&state.records, &org, &id).await?))
}

async fn dashboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    let text = |k: &str| q.get(k).map_or("", String::as_str);
    let range = traffic::Range::parse(text("from"), text("to"), &today(&q))?;
    Ok(Json(
        traffic::dashboard(&state.records, &org, text("channel"), &range).await?,
    ))
}

async fn sending(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(
        json!({ "items": outbox::overview(&state.records, &org).await? }),
    ))
}

#[derive(Deserialize)]
struct SendingBody {
    version: i64,
    rules: outbox::RuleChange,
}

async fn save_sending(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, channel)): Path<(String, String)>,
    Json(b): Json<SendingBody>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        outbox::save(
            &state.records,
            &org,
            &channel,
            &b.rules,
            Some(b.version),
            &actor,
        )
        .await?,
    ))
}

async fn code_send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(ask): Json<otp::Ask>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = person(&state, &headers, &org).await?;
    let made = otp::send(&state.records, &org, &ask, &actor).await?;
    Ok((StatusCode::CREATED, Json(json!({ "record": made }))))
}

async fn code_rules(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(otp::rules_of(&state.records, &org).await?))
}

#[derive(Deserialize)]
struct CodeRulesBody {
    version: i64,
    rules: otp::RuleChange,
}

async fn save_code_rules(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<CodeRulesBody>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    let r = &state.records;
    Ok(Json(
        otp::save_rules(r, &org, &b.rules, Some(b.version), &actor).await?,
    ))
}

/// The signed-in person, and whether they manage the organization.
async fn who(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<slack::Who> {
    let (user, access) = state.org(headers, org).await?;
    Ok(slack::Who {
        actor: Actor::person(&user.email),
        manages: !limited(&user, &access),
    })
}

async fn slack_look(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(slack::workspace(&state.records, &org).await?))
}

async fn slack_sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    Ok(Json(slack::sync(&state.records, &org, &actor).await?))
}

async fn slack_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<slack::Change>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = manager(&state, &headers, &org).await?;
    let made = slack::create(&state.records, &org, &b, &actor).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn slack_do(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
    Json(b): Json<slack::Change>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(
        slack::act(&state.records, &org, &id, &action, &b, &actor).await?,
    ))
}

async fn slack_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Params,
) -> Answer {
    let who = who(&state, &headers, &org).await?;
    let s = |k: &str| q.get(k).map_or("", String::as_str);
    Ok(Json(
        slack::history(&state.records, &org, &id, s("before"), s("thread"), &who).await?,
    ))
}

#[derive(Deserialize)]
struct SlackText {
    text: String,
}

async fn slack_edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, ts)): Path<(String, String, String)>,
    Json(b): Json<SlackText>,
) -> Answer {
    let who = who(&state, &headers, &org).await?;
    Ok(Json(
        slack::change(&state.records, &org, &id, &ts, Some(&b.text), &who).await?,
    ))
}

async fn slack_take_back(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, ts)): Path<(String, String, String)>,
) -> Answer {
    let who = who(&state, &headers, &org).await?;
    Ok(Json(
        slack::change(&state.records, &org, &id, &ts, None, &who).await?,
    ))
}

async fn library_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    viewer(&state, &headers, &org).await?;
    Ok(Json(library::list(&state.records, &org).await?))
}

#[derive(Deserialize)]
struct InstallBody {
    #[serde(default)]
    names: Vec<String>,
}

async fn library_install(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<InstallBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = person(&state, &headers, &org).await?;
    let done = library::install(&state.records, &org, &b.names, &actor).await?;
    Ok((StatusCode::CREATED, Json(done)))
}

async fn template_reset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    let r = library::reset_template(&state.records, &org, &id, &actor).await?;
    Ok(Json(json!(r)))
}

async fn fragment_reset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    let r = library::reset_fragment(&state.records, &org, &id, &actor).await?;
    Ok(Json(json!(r)))
}

async fn connect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<library::ConnectInput>,
) -> Answer {
    let actor = person(&state, &headers, &org).await?;
    Ok(Json(
        library::connect(&state.records, &org, &id, &b, &actor).await?,
    ))
}

async fn draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<library::DraftInput>,
) -> Answer {
    let by = viewer(&state, &headers, &org).await?;
    Ok(Json(library::draft(&state.records, &org, &b, &by).await?))
}

async fn test_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<TestBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = person(&state, &headers, &org).await?;
    let vars = vars_of(&b.vars)?;
    let made = library::test_message(&state.records, &org, &id, &b.to, &vars, &actor).await?;
    Ok((StatusCode::CREATED, Json(json!({ "record": made }))))
}
