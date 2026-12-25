//! The API behind DashApp sign-in (`/api/o/{org}/inventory/…`). Members move stock, receive goods and count; owners and admins
//! send and cancel purchase orders, invite suppliers, decide about their invoices, close counts and change the rules.

use crate::buying::{self, NewOrder, Receive};
use crate::contacts::{self, Invite};
use crate::count::{self, NewCount};
use crate::invoices::{self, No};
use crate::kit::{Desk, conflict, rules_route};
use crate::settings::Settings;
use crate::stock::{self, Move, Transfer};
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
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/inventory/{path}");
    Router::new()
        .route(&at("settings"), rules_route::<Settings>())
        .route(&at("stock"), get(list))
        .route(&at("stock/{id}"), get(item))
        .route(&at("moves"), post(by_hand))
        .route(&at("transfers"), post(transfer))
        .route(&at("orders"), post(order))
        .route(&at("orders/refill"), post(refill))
        .route(&at("orders/{id}"), get(one_order))
        .route(&at("orders/{id}/receive"), post(receive))
        .route(&at("orders/{id}/send"), post(send))
        .route(&at("orders/{id}/cancel"), post(cancel_order))
        .route(&at("suppliers/{id}/contacts"), post(invite))
        .route(&at("contacts/{id}/invite"), post(invite_again))
        .route(&at("contacts/{id}/remove"), post(remove))
        .route(&at("invoices/{id}/approve"), post(approve))
        .route(&at("invoices/{id}/reject"), post(reject))
        .route(&at("counts"), post(start))
        .route(&at("counts/{id}"), get(one_count))
        .route(&at("counts/{id}/lines/{line}"), post(counted))
        .route(&at("counts/{id}/close"), post(close))
        .route(&at("counts/{id}/cancel"), post(cancel_count))
}

#[derive(Deserialize)]
struct Where {
    #[serde(default)]
    store: String,
}

async fn list(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Where>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(stock::list(&st.records, &org, &q.store).await?))
}

async fn item(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(stock::page(&st.records, &org, &id).await?))
}

async fn by_hand(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(m): Json<Move>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = stock::by_hand(&st.records, &org, &m, &d.who).await?;
    Ok(Json(made.json()))
}

async fn transfer(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(t): Json<Transfer>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    stock::transfer(&st.records, &org, &t, &d.who).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn order(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(o): Json<NewOrder>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = buying::create(&st.records, &org, &o, &d.who).await?;
    Ok(Json(buying::page(&st.records, &org, &made.id).await?))
}

async fn refill(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = buying::refill(&st.records, &org, &d.who).await?;
    if made.is_empty() {
        let why = "Nothing with a supplier runs low that is not on its way already.";
        return Err(conflict(why));
    }
    let all: Vec<Value> = made.iter().map(RecordView::json).collect();
    Ok(Json(json!({ "orders": all })))
}

async fn one_order(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(buying::page(&st.records, &org, &id).await?))
}

async fn receive(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(r): Json<Receive>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    buying::receive(&st.records, &org, &id, &r, &d.who).await?;
    Ok(Json(buying::page(&st.records, &org, &id).await?))
}

async fn send(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("send purchase orders")?;
    buying::send(&st.records, &org, &id, &d.who).await?;
    Ok(Json(buying::page(&st.records, &org, &id).await?))
}

async fn cancel_order(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("cancel purchase orders")?;
    buying::cancel(&st.records, &org, &id, &d.who).await?;
    Ok(Json(buying::page(&st.records, &org, &id).await?))
}

async fn invite(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(i): Json<Invite>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("invite suppliers")?;
    let made = contacts::invite(&st.records, &org, &id, &i, &d.who).await?;
    Ok(Json(made.json()))
}

async fn invite_again(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("invite suppliers")?;
    let made = contacts::again(&st.records, &org, &id, &d.who).await?;
    Ok(Json(made.json()))
}

async fn remove(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("remove suppliers")?;
    let made = contacts::remove(&st.records, &org, &id, &d.who).await?;
    Ok(Json(made.json()))
}

async fn approve(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("approve invoices")?;
    let made = invoices::approve(&st.records, &org, &id, &d.who).await?;
    Ok(Json(made.json()))
}

async fn reject(State(st): St, h: HeaderMap, Path((org, id)): One, Json(n): Json<No>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("reject invoices")?;
    let made = invoices::reject(&st.records, &org, &id, &n, &d.who).await?;
    Ok(Json(made.json()))
}

async fn start(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(n): Json<NewCount>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = count::start(&st.records, &org, &n, &d.who).await?;
    Ok(Json(count::page(&st.records, &org, &made.id).await?))
}

async fn one_count(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(count::page(&st.records, &org, &id).await?))
}

#[derive(Deserialize)]
struct Counted {
    counted: Option<f64>,
}

type Line = Path<(String, String, String)>;

async fn counted(
    State(st): St,
    h: HeaderMap,
    Path((org, id, line)): Line,
    Json(c): Json<Counted>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = count::write(&st.records, &org, &id, &line, c.counted, &d.who).await?;
    Ok(Json(made.json()))
}

async fn close(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("close a stock count")?;
    count::close(&st.records, &org, &id, &d.who, &d.email).await?;
    Ok(Json(count::page(&st.records, &org, &id).await?))
}

async fn cancel_count(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("cancel a stock count")?;
    count::cancel(&st.records, &org, &id, &d.who).await?;
    Ok(Json(count::page(&st.records, &org, &id).await?))
}
