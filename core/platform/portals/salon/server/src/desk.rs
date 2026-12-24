//! The team's API (`/api/o/{org}/salon/…`). Members run the diary, take bills and sell packages; owners and admins give
//! discounts, cancel what was sold, work commission out and approve it, and change the rules.

use crate::commission::{self, Period};
use crate::diary::{self, Ask, Book, Move, Status};
use crate::kit::{Desk, Get, find, must, refused};
use crate::plans::{self, MEMBERSHIP, PACKAGE, Sell};
use crate::settings::{self, Settings};
use crate::till::{self, Bill, Paid};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/salon/{path}");
    Router::new()
        .route(&at("settings"), get(rules).put(save_rules))
        .route(&at("diary"), get(day))
        .route(&at("slots"), post(slots))
        .route(&at("appointments"), post(book))
        .route(&at("appointments/{id}"), get(appointment))
        .route(&at("appointments/{id}/move"), post(shift))
        .route(&at("appointments/{id}/status"), post(status))
        .route(&at("appointments/{id}/quote"), post(quote))
        .route(&at("appointments/{id}/checkout"), post(checkout))
        .route(&at("appointments/{id}/pay"), post(pay))
        .route(&at("clients/{id}"), get(client))
        .route(&at("packages"), post(sell_package))
        .route(&at("packages/{id}/cancel"), post(cancel_package))
        .route(&at("memberships"), post(sell_membership))
        .route(&at("memberships/{id}/cancel"), post(cancel_membership))
        .route(&at("commissions/run"), post(run))
        .route(&at("commissions/{id}/approve"), post(approve))
}

async fn rules(State(st): St, h: HeaderMap, Path(org): Path<String>) -> ApiResult<Json<Settings>> {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(settings::load(&st.records, &org).await?))
}

async fn save_rules(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("change the rules")?;
    Ok(Json(settings::save(&st.records, &org, s, &d.email).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Day {
    day: String,
    branch: String,
}

async fn day(State(st): St, h: HeaderMap, Path(org): Path<String>, Query(q): Query<Day>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(
        diary::day(&st.records, &org, &q.branch, &q.day).await?,
    ))
}

async fn slots(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(a): Json<Ask>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(diary::slots(&st.records, &org, &a).await?))
}

async fn book(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(b): Json<Book>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(diary::book(&st.records, &org, &b, &d.who).await?))
}

async fn appointment(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(diary::page(&st.records, &org, &id).await?))
}

async fn shift(State(st): St, h: HeaderMap, Path((org, id)): One, Json(m): Json<Move>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        diary::shift(&st.records, &org, &id, &m, &d.who).await?,
    ))
}

async fn status(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(s): Json<Status>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        diary::status(&st.records, &org, &id, &s, &d.who).await?,
    ))
}

async fn quote(State(st): St, h: HeaderMap, Path((org, id)): One, Json(b): Json<Bill>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(till::quote(&st.records, &org, &id, &b).await?))
}

async fn checkout(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(b): Json<Bill>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    if b.discount > 0.0 {
        d.boss("give a discount")?;
    }
    Ok(Json(
        till::checkout(&st.records, &org, &id, &b, &d.who).await?,
    ))
}

async fn pay(State(st): St, h: HeaderMap, Path((org, id)): One, Json(p): Json<Paid>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(till::pay(&st.records, &org, &id, &p, &d.who).await?))
}

/// A client with their appointments (newest first), packages and memberships.
pub async fn history(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let c = must(records, org, "clients", id).await?;
    let mine = async |module: &str| find(records, org, module, json!({ "client": id })).await;
    let mut visits = mine("appointments").await?;
    visits.sort_by(|a, b| b.s("startsAt").cmp(a.s("startsAt")));
    let list = |rows: Vec<RecordView>| rows.iter().map(RecordView::json).collect::<Vec<_>>();
    visits.truncate(100);
    Ok(json!({
        "client": c.json(), "appointments": list(visits), "packages": list(mine("client-packages").await?),
        "memberships": list(mine("client-memberships").await?),
    }))
}

async fn client(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let mut page = history(&st.records, &org, &id).await?;
    // The team sees care notes too: they work on the client. Members see no money the client spent.
    if !d.boss {
        page["client"]["values"]["spent"] = Value::Null;
    }
    Ok(Json(page))
}

async fn sell_package(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Sell>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        plans::sell(&st.records, &org, PACKAGE, &s, &d.who)
            .await?
            .json(),
    ))
}

async fn sell_membership(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Sell>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        plans::sell(&st.records, &org, MEMBERSHIP, &s, &d.who)
            .await?
            .json(),
    ))
}

async fn cancel_package(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("cancel a package")?;
    Ok(Json(
        plans::cancel(&st.records, &org, PACKAGE, &id, &d.who)
            .await?
            .json(),
    ))
}

async fn cancel_membership(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("cancel a membership")?;
    Ok(Json(
        plans::cancel(&st.records, &org, MEMBERSHIP, &id, &d.who)
            .await?
            .json(),
    ))
}

async fn run(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Period>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("work commission out")?;
    Ok(Json(commission::run(&st.records, &org, &p, &d.who).await?))
}

async fn approve(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("approve commission")?;
    Ok(Json(
        commission::approve(&st.records, &org, &id, &d.who)
            .await?
            .json(),
    ))
}

/// For the tools: a discount needs someone who runs the organization.
pub fn may_discount(b: &Bill, manages: bool) -> ApiResult<()> {
    if b.discount > 0.0 && !manages {
        return Err(refused("Only owners and admins may give a discount."));
    }
    Ok(())
}
