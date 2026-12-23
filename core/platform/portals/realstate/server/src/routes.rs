//! What the team's pages call, under `/o/{org}/realstate/`. Everybody in the organization sells, holds units and records
//! money; owners and admins approve big discounts, cancel bookings, give money back, waive dues and change settings.

use crate::inventory::{self, Generate, Lock};
use crate::kit::Cx;
use crate::ledger::{self, DUES, RECEIPTS, Receive};
use crate::pricing::Ask;
use crate::sales::{self, Act, Book};
use crate::settings::Settings;
use crate::{clock, matching, quotes, stock};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::{AppState, limited};
use portal_engine::records::{Actor, RecordView};
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/realstate/{path}");
    Router::new()
        .route(&at("settings"), get(settings).put(save_settings))
        .route(&at("settings/lead-key"), post(lead_key))
        .route(&at("units/generate"), post(generate))
        .route(&at("units/{id}/{step}"), post(unit_step))
        .route(&at("inventory"), get(inventory_page))
        .route(&at("match/buyer/{id}"), get(match_buyer))
        .route(&at("match/unit/{id}"), get(match_unit))
        .route(&at("quotes/preview"), post(preview))
        .route(&at("quotes"), post(make_quote))
        .route(&at("quotes/{id}"), get(quote))
        .route(&at("quotes/{id}/pdf"), get(quote_pdf))
        .route(&at("quotes/{id}/{step}"), post(quote_step))
        .route(&at("book"), post(book))
        .route(&at("bookings/{id}"), get(booking))
        .route(&at("bookings/{id}/allotment.pdf"), get(allotment))
        .route(&at("bookings/{id}/refund"), post(refund))
        .route(&at("bookings/{id}/{step}"), post(booking_step))
        .route(&at("receipts"), post(receive))
        .route(&at("receipts/{id}/pdf"), get(receipt_pdf))
        .route(&at("receipts/{id}/{step}"), post(receipt_step))
        .route(&at("dues/{id}/demand"), post(demand))
        .route(&at("dues/{id}/waive"), post(waive))
        .route(&at("dues/{id}/pdf"), get(due_pdf))
        .route(&at("collections"), get(collections))
        .route(&at("loans"), get(loans))
        .route(&at("handover"), get(handover))
        .route(&at("stock"), get(stock_page))
        .route(&at("clock/run"), post(run_clock))
}

/// Who asks, and whether they run the organization.
pub struct Desk {
    who: Actor,
    boss: bool,
}

pub async fn desk(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Desk> {
    let (user, access) = st.org(h, org).await?;
    Ok(Desk {
        who: Actor::person(&user.email),
        boss: !limited(&user, &access),
    })
}

impl Desk {
    pub fn cx<'a>(&self, st: &'a AppState, org: &'a str) -> Cx<'a> {
        Cx {
            r: &st.records,
            org,
            who: self.who.clone(),
            boss: self.boss,
        }
    }
}

/// A record as the pages show it.
pub fn view(r: &RecordView) -> Value {
    json!({ "id": r.id, "version": r.version, "values": r.values })
}

/// The settings without the hash of the lead key.
pub fn shown(s: &Settings) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or_default();
    if let Some(m) = v.as_object_mut() {
        m.remove("leadKey");
        m.insert("leadKeySet".into(), json!(!s.lead_key.is_empty()));
    }
    v
}

fn pdf(name: String, bytes: Vec<u8>) -> Response {
    files::made(&name, "application/pdf", bytes)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Project {
    project: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Why {
    reason: String,
}

async fn settings(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(shown(&Settings::load(&d.cx(&st, &org)).await?)))
}

async fn save_settings(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(next): Json<Settings>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(shown(&Settings::save(&d.cx(&st, &org), next).await?)))
}

async fn lead_key(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(
        json!({ "key": Settings::new_lead_key(&d.cx(&st, &org)).await? }),
    ))
}

async fn generate(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(g): Json<Generate>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(inventory::generate(&d.cx(&st, &org), &g).await?))
}

async fn unit_step(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, step)): Path<(String, String, String)>,
    Json(l): Json<Lock>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(view(
        &inventory::step(&d.cx(&st, &org), &id, &step, &l).await?,
    )))
}

async fn inventory_page(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<Project>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(inventory::page(&d.cx(&st, &org), &p.project).await?))
}

async fn match_buyer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(matching::for_buyer(&d.cx(&st, &org), &id).await?))
}

async fn match_unit(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(matching::for_unit(&d.cx(&st, &org), &id).await?))
}

async fn preview(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Ask>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(quotes::preview(&d.cx(&st, &org), &a).await?))
}

async fn make_quote(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Ask>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let q = quotes::make(&cx, &a).await?;
    Ok(Json(quotes::full(&cx, &q.id).await?))
}

async fn quote(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(quotes::full(&d.cx(&st, &org), &id).await?))
}

async fn quote_step(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, step)): Path<(String, String, String)>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    quotes::step(&cx, &id, &step).await?;
    Ok(Json(quotes::full(&cx, &id).await?))
}

async fn quote_pdf(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let d = desk(&st, &h, &org).await?;
    let (name, bytes) = quotes::pdf(&d.cx(&st, &org), &id).await?;
    Ok(pdf(name, bytes))
}

async fn book(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Book>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let made = sales::book(&cx, &b).await?;
    Ok(Json(sales::full(&cx, &made.id).await?))
}

async fn booking(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(sales::full(&d.cx(&st, &org), &id).await?))
}

async fn booking_step(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, step)): Path<(String, String, String)>,
    Json(a): Json<Act>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    sales::step(&cx, &id, &step, &a).await?;
    Ok(Json(sales::full(&cx, &id).await?))
}

async fn allotment(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let d = desk(&st, &h, &org).await?;
    let (name, bytes) = sales::allotment_pdf(&d.cx(&st, &org), &id).await?;
    Ok(pdf(name, bytes))
}

async fn refund(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Receive>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    ledger::refund(&cx, &id, &r).await?;
    Ok(Json(sales::full(&cx, &id).await?))
}

async fn receive(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(r): Json<Receive>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(view(&ledger::receive(&d.cx(&st, &org), &r).await?)))
}

async fn receipt_step(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, step)): Path<(String, String, String)>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(view(
        &ledger::receipt_step(&d.cx(&st, &org), &id, &step).await?,
    )))
}

async fn receipt_pdf(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let d = desk(&st, &h, &org).await?;
    let (name, bytes) = ledger::pdf(&d.cx(&st, &org), RECEIPTS, &id).await?;
    Ok(pdf(name, bytes))
}

async fn demand(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let due = cx.get(DUES, &id).await?;
    let s = Settings::load(&cx).await?;
    Ok(Json(view(&ledger::demand(&cx, &due, &s).await?)))
}

async fn waive(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(w): Json<Why>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(view(
        &ledger::waive(&d.cx(&st, &org), &id, &w.reason).await?,
    )))
}

async fn due_pdf(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let d = desk(&st, &h, &org).await?;
    let (name, bytes) = ledger::pdf(&d.cx(&st, &org), DUES, &id).await?;
    Ok(pdf(name, bytes))
}

async fn collections(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<Project>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(
        ledger::collections(&d.cx(&st, &org), &p.project).await?,
    ))
}

async fn loans(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(sales::loans(&d.cx(&st, &org)).await?))
}

async fn handover(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<Project>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(sales::handovers(&d.cx(&st, &org), &p.project).await?))
}

async fn stock_page(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<Project>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    Ok(Json(stock::page(&d.cx(&st, &org), &p.project).await?))
}

/// Runs the sweep of the clock now for this organization (owners and admins).
async fn run_clock(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = desk(&st, &h, &org).await?;
    if !d.boss {
        return Err(ApiError::forbidden(
            "Only owners and admins run the clock by hand.",
        ));
    }
    let cx = Cx {
        r: &st.records,
        org: &org,
        who: Actor::person(clock::CLOCK),
        boss: true,
    };
    Ok(Json(clock::run(&cx).await?))
}
