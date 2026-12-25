//! What the pages of table service call, under `/o/{org}/pos/`: the menu, the floor, calls and tasks, orders, the
//! kitchen, the live desk, the opening checks and the link that sends an offer. Everybody in the organization serves;
//! making a table's QR anew is for owners and admins.

use crate::checks;
use crate::desk::Desk;
use crate::kitchen;
use crate::live;
use crate::menu;
use crate::moves::{self, VoidLine};
use crate::offers;
use crate::orders::{self, BillOrder, NewOrder, Order, Part};
use crate::pricing::LineIn;
use crate::qr;
use crate::routes::who;
use crate::service;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/pos/{path}");
    Router::new()
        .route(&at("menu"), get(menu_json))
        .route(&at("floor"), get(floor))
        .route(&at("tables/{id}/place"), post(place))
        .route(&at("tables/{id}/status"), post(table_status))
        .route(&at("tables/{id}/qr"), post(table_qr))
        .route(&at("requests"), post(call))
        .route(&at("requests/{id}/done"), post(call_done))
        .route(&at("orders"), post(open_order))
        .route(&at("orders/{id}"), get(order))
        .route(&at("orders/{id}/lines"), post(add_lines))
        .route(&at("orders/{id}/lines/{line}"), post(change_line))
        .route(&at("orders/{id}/note"), post(order_note))
        .route(&at("orders/{id}/send"), post(send))
        .route(&at("orders/{id}/status"), post(order_status))
        .route(&at("orders/{id}/accept"), post(accept))
        .route(&at("orders/{id}/decline"), post(decline))
        .route(&at("orders/{id}/split"), post(split))
        .route(&at("orders/{id}/merge"), post(merge))
        .route(&at("orders/{id}/quote"), post(quote))
        .route(&at("orders/{id}/bill"), post(bill))
        .route(&at("orders/{id}/qr"), post(bill_qr))
        .route(&at("orders/{id}/move"), post(move_order))
        .route(&at("orders/{id}/lines/{line}/void"), post(void_line))
        .route(&at("items/{id}/sold-out"), post(sold_out))
        .route(&at("tables/qr"), get(stickers))
        .route(&at("today"), get(today))
        .route(&at("kitchen"), get(kitchen_board))
        .route(&at("tickets/{id}/bump"), post(bump))
        .route(&at("tickets/{id}/recall"), post(recall))
        .route(&at("live"), get(live_board))
        .route(&at("shifts/checks"), get(opening_checks))
        .route(&at("offers/{id}/send"), post(send_offer))
}

async fn desk<'a>(st: &'a AppState, h: &HeaderMap, org: &'a str) -> ApiResult<Desk<'a>> {
    Ok(who(st, h, org).await?.at(st, org))
}

fn rec(r: &RecordView) -> Json<Value> {
    Json(json!({ "id": r.id, "version": r.version, "values": r.values }))
}

fn shown(o: &Order) -> Json<Value> {
    Json(o.json())
}

async fn menu_json(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Ok(Json(menu::menu(&desk(&st, &h, &org).await?, false).await?))
}

async fn floor(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Ok(Json(service::floor(&desk(&st, &h, &org).await?).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Spot {
    x: f64,
    y: f64,
}

async fn place(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Spot>,
) -> Answer {
    Ok(rec(&service::place(
        &desk(&st, &h, &org).await?,
        &id,
        s.x,
        s.y,
    )
    .await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Status {
    status: String,
}

async fn table_status(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Status>,
) -> Answer {
    Ok(rec(&service::set_status(
        &desk(&st, &h, &org).await?,
        &id,
        &s.status,
    )
    .await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Renew {
    renew: bool,
}

async fn table_qr(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Renew>,
) -> Answer {
    Ok(Json(
        service::qr(&desk(&st, &h, &org).await?, &id, r.renew).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Call {
    table: String,
    kind: String,
    note: String,
}

async fn call(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(c): Json<Call>,
) -> Answer {
    Ok(rec(&service::call(
        &desk(&st, &h, &org).await?,
        &c.table,
        &c.kind,
        &c.note,
        "staff",
    )
    .await?))
}

async fn call_done(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(rec(&service::done(&desk(&st, &h, &org).await?, &id).await?))
}

async fn open_order(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewOrder>,
) -> Answer {
    Ok(shown(
        &orders::open(&desk(&st, &h, &org).await?, &n, "counter").await?,
    ))
}

async fn order(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(shown(
        &orders::load(&desk(&st, &h, &org).await?, &id).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Lines {
    lines: Vec<LineIn>,
}

async fn add_lines(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(l): Json<Lines>,
) -> Answer {
    Ok(shown(
        &orders::add(&desk(&st, &h, &org).await?, &id, &l.lines).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct LineChange {
    qty: f64,
    note: String,
}

async fn change_line(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, line)): Path<(String, String, String)>,
    Json(c): Json<LineChange>,
) -> Answer {
    Ok(shown(
        &orders::change_line(&desk(&st, &h, &org).await?, &id, &line, c.qty, &c.note).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Note {
    note: String,
}

async fn order_note(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(n): Json<Note>,
) -> Answer {
    Ok(shown(
        &orders::set_note(&desk(&st, &h, &org).await?, &id, &n.note).await?,
    ))
}

async fn send(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(shown(
        &orders::send(&desk(&st, &h, &org).await?, &id).await?,
    ))
}

async fn order_status(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Status>,
) -> Answer {
    Ok(shown(
        &orders::set_status(&desk(&st, &h, &org).await?, &id, &s.status).await?,
    ))
}

async fn accept(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(shown(
        &orders::accept(&desk(&st, &h, &org).await?, &id).await?,
    ))
}

async fn decline(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(shown(
        &orders::decline(&desk(&st, &h, &org).await?, &id).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Split {
    parts: Vec<Part>,
}

async fn split(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Split>,
) -> Answer {
    let (this, other) = orders::split(&desk(&st, &h, &org).await?, &id, &s.parts).await?;
    Ok(Json(json!({ "order": this.json(), "other": other.json() })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Merge {
    from: String,
}

async fn merge(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(m): Json<Merge>,
) -> Answer {
    Ok(shown(
        &orders::merge(&desk(&st, &h, &org).await?, &id, &m.from).await?,
    ))
}

async fn quote(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<BillOrder>,
) -> Answer {
    Ok(Json(
        orders::quote(&desk(&st, &h, &org).await?, &id, &b).await?,
    ))
}

async fn bill(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<BillOrder>,
) -> Answer {
    Ok(Json(
        orders::bill(&desk(&st, &h, &org).await?, &id, &b).await?,
    ))
}

/// A QR for what is left of an order: the guest pays it and the bill makes itself.
async fn bill_qr(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<BillOrder>,
) -> Answer {
    Ok(Json(
        qr::for_order(&desk(&st, &h, &org).await?, &id, &b).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct To {
    table: String,
}

async fn move_order(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(t): Json<To>,
) -> Answer {
    Ok(shown(
        &moves::to_table(&desk(&st, &h, &org).await?, &id, &t.table).await?,
    ))
}

async fn void_line(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, line)): Path<(String, String, String)>,
    Json(v): Json<VoidLine>,
) -> Answer {
    Ok(shown(
        &moves::void_line(&desk(&st, &h, &org).await?, &id, &line, &v).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Stock {
    sold_out: bool,
}

async fn sold_out(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Stock>,
) -> Answer {
    Ok(Json(
        menu::sold_out(&desk(&st, &h, &org).await?, &id, s.sold_out).await?,
    ))
}

/// The QR of every table in use, to print together.
async fn stickers(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Ok(Json(service::stickers(&desk(&st, &h, &org).await?).await?))
}

async fn today(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let from = live::today_from(&d).await?;
    Ok(Json(orders::today(&d, &from).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Station {
    pub station: String,
}

async fn kitchen_board(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(s): Query<Station>,
) -> Answer {
    Ok(Json(
        kitchen::board(&desk(&st, &h, &org).await?, &s.station).await?,
    ))
}

async fn bump(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(rec(&kitchen::bump(&desk(&st, &h, &org).await?, &id).await?))
}

async fn recall(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(rec(
        &kitchen::recall(&desk(&st, &h, &org).await?, &id).await?
    ))
}

async fn live_board(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Ok(Json(live::board(&desk(&st, &h, &org).await?).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Opening {
    register: String,
    cash: f64,
}

async fn opening_checks(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(o): Query<Opening>,
) -> Answer {
    let found = checks::run(&desk(&st, &h, &org).await?, &o.register, o.cash).await?;
    Ok(Json(
        json!({ "checks": found, "summary": checks::summary(&found) }),
    ))
}

async fn send_offer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Ok(Json(offers::send(&desk(&st, &h, &org).await?, &id).await?))
}
