//! What a paired device calls, under `/public/pos/{org}/`. A device has no sign-in: it sends the token it got when it
//! paired in `x-pos-device`, and may only sell, price a cart and open or close a shift; a kitchen screen reads the
//! tickets of its station and bumps or recalls them. The pairing call takes only a one-time code and is rate limited.

use crate::counter;
use crate::desk::Desk;
use crate::devices;
use crate::pricing::CartIn;
use crate::routes::{CloseShift, OpenShift};
use crate::sales::{self, NewSale};
use crate::shifts;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView};
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/pos/{{org}}/{path}");
    Router::new()
        .route(&at("pair"), post(pair))
        .route(&at("device/catalog"), get(catalog))
        .route(&at("device/quote"), post(quote))
        .route(&at("device/sales"), post(sell))
        .route(&at("device/shifts"), post(open_shift))
        .route(&at("device/shifts/current"), get(current_shift))
        .route(&at("device/shifts/{id}/close"), post(close_shift))
        .route(&at("device/kitchen"), get(kitchen_board))
        .route(&at("device/tickets/{id}/bump"), post(bump))
        .route(&at("device/tickets/{id}/recall"), post(recall))
}

fn desk<'a>(st: &'a AppState, org: &'a str, who: &str) -> Desk<'a> {
    Desk {
        r: &st.records,
        org,
        who: Actor::person(who),
        boss: false,
    }
}

/// The device the request comes from; it acts as `device:<id>` from here on.
async fn device(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<RecordView> {
    st.limiter.check(
        "pos.device",
        client_ip(h).as_deref(),
        org,
        Limit::per_minute(600, 6000),
    )?;
    let token = h
        .get("x-pos-device")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    devices::known(&desk(st, org, "pos-device"), token).await
}

fn acting(dev: &RecordView) -> String {
    format!("device:{}", dev.id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Code {
    code: String,
}

async fn pair(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(c): Json<Code>,
) -> Answer {
    st.limiter.check(
        "pos.pair",
        client_ip(&h).as_deref(),
        &org,
        Limit::per_minute(10, 100),
    )?;
    Ok(Json(
        devices::pair(&desk(&st, &org, "pos-device"), &c.code).await?,
    ))
}

async fn catalog(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let dev = device(&st, &h, &org).await?;
    Ok(Json(
        counter::catalog(&desk(&st, &org, &acting(&dev))).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Quote {
    #[serde(flatten)]
    cart: CartIn,
}

async fn quote(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<Quote>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    let d = desk(&st, &org, &acting(&dev));
    Ok(Json(
        counter::quote(
            &d,
            &q.cart,
            crate::desk::text(&dev.values, "register"),
            false,
        )
        .await?,
    ))
}

/// A device with a register of its own can only sell there.
fn at_its_register(dev: &RecordView, register: &mut String) {
    let own = crate::desk::text(&dev.values, "register");
    if !own.is_empty() {
        own.clone_into(register);
    }
}

async fn sell(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(mut n): Json<NewSale>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    at_its_register(&dev, &mut n.register);
    Ok(Json(
        sales::sell(&desk(&st, &org, &acting(&dev)), &n).await?,
    ))
}

async fn open_shift(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(mut o): Json<OpenShift>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    at_its_register(&dev, &mut o.register);
    let d = desk(&st, &org, &acting(&dev));
    let s = shifts::open(&d, &o.register, &o.staff, &o.pin, o.opening_cash).await?;
    Ok(Json(shifts::shown(&d, &s).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Which {
    register: String,
}

async fn current_shift(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(mut w): Query<Which>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    at_its_register(&dev, &mut w.register);
    let d = desk(&st, &org, &acting(&dev));
    let shift = match shifts::open_on(&d, &w.register).await? {
        Some(s) => shifts::shown(&d, &s).await?,
        None => Value::Null,
    };
    Ok(Json(json!({ "shift": shift })))
}

async fn close_shift(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(c): Json<CloseShift>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    let d = desk(&st, &org, &acting(&dev));
    let s = shifts::close(&d, &id, c.closing_cash, &c.note, c.approval.as_ref()).await?;
    Ok(Json(shifts::shown(&d, &s).await?))
}

/// A kitchen screen sees its own station; one without a station chooses.
async fn kitchen_board(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(s): Query<crate::food_routes::Station>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    let own = crate::desk::text(&dev.values, "station");
    let station = if own.is_empty() {
        s.station.as_str()
    } else {
        own
    };
    let d = desk(&st, &org, &acting(&dev));
    let mut board = crate::kitchen::board(&d, station).await?;
    board["device"] = json!({ "name": crate::desk::text(&dev.values, "name"), "station": own });
    Ok(Json(board))
}

async fn bump(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    let t = crate::kitchen::bump(&desk(&st, &org, &acting(&dev)), &id).await?;
    Ok(Json(json!({ "id": t.id, "values": t.values })))
}

async fn recall(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let dev = device(&st, &h, &org).await?;
    let t = crate::kitchen::recall(&desk(&st, &org, &acting(&dev)), &id).await?;
    Ok(Json(json!({ "id": t.id, "values": t.values })))
}
