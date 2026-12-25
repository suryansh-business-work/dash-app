//! The public help pages' API (under /api/public/o/<org>/support, no sign-in): shown FAQs and published articles, and
//! the three things a visitor can send: a question, a problem report and a callback request. The hosted page is
//! `/help/<org>`; an organization's own site may call the same routes from the browser.
//!
//! An owner opens it in Settings; until then every route answers 404. Nothing here reads the session cookie. Forms
//! are limited to 5 a minute per address and 300 per organization, reads to 60 and 6000; past that they answer 429.
//! A form whose hidden `website` box is filled comes from a bot: it is thanked and forgotten.

use crate::hours;
use crate::routes::{self, CallbackInput, ProblemInput, QuestionInput, field_error, settings};
use crate::rules::{Settings, text};
use crate::sums;
use crate::uploads::{self, Purpose};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{ListQuery, RecordView, Records, module_of};
use portal_engine::tenancy::ORGS;
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};

pub const FORMS: Limit = Limit::per_minute(5, 300);
const READS: Limit = Limit::per_minute(60, 6000);
/// Who a visitor's form is written by when it has no email.
pub const VISITOR: &str = "visitor@support";
/// What customers read in place of a colleague without a name.
pub const TEAM: &str = "Support";
/// FAQs or articles one answer holds.
const MOST: i64 = 200;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/o/{org}/support", get(info))
        .route("/public/o/{org}/support/faqs", get(faqs))
        .route("/public/o/{org}/support/articles", get(articles))
        .route("/public/o/{org}/support/articles/{id}", get(article))
        .route("/public/o/{org}/support/sum", get(sum))
        .route("/public/o/{org}/support/questions", post(question))
        .route("/public/o/{org}/support/problems", post(problem))
        .route("/public/o/{org}/support/callbacks", post(callback))
}

/// The organization's name and Support settings, when it exists, is not suspended and has opened its help page.
async fn open(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    scope: &str,
    limit: Limit,
) -> ApiResult<(String, Settings)> {
    state
        .limiter
        .check(scope, client_ip(headers).as_deref(), org, limit)?;
    let closed = || ApiError::not_found("This help page is not open.");
    let name = running(&state.records, org).await?.ok_or_else(closed)?;
    let s = settings(&state.records, org).await?;
    if !s.public_help {
        return Err(closed());
    }
    Ok((name, s))
}

/// The name of an organization that is in use; None when it is gone or suspended.
pub async fn running(records: &Records, org: &str) -> ApiResult<Option<String>> {
    Ok(records
        .db
        .collection::<Document>(ORGS)
        .find_one(doc! { "_id": org, "status": { "$nin": ["suspended", "deleted", "disabled"] } })
        .await?
        .map(|o| o.get_str("name").unwrap_or(org).to_owned()))
}

/// The settings, when the help page is open.
pub async fn allowed(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    scope: &str,
    limit: Limit,
) -> ApiResult<Settings> {
    Ok(open(state, headers, org, scope, limit).await?.1)
}

/// The settings, when the open help page also offers `extra` (chat, tickets or sos).
pub async fn offered(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    extra: &str,
    scope: &str,
    limit: Limit,
) -> ApiResult<Settings> {
    let s = allowed(state, headers, org, scope, limit).await?;
    if s.offers(extra) {
        Ok(s)
    } else {
        Err(ApiError::not_found("This is not offered here."))
    }
}

/// How a customer sees a colleague: by name, never by address.
pub async fn public_name(records: &Records, email: &str) -> ApiResult<String> {
    if !is_email(email) {
        return Ok(TEAM.into());
    }
    let name = records.staff().name_of(email).await?;
    Ok(if name.contains('@') {
        TEAM.into()
    } else {
        name
    })
}

async fn info(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (name, s) = open(&state, &headers, &org, "help", READS).await?;
    let away = hours::away(&state.records, &s).await?;
    let p = &s.problem;
    let categories: Vec<Value> = p
        .categories
        .iter()
        .filter(|c| c.active)
        .map(|c| json!({ "value": c.key, "label": c.label }))
        .collect();
    Ok(Json(json!({
        "org": name, "extras": s.help_extras, "chatWelcome": s.chat_welcome, "chatAway": away, "files": uploads::told(&s), "sum": s.offers("sum"),
        "problem": { "categories": categories, "question": p.question, "hint": p.hint, "minLength": p.min_length },
    })))
}

type Q = Query<HashMap<String, String>>;

/// Live records of `module` that match the search box and `extra`, in the module's own order.
pub async fn found(
    records: &Records,
    org: &str,
    module: &str,
    q: &str,
    extra: Document,
) -> ApiResult<Vec<RecordView>> {
    let def = records.def_for(org);
    let module = module_of(&def, module)?;
    let search = ListQuery {
        q: Some(q.to_owned()),
        ..ListQuery::default()
    };
    let filter = doc! { "$and": [Records::list_filter(module, org, &search)?, extra] };
    let dir = if module.default_sort.dir == portal_engine::def::Dir::Asc {
        1
    } else {
        -1
    };
    let path = match module.default_sort.field.as_str() {
        own @ ("createdAt" | "updatedAt") => own.to_owned(),
        key => format!("values.{key}"),
    };
    let mut cursor = records
        .coll(&module.id)
        .find(filter)
        .sort(doc! { path: dir, "_id": 1 })
        .limit(MOST)
        .await?;
    let mut rows = Vec::new();
    while cursor.advance().await? {
        rows.push(RecordView::from_doc(&cursor.deserialize_current()?));
    }
    Ok(rows)
}

/// The names of the choices of `module`.`field` in this organization, by value, in their order.
pub fn labels(records: &Records, org: &str, module: &str, field: &str) -> Vec<(String, String)> {
    records
        .def_for(org)
        .module(module)
        .and_then(|m| m.field(field))
        .map(|f| {
            f.options
                .iter()
                .map(|o| (o.value.clone(), o.label.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// The choices that `rows` use, with their names.
fn used(choices: &[(String, String)], rows: &[RecordView], field: &str) -> Vec<Value> {
    let seen: BTreeSet<String> = rows.iter().filter_map(|r| text(&r.values, field)).collect();
    choices
        .iter()
        .filter(|(value, _)| seen.contains(value))
        .map(|(value, label)| json!({ "value": value, "label": label }))
        .collect()
}

fn asked<'a>(q: &'a Q, key: &str) -> &'a str {
    q.get(key).map_or("", |s| s.trim())
}

async fn faqs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    q: Q,
) -> ApiResult<Json<Value>> {
    open(&state, &headers, &org, "help", READS).await?;
    let records = &state.records;
    let shown = found(
        records,
        &org,
        "faqs",
        asked(&q, "q"),
        doc! { "values.active": { "$ne": false } },
    )
    .await?;
    let audiences = used(
        &labels(records, &org, "faqs", "audience"),
        &shown,
        "audience",
    );
    let categories = labels(records, &org, "faqs", "category");
    let (audience, category) = (asked(&q, "audience"), asked(&q, "category"));
    // An FAQ without an audience is for everyone, so it is in every list.
    let for_them: Vec<RecordView> = shown
        .into_iter()
        .filter(|r| {
            audience.is_empty() || text(&r.values, "audience").is_none_or(|a| a == audience)
        })
        .collect();
    let items: Vec<Value> = for_them
        .iter()
        .filter(|r| category.is_empty() || text(&r.values, "category").as_deref() == Some(category))
        .map(|r| {
            let v = &r.values;
            json!({ "id": r.id, "question": text(v, "question"), "answer": text(v, "answer"),
                    "category": text(v, "category"), "topic": text(v, "topic") })
        })
        .collect();
    Ok(Json(json!({
        "items": items, "categories": used(&categories, &for_them, "category"), "audiences": audiences,
    })))
}

async fn articles(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    q: Q,
) -> ApiResult<Json<Value>> {
    open(&state, &headers, &org, "help", READS).await?;
    let rows = found(
        &state.records,
        &org,
        "articles",
        asked(&q, "q"),
        doc! { "values.status": "published" },
    )
    .await?;
    let names: HashMap<String, String> = labels(&state.records, &org, "articles", "category")
        .into_iter()
        .collect();
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            let category = text(&r.values, "category").unwrap_or_default();
            json!({ "id": r.id, "title": text(&r.values, "title"), "category": names.get(&category), "updatedAt": r.updated_at })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn article(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    open(&state, &headers, &org, "help", READS).await?;
    let r = state
        .records
        .get(&org, "articles", &id)
        .await?
        .filter(|r| {
            r.deleted_at.is_none() && text(&r.values, "status").as_deref() == Some("published")
        })
        .ok_or_else(|| ApiError::not_found("This article is not here any more."))?;
    Ok(Json(json!({
        "id": r.id, "title": text(&r.values, "title"), "body": text(&r.values, "body"), "updatedAt": r.updated_at,
    })))
}

/// A form with the hidden box a person never sees.
#[derive(Deserialize)]
pub struct Form<T> {
    #[serde(default)]
    pub website: String,
    /// The keys of the files that go with it (`uploads.rs`).
    #[serde(default)]
    pub files: Vec<String>,
    /// The sum that was shown and its answer, when Settings ask one (`sums.rs`).
    #[serde(default)]
    pub sum: String,
    #[serde(default, rename = "sumAnswer")]
    pub sum_answer: String,
    #[serde(flatten)]
    pub input: T,
}

/// A sum for a form of the help page.
async fn sum(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    open(&state, &headers, &org, "help", READS).await?;
    Ok(Json(sums::new(&state.records, &org).await?))
}

/// The sender's own address writes the record, so its history says who sent it.
pub fn sender(email: &str) -> ApiResult<String> {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return Ok(VISITOR.into());
    }
    if is_email(&email) {
        Ok(email)
    } else {
        Err(field_error("email", "Enter a valid email"))
    }
}

pub fn thanks(message: &str, reference: Option<String>) -> (StatusCode, Json<Value>) {
    let mut out = Map::new();
    out.insert("message".into(), json!(message));
    if let Some(r) = reference {
        out.insert("reference".into(), json!(r));
    }
    (StatusCode::CREATED, Json(Value::Object(out)))
}

async fn question(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<Form<QuestionInput>>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let s = allowed(&state, &headers, &org, "help-form", FORMS).await?;
    if form.website.trim().is_empty() {
        let by = sender(&form.input.email)?;
        sums::check(&state.records, &org, &s, &form.sum, &form.sum_answer).await?;
        routes::ask_question(&state.records, &org, &form.input, &by).await?;
    }
    Ok(thanks(routes::THANKS, None))
}

async fn problem(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<Form<ProblemInput>>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let s = allowed(&state, &headers, &org, "help-form", FORMS).await?;
    const DONE: &str = "Thanks for telling us. We will look into it.";
    if !form.website.trim().is_empty() {
        return Ok(thanks(DONE, None));
    }
    let by = sender(&form.input.email)?;
    routes::check_problem(&form.input, &s)?;
    sums::check(&state.records, &org, &s, &form.sum, &form.sum_answer).await?;
    let most = if s.problem.screenshots {
        s.problem.max_screenshots
    } else {
        0
    };
    let records = &state.records;
    // Ids of files are for agents: a visitor names the keys of what they just sent.
    let input = ProblemInput {
        screenshots: uploads::claim(records, &org, Purpose::Problem, &form.files, most).await?,
        ..form.input
    };
    let made = routes::take_report(&state.records, &org, input, &by).await?;
    Ok(thanks(DONE, text(&made.values, "reportNo")))
}

async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<Form<CallbackInput>>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let s = allowed(&state, &headers, &org, "help-form", FORMS).await?;
    const DONE: &str = "Thanks. We will call you back.";
    if !form.website.trim().is_empty() {
        return Ok(thanks(DONE, None));
    }
    let by = sender(&form.input.email)?;
    sums::check(&state.records, &org, &s, &form.sum, &form.sum_answer).await?;
    // The ticket link is for agents: a visitor cannot name one.
    let input = CallbackInput {
        ticket: None,
        ..form.input
    };
    let made = routes::new_callback(&state.records, &org, input, true, &by).await?;
    Ok(thanks(DONE, text(&made.values, "requestNo")))
}
