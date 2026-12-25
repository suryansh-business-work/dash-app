//! Paying an order online, and proving the phone number of one that is paid at the door. What the browser says is never
//! believed: it only asks, and hears what the shop knows from the gateway.

use super::mine::{Proof, owned};
use super::{Answer, FORMS, READS, opened, read, shopper};
use crate::accounts;
use crate::online;
use crate::orders::{Detail, steps};
use crate::phones;
use crate::tx::Stored;
use crate::util::{conflict, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::Limit;
use serde::Deserialize;
use serde_json::Value;

/// The page asks every few seconds while somebody pays.
pub(super) const WATCH: (&str, Limit) = ("shop.pay", Limit::per_minute(60, 6000));

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    proof: Proof,
    /// The shopper came back from the gateway: it is asked at once.
    #[serde(default)]
    back: bool,
}

async fn theirs(
    st: &AppState,
    org: &str,
    h: &HeaderMap,
    body: Value,
    limit: (&str, Limit),
) -> ApiResult<(Stored, bool)> {
    let settings = opened(st, h, org, limit).await?;
    let f: Asked = read(body)?;
    let who = accounts::signed_in(st, org, &settings, h).await?;
    let (o, _) = owned(&st.records, org, &f.proof, who.as_ref()).await?;
    Ok((o, f.back))
}

/// Opens the page to pay an order on.
pub async fn start(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (o, _) = theirs(&st, &org, &h, body, FORMS).await?;
    let o = online::pay_now(&st.records, &org, o.id(), &shopper()).await?;
    Ok(Json(online::state(&st.records, &org, &o).await?))
}

/// How the payment of an order stands.
pub async fn state(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (o, back) = theirs(&st, &org, &h, body, WATCH).await?;
    if back {
        online::ask_about(&st.records, &org, o.id(), &shopper()).await?;
    }
    Ok(Json(online::state(&st.records, &org, &o).await?))
}

/// The shopper does not want to pay an order that only waits for that: it is cancelled and its products are free again.
pub async fn stop(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let (o, _) = theirs(&st, &org, &h, body, FORMS).await?;
    let records = &st.records;
    if !o.detail::<Detail>()?.quiet || s(o.values(), "status") != "pending" {
        return Err(conflict("This order does not wait for a payment any more."));
    }
    let o = steps::not_paid(records, &org, &o, &shopper()).await?;
    Ok(Json(online::state(records, &org, &o).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhoneForm {
    /// The key of the order that is being placed.
    key: String,
    #[serde(default)]
    phone: String,
    /// The code that was asked for.
    #[serde(default)]
    id: String,
}

fn hashed(f: &PhoneForm) -> ApiResult<String> {
    if (32..=200).contains(&f.key.len()) {
        Ok(token_hash(&f.key))
    } else {
        Err(ApiError::bad_request("Reload the page and try again."))
    }
}

/// Sends a code to a phone number.
pub async fn phone(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    let f: PhoneForm = read(body)?;
    let (key, by) = (hashed(&f)?, shopper());
    let check = phones::ask(&st.records, &org, &settings, &f.phone, &key, &by).await?;
    Ok(Json(check))
}

/// Whether that code was typed in.
pub async fn phone_state(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    opened(&st, &h, &org, READS).await?;
    let f: PhoneForm = read(body)?;
    let check = phones::state(&st.records, &org, &f.id, &hashed(&f)?).await?;
    Ok(Json(check))
}
