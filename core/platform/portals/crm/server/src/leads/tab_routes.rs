//! Routes of the lead page's further tabs and the reminders calendar, under `/api/o/{org}/crm/…`: reminders (the
//! calendar, a lead's list, add, edit, done, delete), Logos & Images (the list and adding by link; uploads go through
//! the engine's media routes), Ask AI, social chats, form responses, surveys (and their settings) and website pages.
//! Every member of the organization works leads; survey settings need an owner or admin.

use crate::leads::media::{self, AddMedia, UpdateMedia};
use crate::leads::reminders::{self, Filter, ReminderInput};
use crate::leads::surveys::{self, SurveyInput};
use crate::leads::{ai, site_emails, social, website};
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Map, Value};

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/calendar", get(calendar))
        .route(
            "/o/{org}/crm/reminders",
            get(list_reminders).post(add_reminder),
        )
        .route(
            "/o/{org}/crm/reminders/{id}",
            put(change_reminder).delete(remove_reminder),
        )
        .route("/o/{org}/crm/reminders/{id}/toggle", post(toggle_reminder))
        .route(
            "/o/{org}/crm/leads/{id}/media",
            get(list_media).post(add_media),
        )
        .route(
            "/o/{org}/crm/leads/{id}/media/{item}",
            put(change_media).delete(remove_media),
        )
        .route(
            "/o/{org}/crm/leads/{id}/ai",
            get(ai_thread).post(ask_ai).delete(clear_ai),
        )
        .route("/o/{org}/crm/leads/{id}/ai/context", get(ai_context))
        .route(
            "/o/{org}/crm/leads/{id}/ai/{message}/actions/{action}",
            post(ai_action),
        )
        .route("/o/{org}/crm/leads/{id}/social", get(social_threads))
        .route("/o/{org}/crm/leads/{id}/social/score", post(social_score))
        .route(
            "/o/{org}/crm/leads/{id}/social/{thread}",
            get(social_thread),
        )
        .route(
            "/o/{org}/crm/leads/{id}/form-responses",
            get(form_responses),
        )
        .route(
            "/o/{org}/crm/leads/{id}/surveys",
            get(lead_surveys).post(save_response),
        )
        .route("/o/{org}/crm/leads/{id}/surveys/link", post(create_link))
        .route(
            "/o/{org}/crm/survey-entries/{entry}",
            axum::routing::delete(delete_entry),
        )
        .route(
            "/o/{org}/crm/survey-entries/{entry}/revoke",
            post(revoke_link),
        )
        .route("/o/{org}/crm/surveys", get(list_surveys).post(add_survey))
        .route(
            "/o/{org}/crm/surveys/{survey}",
            put(change_survey).delete(remove_survey),
        )
        .route(
            "/o/{org}/crm/leads/{id}/website-pages",
            get(list_pages).post(scrape),
        )
        .route(
            "/o/{org}/crm/website-pages/{page}",
            axum::routing::delete(delete_page),
        )
        .route("/o/{org}/crm/website-pages/{page}/fetch", post(fetch_page))
        .route(
            "/o/{org}/crm/{module}/{id}/website-emails",
            get(find_emails).put(keep_emails),
        )
}

/// The signed-in member's email.
pub(super) async fn member(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = state.org(headers, org).await?;
    Ok(user.email)
}

pub(super) async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, access) = state.org(headers, org).await?;
    if !(user.admin || matches!(access.role.as_str(), "owner" | "admin")) {
        return Err(ApiError::forbidden(
            "Only an owner or admin can change lead surveys.",
        ));
    }
    Ok(user.email)
}

async fn calendar(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Filter>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(reminders::calendar(&state.records, &org, &f).await?))
}

async fn list_reminders(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Filter>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(reminders::list(&state.records, &org, &f).await?))
}

async fn add_reminder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ReminderInput>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        reminders::create(&state.records, &org, &b, &by).await?,
    ))
}

async fn change_reminder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ReminderInput>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        reminders::update(&state.records, &org, &id, &b, &by).await?,
    ))
}

async fn toggle_reminder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        reminders::toggle(&state.records, &org, &id, &by).await?,
    ))
}

async fn remove_reminder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        reminders::delete(&state.records, &org, &id, &by).await?,
    ))
}

async fn list_media(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(media::list(&state.records, &org, &id).await?))
}

async fn add_media(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(mut b): Json<AddMedia>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    b.lead = id;
    Ok(Json(media::add(&state.records, &org, &b, &by).await?))
}

async fn change_media(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, item)): Path<(String, String, String)>,
    Json(mut b): Json<UpdateMedia>,
) -> Res {
    member(&state, &headers, &org).await?;
    b.lead = id;
    b.id = item;
    Ok(Json(media::update(&state.records, &org, &b).await?))
}

async fn remove_media(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, item)): Path<(String, String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(media::remove(&state.records, &org, &id, &item).await?))
}

async fn ai_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(ai::thread(&state.records, &org, &id, &by).await?))
}

async fn ai_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    let (_, stats) = ai::context(&state.records, &org, &id).await?;
    Ok(Json(stats))
}

#[derive(Deserialize)]
struct AskBody {
    #[serde(default)]
    message: String,
}

async fn ask_ai(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<AskBody>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        ai::ask(&state.records, &org, &id, &by, &b.message).await?,
    ))
}

async fn clear_ai(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(ai::clear(&state.records, &org, &id, &by).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionBody {
    status: String,
    #[serde(default)]
    result_message: Option<String>,
}

async fn ai_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, message, action)): Path<(String, String, String, String)>,
    Json(b): Json<ActionBody>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        ai::set_action(
            &state.records,
            &org,
            &id,
            &by,
            &message,
            &action,
            &b.status,
            b.result_message.as_deref(),
        )
        .await?,
    ))
}

async fn social_threads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(social::threads(&state.records, &org, &id).await?))
}

#[derive(Deserialize, Default)]
struct ScoreBody {
    /// Read every chat again, not only the new ones.
    #[serde(default)]
    force: bool,
}

/// "Score chats": the AI reads the lead's chats with a newer message than their score.
async fn social_score(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    body: Option<Json<ScoreBody>>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    let force = body.is_some_and(|b| b.force);
    Ok(Json(
        social::score_threads(&state.records, &org, &id, force, &by).await?,
    ))
}

async fn social_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, thread)): Path<(String, String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        social::thread(&state.records, &org, &id, &thread).await?,
    ))
}

async fn form_responses(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        social::form_responses(&state.records, &org, &id).await?,
    ))
}

async fn lead_surveys(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        surveys::lead_surveys(&state.records, &org, &id).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResponseBody {
    survey: String,
    #[serde(default)]
    entry: Option<String>,
    #[serde(default)]
    answers: Map<String, Value>,
}

async fn save_response(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ResponseBody>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        surveys::save_response(
            &state.records,
            &org,
            &id,
            &b.survey,
            b.entry.as_deref(),
            &b.answers,
            &by,
        )
        .await?,
    ))
}

#[derive(Deserialize)]
struct LinkBody {
    survey: String,
}

async fn create_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<LinkBody>,
) -> Res {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(
        surveys::create_link(&state.records, &org, &id, &b.survey, &by).await?,
    ))
}

async fn revoke_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, entry)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        surveys::revoke_link(&state.records, &org, &entry).await?,
    ))
}

async fn delete_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, entry)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        surveys::delete_entry(&state.records, &org, &entry).await?,
    ))
}

async fn list_surveys(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(surveys::list_surveys(&state.records, &org).await?))
}

async fn add_survey(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SurveyInput>,
) -> Res {
    let by = manager(&state, &headers, &org).await?;
    Ok(Json(
        surveys::save_survey(&state.records, &org, None, &b, &by).await?,
    ))
}

async fn change_survey(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, survey)): Path<(String, String)>,
    Json(b): Json<SurveyInput>,
) -> Res {
    let by = manager(&state, &headers, &org).await?;
    Ok(Json(
        surveys::save_survey(&state.records, &org, Some(&survey), &b, &by).await?,
    ))
}

async fn remove_survey(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, survey)): Path<(String, String)>,
) -> Res {
    manager(&state, &headers, &org).await?;
    Ok(Json(
        surveys::delete_survey(&state.records, &org, &survey).await?,
    ))
}

async fn list_pages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(website::list(&state.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct ScrapeBody {
    #[serde(default)]
    limit: Option<i64>,
}

async fn scrape(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ScrapeBody>,
) -> Res {
    member(&state, &headers, &org).await?;
    let limit = b.limit.unwrap_or(i64::from(website::LIMIT_INITIAL));
    Ok(Json(
        website::scrape(&state.records, &org, &id, limit).await?,
    ))
}

#[derive(Deserialize)]
struct Picked {
    emails: Vec<String>,
}

/// Leads and companies have a website; nothing else does.
fn with_website(module: &str) -> ApiResult<()> {
    if matches!(module, "leads" | "companies") {
        return Ok(());
    }
    Err(ApiError::not_found("Not found."))
}

async fn find_emails(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    with_website(&module)?;
    Ok(Json(
        site_emails::find(&state.records, &org, &module, &id).await?,
    ))
}

async fn keep_emails(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Json(b): Json<Picked>,
) -> Res {
    let who = member(&state, &headers, &org).await?;
    with_website(&module)?;
    Ok(Json(
        site_emails::keep(&state.records, &org, &module, &id, &b.emails, &who).await?,
    ))
}

async fn fetch_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, page)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        website::fetch_content(&state.records, &org, &page).await?,
    ))
}

async fn delete_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, page)): Path<(String, String)>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(website::delete(&state.records, &org, &page).await?))
}
