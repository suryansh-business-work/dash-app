//! The team's API (`/api/o/{org}/dine/…`). Members take orders, run the kitchen and the tables; owners and admins give
//! discounts and money back, take off what the kitchen has begun, renew QR codes and change the rules.

use crate::kit::{Desk, Get, invalid, rules_route, vals};
use crate::orders::{self, From, Money, NewOrder, Step};
use crate::reserve::{self, NewReservation};
use crate::settings::Settings;
use crate::{floor, kitchen, menu};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/dine/{path}");
    Router::new()
        .route(&at("settings"), rules_route::<Settings>())
        .route(&at("orders"), get(board).post(open))
        .route(&at("quote"), post(quote))
        .route(&at("orders/{id}"), get(order))
        .route(&at("orders/{id}/{work}"), post(work))
        .route(&at("menu"), get(dishes))
        .route(&at("menu/{id}"), post(offer))
        .route(&at("kitchen"), get(tickets))
        .route(&at("tickets/{id}/{work}"), post(cook))
        .route(&at("floor"), get(tables))
        .route(&at("tables/{id}"), post(table))
        .route(&at("free"), get(free))
        .route(&at("reservations"), post(reserve))
        .route(&at("reservations/{id}"), post(answer))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Where {
    branch: String,
    station: String,
    day: String,
    guests: f64,
}

async fn board(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Where>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(orders::board(&st.records, &org, &q.branch).await?))
}

async fn open(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewOrder>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = orders::open(&st.records, &org, &n, From::Team, &d.who).await?;
    Ok(Json(orders::page(&st.records, &org, &made.id).await?))
}

async fn quote(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewOrder>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(orders::quote(&st.records, &org, &n).await?))
}

async fn order(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(orders::page(&st.records, &org, &id).await?))
}

/// Reads the body of one kind of work, or says what is wrong with it.
pub fn read<T: serde::de::DeserializeOwned>(body: Value) -> ApiResult<T> {
    serde_json::from_value(body).map_err(|e| invalid("body", e.to_string()))
}

#[derive(Deserialize)]
struct Lines {
    lines: Vec<menu::Pick>,
}

/// One change to an order: accept, add, take-off, status, pay, give-back, discount or move.
pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    what: &str,
    body: Value,
    boss: bool,
    who: &Actor,
) -> ApiResult<RecordView> {
    let only_boss = |what: &str| {
        if boss {
            Ok(())
        } else {
            Err(crate::kit::refused(format!(
                "Only owners and admins may {what}."
            )))
        }
    };
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
    match what {
        "accept" => orders::accept(records, org, id, who).await,
        "add" => orders::add(records, org, id, &read::<Lines>(body)?.lines, who).await,
        "take-off" => orders::take_off(records, org, id, &text("line"), boss, who).await,
        "status" => orders::step(records, org, id, &read::<Step>(body)?, who).await,
        "pay" => orders::pay(records, org, id, &read::<Money>(body)?, who).await,
        "give-back" => {
            only_boss("give money back")?;
            orders::give_back(records, org, id, &read::<Money>(body)?, who).await
        }
        "discount" => {
            only_boss("give a discount")?;
            let amount = body["amount"].as_f64().unwrap_or(-1.0);
            orders::discount(records, org, id, amount, who).await
        }
        "move" => orders::move_to(records, org, id, &text("table"), who).await,
        _ => Err(crate::kit::missing("This work")),
    }
}

async fn work(
    State(st): St,
    h: HeaderMap,
    Path((org, id, what)): Path<(String, String, String)>,
    Json(body): Json<Value>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    change(&st.records, &org, &id, &what, body, d.boss, &d.who).await?;
    Ok(Json(orders::page(&st.records, &org, &id).await?))
}

async fn dishes(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(menu::page(&st.records, &org).await?))
}

#[derive(Deserialize)]
struct Offer {
    available: bool,
}

/// A dish is out, or back.
async fn offer(State(st): St, h: HeaderMap, Path((org, id)): One, Json(o): Json<Offer>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let v = vals(json!({ "available": o.available }));
    let after = crate::kit::patch(&st.records, &org, "dishes", &id, &v, &d.who).await?;
    Ok(Json(after.json()))
}

async fn tickets(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Where>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(
        kitchen::board(&st.records, &org, &q.branch, &q.station).await?,
    ))
}

async fn cook(
    State(st): St,
    h: HeaderMap,
    Path((org, id, what)): Path<(String, String, String)>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let t = match what.as_str() {
        "bump" => kitchen::bump(&st.records, &org, &id, &d.who).await?,
        "recall" => kitchen::recall(&st.records, &org, &id, &d.who).await?,
        _ => return Err(crate::kit::missing("This work")),
    };
    Ok(Json(t.json()))
}

async fn tables(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Where>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(floor::floor(&st.records, &org, &q.branch).await?))
}

#[derive(Deserialize)]
struct Table {
    /// free, busy, cleaning, answered (the guests got what they asked for) or renew (a new QR code).
    set: String,
}

async fn table(State(st): St, h: HeaderMap, Path((org, id)): One, Json(t): Json<Table>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let after = match t.set.as_str() {
        "answered" => floor::call(&st.records, &org, &id, "", &d.who).await?,
        "renew" => {
            d.boss("make a new QR code")?;
            floor::renew(&st.records, &org, &id, &d.who).await?
        }
        status => floor::set(&st.records, &org, &id, status, &d.who).await?,
    };
    Ok(Json(
        json!({ "id": after.id, "status": after.s("status"), "code": after.s("code") }),
    ))
}

async fn free(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Where>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(
        reserve::free(&st.records, &org, &q.branch, &q.day, q.guests).await?,
    ))
}

async fn reserve(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewReservation>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = reserve::book(&st.records, &org, &n, None, &d.who).await?;
    Ok(Json(made.json()))
}

#[derive(Deserialize)]
struct Came {
    status: String,
}

async fn answer(State(st): St, h: HeaderMap, Path((org, id)): One, Json(c): Json<Came>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let after = reserve::step(&st.records, &org, &id, &c.status, &d.who).await?;
    Ok(Json(after.json()))
}
