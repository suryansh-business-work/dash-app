//! The API behind DashApp sign-in (`/api/o/{org}/fleet/…`). Members dispatch and finish stops for a rider; owners and admins
//! settle, see the codes and call off what is on its way. Under `ride/` a rider works on their own jobs only.

use crate::jobs::{self, NewJob, Source};
use crate::kit::{Desk, rules_route};
use crate::ride::{self, By, Proof};
use crate::screens::Lang;
use crate::settings::Settings;
use crate::{dispatch, price};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/fleet/{path}");
    Router::new()
        .route(&at("settings"), rules_route::<Settings>())
        .route(&at("board"), get(board))
        .route(&at("map"), get(map))
        .route(&at("quote"), post(quote))
        .route(&at("jobs"), post(create))
        .route(&at("jobs/{id}"), get(job))
        .route(&at("jobs/{id}/assign"), post(assign))
        .route(&at("jobs/{id}/offer"), post(offer))
        .route(&at("jobs/{id}/cancel"), post(cancel))
        .route(&at("jobs/{id}/again"), post(again))
        .route(&at("stops/{id}"), post(finish))
        .route(&at("riders/{id}/settle"), post(settle))
        .route(&at("ride"), get(mine))
        .route(&at("ride/duty"), post(duty))
        .route(&at("ride/place"), post(place))
        .route(&at("ride/offers/{id}"), post(answer))
        .route(&at("ride/stops/{id}"), post(ride_finish))
        .route(&at("ride/stops/{id}/arrive"), post(arrive))
}

async fn board(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(jobs::board(&st.records, &org).await?))
}

async fn map(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(jobs::map(&st.records, &org).await?))
}

async fn quote(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(j): Json<NewJob>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(jobs::quote(&st.records, &org, &j).await?))
}

async fn create(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(j): Json<NewJob>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = jobs::create(&st.records, &org, &j, Source::default(), &d.who).await?;
    Ok(Json(jobs::page(&st.records, &org, &made.id, d.boss).await?))
}

async fn job(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(jobs::page(&st.records, &org, &id, d.boss).await?))
}

#[derive(Deserialize)]
struct To {
    /// Id of the rider; empty takes the job back.
    #[serde(default)]
    rider: String,
}

async fn assign(State(st): St, h: HeaderMap, Path((org, id)): One, Json(to): Json<To>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    dispatch::assign(&st.records, &org, &id, &to.rider, &d.who).await?;
    Ok(Json(jobs::page(&st.records, &org, &id, d.boss).await?))
}

async fn offer(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    dispatch::offer(&st.records, &org, &id).await?;
    Ok(Json(jobs::page(&st.records, &org, &id, d.boss).await?))
}

#[derive(Deserialize)]
struct Why {
    #[serde(default)]
    why: String,
}

async fn cancel(State(st): St, h: HeaderMap, Path((org, id)): One, Json(w): Json<Why>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    jobs::cancel(&st.records, &org, &id, &w.why, d.boss, &d.who).await?;
    Ok(Json(jobs::page(&st.records, &org, &id, d.boss).await?))
}

async fn again(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    jobs::again(&st.records, &org, &id, &d.who).await?;
    Ok(Json(jobs::page(&st.records, &org, &id, d.boss).await?))
}

async fn finish(State(st): St, h: HeaderMap, Path((org, id)): One, Json(p): Json<Proof>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let job = ride::finish(&st.records, &org, &id, &p, By::Team, &d.who).await?;
    Ok(Json(jobs::page(&st.records, &org, &job.id, d.boss).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cash {
    cash_in: f64,
}

async fn settle(State(st): St, h: HeaderMap, Path((org, id)): One, Json(c): Json<Cash>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("settle with a rider")?;
    let made = ride::settle(&st.records, &org, &id, c.cash_in, &d.who).await?;
    Ok(Json(made.json()))
}

/* ------------------------------ the rider's app ------------------------------ */

/// Refusals of what a rider did, in the language of their phone.
fn told(h: &HeaderMap) -> impl Fn(ApiError) -> ApiError + use<> {
    let l = Lang::of(h);
    move |e| l.refusal(e)
}

async fn rider(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<(Desk, RecordView)> {
    let d = Desk::of(st, h, org).await?;
    let me = ride::me(&st.records, org, &d.email)
        .await
        .map_err(told(h))?;
    Ok((d, me))
}

/// What the app shows after anything a rider does.
async fn day(st: &AppState, org: &str, d: &Desk) -> Answer {
    let me = ride::me(&st.records, org, &d.email).await?;
    Ok(Json(ride::mine(&st.records, org, &me).await?))
}

/// The rider's day; `rider` is null for everybody else.
async fn mine(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    match ride::known(&st.records, &org, &d.email).await? {
        Some(me) => Ok(Json(ride::mine(&st.records, &org, &me).await?)),
        None => Ok(Json(json!({ "rider": null }))),
    }
}

#[derive(Deserialize)]
struct Duty {
    on: bool,
    lat: Option<f64>,
    lng: Option<f64>,
}

async fn duty(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(b): Json<Duty>) -> Answer {
    let (d, me) = rider(&st, &h, &org).await?;
    let done = ride::duty(&st.records, &org, &me, b.on, b.lat.zip(b.lng), &d.who).await;
    done.map_err(told(&h))?;
    day(&st, &org, &d).await
}

#[derive(Deserialize)]
struct Place {
    lat: f64,
    lng: f64,
}

async fn place(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Place>,
) -> Answer {
    let (_, me) = rider(&st, &h, &org).await?;
    let at: price::Point = (p.lat, p.lng);
    ride::place(&st.records, &org, &me, at).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct Yes {
    yes: bool,
}

async fn answer(State(st): St, h: HeaderMap, Path((org, id)): One, Json(b): Json<Yes>) -> Answer {
    let (d, me) = rider(&st, &h, &org).await?;
    let done = dispatch::answer(&st.records, &org, &me, &id, b.yes, &d.who).await;
    done.map_err(told(&h))?;
    day(&st, &org, &d).await
}

async fn arrive(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let (d, me) = rider(&st, &h, &org).await?;
    let done = ride::arrive(&st.records, &org, &id, By::Rider(&me.id), &d.who).await;
    done.map_err(told(&h))?;
    day(&st, &org, &d).await
}

async fn ride_finish(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(p): Json<Proof>,
) -> Answer {
    let (d, me) = rider(&st, &h, &org).await?;
    let done = ride::finish(&st.records, &org, &id, &p, By::Rider(&me.id), &d.who).await;
    done.map_err(told(&h))?;
    day(&st, &org, &d).await
}
