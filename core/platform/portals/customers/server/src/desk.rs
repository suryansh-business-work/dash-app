//! The team's API (`/api/o/{org}/customers/…`). Members look customers up, write notes, take vouchers and answer feedback;
//! owners and admins change points, join customers, message segments and change the rules.

use crate::feedback::{self, Answer as Reply, Said};
use crate::kit::{Desk, must, rules_route};
use crate::points::{self, Give};
use crate::segments::{self, Offer};
use crate::settings::{self, Settings};
use crate::{hear, people, public};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::Value;

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/customers/{path}");
    Router::new()
        .route(&at("settings"), rules_route::<Settings>())
        .route(&at("people/{id}"), get(person))
        .route(&at("people/{id}/notes"), post(note))
        .route(&at("people/{id}/points"), post(give))
        .route(&at("people/{id}/rewards"), post(redeem))
        .route(&at("people/{id}/feedback"), post(say))
        .route(&at("people/{id}/merge"), post(merge))
        .route(&at("people/{id}/phones"), get(phones))
        .route(&at("sign-ins/{id}/end"), post(sign_out))
        .route(&at("vouchers/{code}"), post(settle))
        .route(&at("segments/{id}"), get(segment))
        .route(&at("segments/{id}/message"), post(message))
        .route(&at("feedback/{id}/answer"), post(answer))
}

async fn person(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(people::page(&st.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct Note {
    text: String,
}

async fn note(State(st): St, h: HeaderMap, Path((org, id)): One, Json(n): Json<Note>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        hear::note(&st.records, &org, &id, &n.text, &d.who).await?,
    ))
}

async fn give(State(st): St, h: HeaderMap, Path((org, id)): One, Json(g): Json<Give>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("change points")?;
    let rules = settings::load(&st.records, &org).await?;
    Ok(Json(
        points::give(&st.records, &org, &id, &g, &rules, &d.who)
            .await?
            .json(),
    ))
}

#[derive(Deserialize)]
struct Take {
    reward: String,
}

async fn redeem(State(st): St, h: HeaderMap, Path((org, id)): One, Json(t): Json<Take>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        points::redeem(&st.records, &org, &id, &t.reward, &d.who)
            .await?
            .json(),
    ))
}

async fn say(State(st): St, h: HeaderMap, Path((org, id)): One, Json(s): Json<Said>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let c = must(&st.records, &org, "customers", &id).await?;
    Ok(Json(
        feedback::take(&st.records, &org, &c, &s, &d.who)
            .await?
            .json(),
    ))
}

#[derive(Deserialize)]
struct Same {
    /// The record that is joined into this one, and ends.
    from: String,
}

async fn merge(State(st): St, h: HeaderMap, Path((org, id)): One, Json(s): Json<Same>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("join customers")?;
    Ok(Json(
        people::merge(&st.records, &org, &id, &s.from, &d.who)
            .await?
            .json(),
    ))
}

/// The phones a push for this customer goes to, for whoever sends it.
async fn phones(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("see the phones of a customer")?;
    must(&st.records, &org, "customers", &id).await?;
    let items = crate::phones::of(&st.records, &org, &id).await?;
    Ok(Json(serde_json::json!({ "items": items })))
}

async fn sign_out(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        public::end(&st.records, &org, &id, &d.who).await?.json(),
    ))
}

#[derive(Deserialize)]
struct Settle {
    status: String,
}

async fn settle(
    State(st): St,
    h: HeaderMap,
    Path((org, code)): One,
    Json(s): Json<Settle>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    if s.status == "cancelled" {
        d.boss("cancel a voucher")?;
    }
    let rules = settings::load(&st.records, &org).await?;
    Ok(Json(
        points::settle(&st.records, &org, &code, &s.status, &rules, &d.who)
            .await?
            .json(),
    ))
}

async fn segment(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(segments::page(&st.records, &org, &id, &d.who).await?))
}

async fn message(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(o): Json<Offer>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("message a segment")?;
    Ok(Json(segments::message(&st.records, &org, &id, &o).await?))
}

async fn answer(State(st): St, h: HeaderMap, Path((org, id)): One, Json(a): Json<Reply>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        feedback::answer(&st.records, &org, &id, &a, &d.who)
            .await?
            .json(),
    ))
}
