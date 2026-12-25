//! What a person who has no account yet can do here, without signing in: see whether an email address or a phone number is
//! free, get a code by WhatsApp to prove the number, or let Truecaller prove it. Either way they end with one token, once,
//! which the sign-in portal checks against the hash it hears (`admin.contact-proofs.created`) when it makes the account.
//!
//! An organization switches it on in its app settings (`openSignup`; `truecallerSignup` for Truecaller). Everything is
//! limited per address. The check answers `{ available }` and nothing else: no name, no email, no hint of who has the
//! number. The codes themselves are made, sent and checked elsewhere (`contact`); Truecaller is asked of Integrations
//! (`admin.connection-requests.created`), because no provider key is kept here.

use crate::contact::{self, Ask};
use crate::people::PROFILES;
use crate::plans;
use crate::routes::{one, str_of};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::asks::Line;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp_access::hash;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use portal_engine::seal::token;
use portal_engine::tenancy;
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// How Admin asks Integrations: for Truecaller's answer about a person, and for places.
pub const LINE: Line = Line {
    portal: "admin",
    table: "_asks",
    fallback: "The provider could not be reached. Try again in a moment.",
};
const CHECKS: Limit = Limit::per_minute(10, 300);
const CODES: Limit = Limit::per_minute(6, 120);
const WAITS: Limit = Limit::per_minute(60, 3000);
const TRUECALLER: Limit = Limit::per_minute(10, 200);
const LONGEST: usize = 8192;

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/signup", get(page))
        .route("/p/{org}/signup/available", get(available))
        .route("/p/{org}/signup/code", post(ask_code))
        .route("/p/{org}/signup/status", post(status))
        .route("/p/{org}/signup/claim", post(claim))
        .route("/p/{org}/signup/truecaller", post(truecaller))
}

/// One yes-or-no setting of the organization's app settings.
async fn on(records: &Records, org: &str, key: &str) -> ApiResult<bool> {
    let all = records.all(org, "app-settings", &Map::new()).await?;
    Ok(all
        .iter()
        .find(|r| str_of(&r.values, "key") == "default")
        .and_then(|r| r.values.get(key).and_then(Value::as_bool))
        .unwrap_or(false))
}

/// The organization is known and has sign-up open; anything else looks the same to the outside.
async fn open(records: &Records, org: &str, key: &str) -> ApiResult<()> {
    plans::known(records, org).await?;
    if on(records, org, key).await? {
        Ok(())
    } else {
        Err(ApiError::not_found("Sign-up is not open here."))
    }
}

async fn page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-signup", ip.as_deref(), &org, WAITS)?;
    plans::known(&state.records, &org).await?;
    let open = on(&state.records, &org, "openSignup").await?;
    let truecaller = open && on(&state.records, &org, "truecallerSignup").await?;
    let name = tenancy::org_name(&state.records.db, &org).await?;
    Ok(Json(
        json!({ "org": name, "open": open, "whatsapp": open, "truecaller": truecaller }),
    ))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Check {
    /// email or phone.
    kind: String,
    value: String,
}

/// Does somebody here already use this email address or phone number?
async fn taken(records: &Records, org: &str, check: &Check) -> ApiResult<bool> {
    let value = check.value.trim().to_lowercase();
    match check.kind.as_str() {
        "email" => {
            if !is_email(&value) {
                return Err(one(
                    "value",
                    "Enter an email address like name@example.com.",
                ));
            }
            let members = tenancy::members(&records.db, org).await?;
            let profiles = records.all(org, PROFILES, &Map::new()).await?;
            Ok(members.iter().any(|m| m.email == value)
                || profiles
                    .iter()
                    .any(|p| str_of(&p.values, "email").to_lowercase() == value))
        }
        "phone" => {
            let number = contact::number(&value).map_err(|why| one("value", why))?;
            contact::number_taken(records, org, &number).await
        }
        _ => Err(one("kind", "Use email or phone.")),
    }
}

async fn available(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(check): Query<Check>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-signup-check", ip.as_deref(), &org, CHECKS)?;
    open(&state.records, &org, "openSignup").await?;
    let free = !taken(&state.records, &org, &check).await?;
    Ok(Json(json!({ "available": free })))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CodeAsk {
    phone: String,
    /// A field people never see: only a robot fills it in.
    website: String,
}

/// Sends a code by WhatsApp. `request` and `secret` are what the person holds to ask how it went and to claim the token.
async fn ask_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CodeAsk>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-signup-code", ip.as_deref(), &org, CODES)?;
    open(&state.records, &org, "openSignup").await?;
    let number = contact::number(&input.phone).map_err(|why| one("phone", why))?;
    if !input.website.trim().is_empty() {
        return Ok(Json(json!({ "request": token(12), "secret": token(24) })));
    }
    if contact::number_taken(&state.records, &org, &number).await? {
        return Err(contact::taken());
    }
    if contact::just_asked(&state.records, &org, "signup", &number).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "A code was just sent. Use it, or wait a minute and ask again.",
        ));
    }
    let secret = token(24);
    let ask = Ask {
        purpose: "signup",
        who: "",
        channel: "whatsapp",
        identifier: &number,
        secret: &hash(&secret),
        ip: ip.as_deref().unwrap_or_default(),
    };
    let request = contact::ask(&state.records, &org, &ask).await?;
    Ok(Json(json!({ "request": request, "secret": secret })))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Held {
    request: String,
    secret: String,
}

fn gone() -> ApiError {
    ApiError::not_found("This request is not known or has ended. Start again.")
}

/// How the code is going: `{ status, page? }`; `page` is where the code is typed.
async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(held): Json<Held>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-signup-status", ip.as_deref(), &org, WAITS)?;
    let row = contact::get(&state.records, &org, &held.request).await?;
    let row = row
        .filter(|r| r.get_str("secret").ok() == Some(hash(&held.secret).as_str()))
        .ok_or_else(gone)?;
    Ok(Json(contact::standing(&row)))
}

/// Once the number is proven: the token, once.
async fn claim(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(held): Json<Held>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-signup-claim", ip.as_deref(), &org, CODES)?;
    let got = contact::claim(&state.records, &org, &held.request, &held.secret).await?;
    got.map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "The number is not confirmed yet."))
}

/// What Truecaller handed the app. Android sends an authorization code and its verifier, iOS the signed profile, mobile
/// web the nonce it started with. Nothing else the app says about the person is believed: Integrations asks Truecaller.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Tc {
    platform: String,
    authorization_code: String,
    code_verifier: String,
    payload: String,
    signature: String,
    signature_algorithm: String,
    request_nonce: String,
}

/// The fields a door needs, or the field that is missing.
fn needs(input: &Tc) -> Result<Value, (&'static str, &'static str)> {
    let fields: &[(&'static str, &str)] = match input.platform.as_str() {
        "android" => &[
            ("authorizationCode", &input.authorization_code),
            ("codeVerifier", &input.code_verifier),
        ],
        "ios" => &[
            ("payload", &input.payload),
            ("signature", &input.signature),
            ("signatureAlgorithm", &input.signature_algorithm),
        ],
        "web" => &[("requestNonce", &input.request_nonce)],
        _ => return Err(("platform", "Use android, ios or web.")),
    };
    let mut args = Map::from_iter([("platform".to_owned(), json!(input.platform))]);
    for (field, value) in fields {
        let value = value.trim();
        if value.is_empty() || value.len() > LONGEST {
            return Err((field, "This is needed."));
        }
        args.insert((*field).to_owned(), json!(value));
    }
    Ok(Value::Object(args))
}

async fn truecaller(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Tc>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-signup-truecaller", ip.as_deref(), &org, TRUECALLER)?;
    open(&state.records, &org, "openSignup").await?;
    if !on(&state.records, &org, "truecallerSignup").await? {
        return Err(ApiError::not_found("Truecaller is not on here."));
    }
    let args = needs(&input).map_err(|(field, why)| one(field, why))?;
    let records = &state.records;
    if input.platform == "ios" && !contact::spend(records, &org, &input.payload).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This Truecaller profile was already used. Start again.",
        ));
    }
    let said = LINE
        .ask(records, &org, "truecaller.verify", "", args, "admin@events")
        .await?;
    let number = said["phone"].as_str().unwrap_or_default();
    let number = contact::number(number).map_err(|_| {
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            "Truecaller did not send a number that can be read. Try another way.",
        )
    })?;
    if contact::number_taken(records, &org, &number).await? {
        return Err(contact::taken());
    }
    let secret = token(24);
    let id = contact::open_signup(records, &org, "truecaller", &secret).await?;
    let hint = |k: &str| {
        said[k]
            .as_str()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(160)
            .collect::<String>()
    };
    contact::confirm(
        records,
        &org,
        &id,
        &number,
        (&hint("name"), &hint("email").to_lowercase()),
    )
    .await?;
    let got = contact::claim(records, &org, &id, &secret).await?;
    got.map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "The number is not confirmed yet."))
}

/// The answers of Integrations to what Admin asked.
pub async fn on_event(records: &Records, ev: &portal_engine::events::Envelope) -> ApiResult<bool> {
    if ev.kind != portal_engine::asks::HEARD {
        return Ok(false);
    }
    LINE.heard(records, ev)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    Ok(true)
}

pub async fn ensure(records: &Records) -> ApiResult<()> {
    LINE.ensure_indexes(&records.db).await?;
    Ok(())
}
