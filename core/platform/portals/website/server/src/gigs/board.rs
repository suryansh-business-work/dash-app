//! The public side (under `/api/public/o/<org>`, no sign-in, CORS for any origin): the board with its filters, joining as
//! a freelancer, and what the private link of a profile opens. No answer here has a contact, but a freelancer's own to
//! themselves. The portal shows all of it at `/gigs/<org>`; an organization's own site may use the same routes.

use super::{open_board, people, posts, setup};
use crate::forms::{Guard, thanks};
use crate::public::{FORM_LIMIT, VIEW_LIMIT, limit};
use crate::rules::text;
use crate::settings;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// One tap after the other is fine, a script is not.
const TAP_LIMIT: Limit = Limit::per_minute(30, 1200);
const PAGE: usize = 20;
const CHECK_EMAIL: &str =
    "Check your email. We sent you a private link: open it and save your profile to finish.";

type Answer = ApiResult<Json<Value>>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/public/o/{org}/gigs", get(board))
        .route("/public/o/{org}/gigs/{id}", get(one))
        .route("/public/o/{org}/gigs/{id}/interest", post(interest))
        .route("/public/o/{org}/freelancers", post(join))
        .route("/public/o/{org}/freelancers/link", post(link))
        .route("/public/o/{org}/freelancers/me", post(me))
        .route("/public/o/{org}/freelancers/me/save", post(save))
        .route("/public/o/{org}/freelancers/me/withdraw", post(withdraw))
}

/// The portal's own page with the board.
pub fn page_url(org: &str) -> String {
    format!("{}/gigs/{org}", portal_url("website"))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Filters {
    /// Words of the title, the text or the roles.
    q: String,
    category: String,
    role: String,
    city: String,
    page: Option<usize>,
}

impl Filters {
    fn fits(&self, g: &RecordView) -> bool {
        let of = |key: &str| text(&g.values, key).unwrap_or_default().to_lowercase();
        let roles: Vec<String> = g.values["roles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str().map(str::to_lowercase))
            .collect();
        let low = |s: &str| s.trim().to_lowercase();
        let (q, role, city) = (low(&self.q), low(&self.role), low(&self.city));
        let said = format!("{} {} {}", of("title"), of("description"), roles.join(" "));
        (self.category.is_empty() || of("category") == self.category.to_lowercase())
            && (role.is_empty() || roles.contains(&role))
            && (city.is_empty() || of("city") == city)
            && q.split_whitespace().all(|word| said.contains(word))
    }
}

async fn board(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Filters>,
) -> Answer {
    limit(&state, &headers, "website-gigs", &org, VIEW_LIMIT)?;
    let records = &state.records;
    let s = open_board(records, &org).await?;
    let all = posts::open(records, &org).await?;
    let mut cities: Vec<String> = Vec::new();
    for city in all.iter().filter_map(|g| text(&g.values, "city")) {
        if !cities
            .iter()
            .any(|c| c.to_lowercase() == city.to_lowercase())
        {
            cities.push(city);
        }
    }
    cities.sort_by_key(|c| c.to_lowercase());
    let fits: Vec<&RecordView> = all.iter().filter(|g| f.fits(g)).collect();
    let page = f.page.unwrap_or(1).clamp(1, 1000);
    let items: Vec<Value> = fits
        .iter()
        .skip((page - 1) * PAGE)
        .take(PAGE)
        .map(|g| posts::public(g, &s))
        .collect();
    let form = settings::load(records, &org).await?;
    Ok(Json(json!({
        "org": crate::mail::org_name(records, &org).await?, "intro": s.intro, "consent": s.consent_text(), "currency": records.currency(&org),
        "categories": s.offered(), "cities": cities, "items": items, "total": fits.len(), "page": page, "pageSize": PAGE,
        "asksQuestion": form.ask_question,
    })))
}

async fn one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    limit(&state, &headers, "website-gigs", &org, VIEW_LIMIT)?;
    let records = &state.records;
    let s = open_board(records, &org).await?;
    let open = posts::open(records, &org).await?;
    let g = open.iter().find(|g| g.id == id);
    let gone = || portal_engine::error::ApiError::not_found("This gig is closed.");
    Ok(Json(posts::public(g.ok_or_else(gone)?, &s)))
}

#[derive(Deserialize)]
struct Joining {
    #[serde(flatten)]
    guard: Guard,
    #[serde(flatten)]
    values: Map<String, Value>,
}

/// A new profile. It tells a robot and someone who is here already the same.
async fn join(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Joining>,
) -> ApiResult<Response> {
    limit(&state, &headers, "website-freelancer", &org, FORM_LIMIT)?;
    let records = &state.records;
    let s = open_board(records, &org).await?;
    if b.guard.trapped() {
        return Ok(thanks(CHECK_EMAIL));
    }
    let form = settings::load(records, &org).await?;
    b.guard.check(records, &org, &form).await?;
    people::join(records, &org, &s, &b.values).await?;
    let done = json!({ "ok": true, "message": CHECK_EMAIL });
    Ok((StatusCode::CREATED, Json(done)).into_response())
}

#[derive(Deserialize)]
struct LinkBody {
    email: String,
}

async fn link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<LinkBody>,
) -> Answer {
    limit(&state, &headers, "website-freelancer", &org, FORM_LIMIT)?;
    open_board(&state.records, &org).await?;
    people::send_link(&state.records, &org, &b.email).await?;
    let message = "If there is a profile with this email, its link is on the way.";
    Ok(Json(json!({ "ok": true, "message": message })))
}

#[derive(Deserialize)]
struct Mine {
    token: String,
    #[serde(default)]
    profile: Map<String, Value>,
    #[serde(default)]
    message: String,
    /// False takes an interest back.
    #[serde(default = "yes")]
    interested: bool,
}

const fn yes() -> bool {
    true
}

/// The holder of a private link, for every route below. It works while the board is closed too: a profile can always be
/// seen and taken down.
async fn holder(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    token: &str,
) -> ApiResult<people::Person> {
    limit(state, headers, "website-freelancer-me", org, TAP_LIMIT)?;
    crate::public::open_org(&state.records, org).await?;
    people::holder(&state.records, org, token).await
}

async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Mine>,
) -> Answer {
    let p = holder(&state, &headers, &org, &b.token).await?;
    Ok(Json(people::mine(&state.records, &p).await?))
}

async fn save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Mine>,
) -> Answer {
    let p = holder(&state, &headers, &org, &b.token).await?;
    let s = setup::load(&state.records, &org).await?;
    let saved = people::save_mine(&state.records, &s, &p, &b.profile);
    Ok(Json(saved.await?))
}

async fn withdraw(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Mine>,
) -> Answer {
    let p = holder(&state, &headers, &org, &b.token).await?;
    people::forget(&state.records, &org, &p.id).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn interest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Mine>,
) -> Answer {
    let p = holder(&state, &headers, &org, &b.token).await?;
    let s = open_board(&state.records, &org).await?;
    people::show_interest(&state.records, &s, &p, &id, &b.message, b.interested).await?;
    Ok(Json(people::mine(&state.records, &p).await?))
}
