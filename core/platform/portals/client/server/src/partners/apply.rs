//! The public pages to apply, `/apply/<organization>`: the form, a code for the address, the application and what became
//! of it. Nothing says whether an address is known until its own code was typed.

use super::cases::{self, Ask, Reply, get, shown};
use super::letters::{self, Letter};
use super::phones;
use super::uploads::{self, Piece};
use super::{Form, agreements, codes, drafts, form_of, text};
use crate::fmt::{day, day_of, instant, today};
use crate::store::{all, field_error, refuse};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get as reads, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const READS: Limit = Limit::per_minute(60, 6_000);
const WRITES: Limit = Limit::per_minute(15, 600);
const PIECES: Limit = Limit::per_minute(150, 6_000);
/// Two sends of one form make one application.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/apply/{org}", reads(page))
        .route("/apply/{org}/code", post(send_code))
        .route("/apply/{org}/key", post(trade_code))
        .route("/apply/{org}/files", post(add_file))
        .route("/apply/{org}/mine", reads(mine).post(apply))
        .route(
            "/apply/{org}/mine/draft",
            put(keep_draft).delete(drop_draft),
        )
        .route("/apply/{org}/mine/phone", reads(phone).post(prove_phone))
        .route("/apply/{org}/mine/reply", post(reply))
        .route("/apply/{org}/mine/withdraw", post(withdraw))
}

/// Counts the request and reads the organization's form.
async fn enter(state: &AppState, headers: &HeaderMap, org: &str, limit: Limit) -> ApiResult<Form> {
    let ip = client_ip(headers);
    let scope = format!("partner-apply-{}", limit.per_ip);
    state.limiter.check(&scope, ip.as_deref(), org, limit)?;
    form_of(&state.records, org).await
}

async fn page(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let form = enter(&state, &headers, &org, READS).await?;
    let name = tenancy::org_name(&state.records.db, &org).await?;
    let brand = state.records.brand(&org).await?;
    let mut out = json!({
        "org": name, "logo": brand.as_ref().and_then(|b| b.picture("logo")), "open": form.open, "word": form.word,
        "title": form.title, "maxMb": uploads::MAX_MB, "maxFiles": uploads::MAX_FILES,
    });
    if form.open {
        out["intro"] = json!(form.intro);
        out["consent"] = json!(form.consent);
        out["kinds"] = json!(form.kinds);
        out["questions"] = json!(form.questions);
        out["filesHint"] = json!(form.files_hint);
        out["agreements"] = json!(agreements::asked(&state.records, &org).await?);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    email: String,
    /// A field people never see: only a robot fills it in.
    #[serde(default)]
    website: String,
}

async fn send_code(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(b): Json<Address>,
) -> ApiResult<Json<Value>> {
    enter(&state, &headers, &org, Limit::per_minute(6, 120)).await?;
    let ticket = if b.website.is_empty() {
        codes::send(&state.records, &org, &b.email).await?
    } else {
        portal_engine::seal::token(24)
    };
    Ok(Json(json!({ "ticket": ticket, "minutes": codes::MINUTES })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Typed {
    ticket: String,
    code: String,
}

async fn trade_code(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(b): Json<Typed>,
) -> ApiResult<Json<Value>> {
    enter(&state, &headers, &org, WRITES).await?;
    let key = codes::trade(&state.records, &org, &b.ticket, &b.code).await?;
    Ok(Json(json!({ "key": key })))
}

/// The newest application of an address that was not taken back.
async fn newest(records: &Records, org: &str, email: &str) -> ApiResult<Option<RecordView>> {
    let of = [("kind", json!("application")), ("email", json!(email))];
    let rows = all(records, org, cases::MODULE, &of).await?;
    let mut left = rows.into_iter().filter(|r| get(r, "status") != "withdrawn");
    Ok(left.next_back())
}

/// The day somebody may apply again after a no, when it is still to come.
fn wait_until(case: &RecordView, form: &Form) -> Option<String> {
    let from = day_of(get(case, "decidedOn"))?;
    let next = from + chrono::Duration::days(form.reapply_days.clamp(0, 3650));
    (next > today()).then(|| day(&next.to_string()))
}

/// Why a new application cannot be sent now.
fn blocked(case: Option<&RecordView>, form: &Form) -> Option<String> {
    let Some(case) = case else {
        return (!form.open).then(|| "Applications are closed at the moment.".to_owned());
    };
    match get(case, "status") {
        "declined" => match wait_until(case, form) {
            Some(next) => Some(format!("You can apply again from {next}.")),
            None => blocked(None, form),
        },
        "approved" => Some("You are approved already.".into()),
        _ => Some("Your application is here already.".into()),
    }
}

async fn mine(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let form = enter(&state, &headers, &org, READS).await?;
    let email = codes::holder(&state.records, &org, &headers).await?;
    let case = newest(&state.records, &org, &email).await?;
    let why = blocked(case.as_ref(), &form);
    let approved = case
        .as_ref()
        .is_some_and(|c| get(c, "status") == "approved");
    let kept = case.as_ref().map_or("", |c| get(c, "agreement"));
    let signed = agreements::signed(&state.records, &org, kept).await?;
    let draft = if why.is_some() {
        Value::Null
    } else {
        drafts::read(&state.records, &org, &email).await?
    };
    Ok(Json(json!({
        "email": email, "case": case.as_ref().map(shown), "blocked": why, "signIn": approved && form.area,
        "draft": draft, "draftDays": drafts::DAYS, "signed": signed,
        "phone": phones::shown(&state.records, &org, &email).await?,
    })))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Application {
    pub kind: String,
    pub name: String,
    pub company: String,
    pub phone: String,
    pub answers: Map<String, Value>,
    pub files: Vec<String>,
    consent: bool,
    agreement: agreements::Signing,
}

/// The form, the address the person proved, and their turn: nobody else applies or keeps a draft while it is held.
async fn may_apply(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
) -> ApiResult<(Form, String, tokio::sync::MutexGuard<'static, ()>)> {
    let form = enter(state, headers, org, WRITES).await?;
    let email = codes::holder(&state.records, org, headers).await?;
    let turn = ONE_AT_A_TIME.lock().await;
    if let Some(why) = blocked(newest(&state.records, org, &email).await?.as_ref(), &form) {
        return Err(refuse(why));
    }
    Ok((form, email, turn))
}

/// Keeps an unfinished application, when the person asks for it.
async fn keep_draft(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(b): Json<Application>,
) -> ApiResult<Json<Value>> {
    let records = &state.records;
    let (form, email, _turn) = may_apply(&state, &headers, &org).await?;
    drafts::keep(records, &org, &email, &form, &b).await?;
    Ok(Json(json!({ "days": drafts::DAYS })))
}

/// How the person's phone number stands.
async fn phone(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    enter(&state, &headers, &org, READS).await?;
    let email = codes::holder(&state.records, &org, &headers).await?;
    Ok(Json(phones::shown(&state.records, &org, &email).await?))
}

async fn prove_phone(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(b): Json<phones::Input>,
) -> ApiResult<Json<Value>> {
    // Every code costs the organization money.
    enter(&state, &headers, &org, Limit::per_minute(3, 30)).await?;
    let email = codes::holder(&state.records, &org, &headers).await?;
    let ip = client_ip(&headers);
    let done = phones::ask(&state.records, &org, &email, &b.phone, ip.as_deref()).await?;
    Ok(Json(done))
}

async fn drop_draft(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    enter(&state, &headers, &org, WRITES).await?;
    let email = codes::holder(&state.records, &org, &headers).await?;
    drafts::forget(&state.records, &org, &email).await?;
    Ok(Json(json!({})))
}

async fn apply(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(b): Json<Application>,
) -> ApiResult<Json<Value>> {
    let records = &state.records;
    let (form, email, _turn) = may_apply(&state, &headers, &org).await?;
    let name = text("name", &b.name, 120, Some("Enter your name."))?;
    let company = text("company", &b.company, 160, None)?;
    let phone = text("phone", &b.phone, 30, None)?;
    if !form.kinds.is_empty() && !form.kinds.iter().any(|k| k.value == b.kind) {
        return Err(field_error("kind", "Choose what you apply for."));
    }
    let mut answers = cases::answers(&form.questions, &b.answers)?;
    if !b.consent {
        return Err(field_error("consent", "Tick this to go on."));
    }
    let files = uploads::own(records, &org, &email, &b.files).await?;
    let asked = agreements::asked(records, &org).await?;
    let signed = agreements::sign(records, &org, &asked, &b.agreement).await?;
    // The review shows the answers, so what was proven stands among them.
    answers.extend(signed.iter().map(agreements::Signature::line));
    let proven = phones::proven(records, &org, &email).await?;
    let proven = proven.filter(|(number, _)| phones::whole(&phone).is_ok_and(|p| p == *number));
    if let Some((number, at)) = &proven {
        let value = format!("{number} on {}", instant(at));
        answers.push(json!({ "label": "Phone confirmed by SMS", "value": value }));
    }
    let as_text = |v: Value| json!(v.to_string());
    let mut more = Map::from_iter([
        ("name".to_owned(), json!(name)),
        ("answers".to_owned(), as_text(json!(answers))),
        (
            "consentAt".to_owned(),
            json!(cases::Line::new("", "", "").at),
        ),
        ("consentText".to_owned(), json!(form.consent)),
    ]);
    if !signed.is_empty() {
        more.insert("agreement".into(), as_text(json!(signed)));
    }
    if let Some((_, at)) = proven {
        more.insert("phoneConfirmedAt".into(), json!(at));
    }
    for (key, value) in [("company", &company), ("phone", &phone)] {
        if !value.is_empty() {
            more.insert(key.into(), json!(value));
        }
    }
    let ask = Ask {
        kind: "application",
        title: if company.is_empty() { name } else { company },
        email: email.clone(),
        about: if form.kinds.is_empty() {
            String::new()
        } else {
            b.kind
        },
        more,
        files,
        ..Ask::default()
    };
    let case = cases::open(records, &org, ask).await?;
    drafts::forget(records, &org, &email).await?;
    let letter = Letter {
        kind: "received",
        subject: "We have your application".into(),
        lines: vec![
            format!(
                "Thank you. Your application {} is here.",
                get(&case, "number")
            ),
            "We write to you when we have a question or an answer.".into(),
        ],
        link: Some(("See my application", format!("/apply/{org}"))),
    };
    letters::send(records, &org, &email, letter).await?;
    Ok(Json(shown(&case)))
}

/// The application of the holder of the key.
async fn held(state: &AppState, org: &str, headers: &HeaderMap) -> ApiResult<(RecordView, String)> {
    let email = codes::holder(&state.records, org, headers).await?;
    let case = newest(&state.records, org, &email).await?;
    let case = case.ok_or_else(|| ApiError::not_found("There is no application."))?;
    Ok((case, email))
}

async fn reply(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(b): Json<Reply>,
) -> ApiResult<Json<Value>> {
    enter(&state, &headers, &org, WRITES).await?;
    let (case, email) = held(&state, &org, &headers).await?;
    let saved = cases::reply(&state.records, &org, &case, &email, &b).await?;
    Ok(Json(shown(&saved)))
}

async fn withdraw(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    enter(&state, &headers, &org, WRITES).await?;
    let (case, email) = held(&state, &org, &headers).await?;
    let saved = cases::withdraw(&state.records, &org, &case, &email).await?;
    Ok(Json(shown(&saved)))
}

async fn add_file(
    State(state): State<AppState>,
    Path(org): Path<String>,
    Query(piece): Query<Piece>,
    headers: HeaderMap,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    enter(&state, &headers, &org, PIECES).await?;
    let email = codes::holder(&state.records, &org, &headers).await?;
    let done = uploads::take(&state.records, &org, &email, &piece, bytes).await?;
    Ok(Json(done))
}
