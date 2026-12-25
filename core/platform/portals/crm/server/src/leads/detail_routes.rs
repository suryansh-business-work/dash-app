//! The lead page's routes under `/api/o/{org}/crm/…`: the page itself, its campaigns, the manual logs, the
//! communication log (transcripts, AI summaries), the email compose window and the call window. Every member of
//! the organization works leads; changing someone else's log needs an owner or admin.

use crate::leads::calls::{self, StartCall};
use crate::leads::campaigns::{CampaignQuery, of_lead};
use crate::leads::cold;
use crate::leads::comms::{self, Filter};
use crate::leads::conversations;
use crate::leads::detail::{self, SendEmail};
use crate::leads::notes::{self, Author, NoteInput};
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/leads/{id}/view", get(view))
        .route("/o/{org}/crm/leads/{id}/campaigns", get(campaigns))
        .route("/o/{org}/crm/leads/{id}/visits", get(visits))
        .route("/o/{org}/crm/leads/{id}/nearby", get(nearby))
        .route("/o/{org}/crm/leads/{id}/nearby/roads", post(roads))
        .route("/o/{org}/crm/leads/{id}/nearby/{other}", put(shortlist))
        .route("/o/{org}/crm/places/find", post(find_address))
        .route(
            "/o/{org}/crm/leads/{id}/notes",
            get(list_notes).post(add_note),
        )
        .route(
            "/o/{org}/crm/leads/{id}/notes/{note}",
            put(change_note).delete(remove_note),
        )
        .route("/o/{org}/crm/leads/{id}/compose", get(compose))
        .route("/o/{org}/crm/leads/{id}/compose/preview", post(preview))
        .route("/o/{org}/crm/leads/{id}/email", post(send_email))
        .route("/o/{org}/crm/email-senders", get(email_senders))
        .route(
            "/o/{org}/crm/leads/{id}/cold-emails",
            get(cold_emails).post(write_cold_emails),
        )
        .route(
            "/o/{org}/crm/leads/{id}/cold-emails/{draft}",
            put(save_cold_email).delete(remove_cold_email),
        )
        .route(
            "/o/{org}/crm/leads/{id}/cold-emails/{draft}/rewrite",
            post(rewrite_cold_email),
        )
        .route("/o/{org}/crm/comms", get(list_comms))
        .route("/o/{org}/crm/comms/{log}", get(get_comm))
        .route("/o/{org}/crm/comms/{log}/conversation", get(conversation))
        .route(
            "/crm-mail-files/{key}",
            get(crate::leads::conversations::open_file),
        )
        .route(
            "/crm-mail-files/{key}/{name}",
            get(crate::leads::conversations::open_named),
        )
        .route(
            "/o/{org}/crm/comms/{log}/transcript",
            post(transcript).put(save_transcript),
        )
        .route("/o/{org}/crm/comms/{log}/recording", put(set_recording))
        .route("/o/{org}/crm/comms/{log}/summary", post(summary))
        .route("/o/{org}/crm/calls", post(start_call))
        .route("/o/{org}/crm/calls/setup", get(call_setup))
        .route("/o/{org}/crm/calls/connections", get(call_connections))
        .route("/o/{org}/crm/calls/active", get(active_call))
        .route("/o/{org}/crm/calls/{log}", get(call_status))
        .route("/o/{org}/crm/calls/{log}/control", post(control_call))
}

async fn author(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Author> {
    let (user, access) = state.org(headers, org).await?;
    Ok(Author {
        manager: user.admin || matches!(access.role.as_str(), "owner" | "admin"),
        name: user.name,
        email: user.email,
    })
}

async fn conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(conversations::view(&state.records, &org, &log).await?))
}

async fn view(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(detail::view(&state.records, &org, &id).await?))
}

async fn campaigns(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<CampaignQuery>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(of_lead(&state.records, &org, &id, &q).await?))
}

async fn visits(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        crate::leads::visits::of_lead(&state.records, &org, &id).await?,
    ))
}

async fn nearby(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(ask): Query<crate::leads::nearby::Ask>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        crate::leads::nearby::around(&state.records, &org, &id, &ask).await?,
    ))
}

async fn roads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(ask): Json<crate::leads::nearby::Ask>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    let found = crate::leads::nearby::roads(&state.records, &org, &id, &ask, &who.email);
    Ok(Json(found.await?))
}

#[derive(Deserialize)]
struct Address {
    address: String,
}

async fn find_address(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Address>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    let found = crate::leads::nearby::find_address(&state.records, &org, &a.address, &who.email);
    Ok(Json(found.await?))
}

#[derive(Deserialize)]
struct Keep {
    shortlisted: bool,
}

async fn shortlist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, other)): Path<(String, String, String)>,
    Json(k): Json<Keep>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    let done = crate::leads::nearby::shortlist(
        &state.records,
        &org,
        &id,
        &other,
        k.shortlisted,
        &who.email,
    );
    Ok(Json(done.await?))
}

async fn cold_emails(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(cold::list(&state.records, &org, &id).await?))
}

async fn write_cold_emails(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(ask): Json<cold::Ask>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    let by = (who.email.as_str(), who.name.as_str());
    let written = cold::write(&state.records, &org, &id, &ask, by);
    Ok(Json(written.await?))
}

#[derive(Deserialize)]
struct Wording {
    subject: String,
    body: String,
}

async fn save_cold_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, draft)): Path<(String, String, String)>,
    Json(w): Json<Wording>,
) -> Res {
    author(&state, &headers, &org).await?;
    let saved = cold::save(&state.records, &org, &id, &draft, &w.subject, &w.body);
    Ok(Json(saved.await?))
}

#[derive(Deserialize)]
struct Wish {
    wish: String,
}

async fn rewrite_cold_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, draft)): Path<(String, String, String)>,
    Json(w): Json<Wish>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    let done = cold::rewrite(&state.records, &org, &id, &draft, &w.wish, &who.email);
    Ok(Json(done.await?))
}

async fn remove_cold_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, draft)): Path<(String, String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    cold::remove(&state.records, &org, &id, &draft).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn list_notes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(notes::list(&state.records, &org, &id, &who).await?))
}

async fn add_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<NoteInput>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        notes::create(&state.records, &org, &id, &input, &who).await?,
    ))
}

async fn change_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, note)): Path<(String, String, String)>,
    Json(input): Json<NoteInput>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        notes::update(&state.records, &org, &id, &note, &input, &who).await?,
    ))
}

async fn remove_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, note)): Path<(String, String, String)>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        notes::delete(&state.records, &org, &id, &note, &who).await?,
    ))
}

async fn compose(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(detail::compose_options(&state, &org, &id).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PreviewBody {
    template: String,
    values: BTreeMap<String, String>,
}

async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<PreviewBody>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        detail::render(&state, &org, &id, &b.template, &b.values).await?,
    ))
}

async fn email_senders(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(detail::senders(&state.records, &org, &who).await))
}

async fn send_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<SendEmail>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(detail::send_email(&state, &org, &id, &b, &who).await?))
}

async fn list_comms(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Filter>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(comms::list(&state.records, &org, &f).await?))
}

async fn get_comm(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(comms::get(&state.records, &org, &log).await?))
}

async fn transcript(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        comms::request_transcript(&state.records, &org, &log).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TranscriptBody {
    transcript: String,
    segments: Vec<comms::Segment>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RecordingBody {
    url: String,
}

async fn set_recording(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
    Json(b): Json<RecordingBody>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        comms::set_recording(&state.records, &org, &log, &b.url).await?,
    ))
}

async fn save_transcript(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
    Json(b): Json<TranscriptBody>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        comms::save_transcript(&state.records, &org, &log, &b.transcript, &b.segments).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SummaryBody {
    force: bool,
}

async fn summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
    body: Option<Json<SummaryBody>>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    let force = body.is_some_and(|b| b.force);
    Ok(Json(
        comms::summarize(&state.records, &org, &log, force, Some(&who.email)).await?,
    ))
}

async fn call_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(calls::setup(&state.records, &org, &who.email).await?))
}

async fn call_connections(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        calls::connections(&state.records, &org, &who.email).await,
    ))
}

async fn start_call(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<StartCall>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        calls::start(&state.records, &org, &b, &who.email).await?,
    ))
}

async fn active_call(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        json!({ "call": comms::active_call(&state.records, &org, &who.email).await? }),
    ))
}

async fn call_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(calls::status(&state.records, &org, &log).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ControlBody {
    action: String,
}

async fn control_call(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, log)): Path<(String, String)>,
    Json(b): Json<ControlBody>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        calls::control(&state.records, &org, &log, &b.action, &who.email).await?,
    ))
}
