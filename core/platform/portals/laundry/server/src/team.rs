//! The team's API (`/api/o/{org}/laundry/…`): the counter, the plant, delivery and the office. Members take orders in,
//! scan, run loads, report problems, plan and ride trips; owners and admins settle claims, approve wages, change stock
//! counts and the rules.

use crate::flow::{self, Scan};
use crate::kit::{Desk, find, invalid, listing, must, patch, vals};
use crate::orders::{self, Intake, Pay, Pickup};
use crate::plant::{self, NewBatch, StockChange};
use crate::quality::{self, Report, Settle};
use crate::subs::{self, Subscribe};
use crate::transfers::{self, Receive, Send};
use crate::trips::{self, Plan, StopDone};
use crate::wages::{self, Period};
use crate::{ai, settings};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

type Answer = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/laundry/{path}");
    Router::new()
        .route(&at("settings"), get(settings::get).put(settings::put))
        .route(&at("quote"), post(quote))
        .route(&at("orders"), post(take_in))
        .route(&at("orders/{id}"), get(order).put(edit_order))
        .route(&at("orders/{id}/pay"), post(pay))
        .route(&at("orders/{id}/handover"), post(handover))
        .route(&at("orders/{id}/cancel"), post(cancel_order))
        .route(&at("pickups"), post(pickup))
        .route(&at("items/{id}/history"), get(item_history))
        .route(&at("tag/{tag}"), get(tag))
        .route(&at("scan"), post(scan))
        .route(&at("queue/{stage}"), get(queue))
        .route(&at("batches"), post(start_batch))
        .route(&at("batches/{id}/finish"), post(finish_batch))
        .route(&at("machines/{id}/status"), post(machine_status))
        .route(&at("load"), get(load))
        .route(&at("consumables/{id}/stock"), post(stock))
        .route(&at("issues"), post(report))
        .route(&at("issues/{id}/settle"), post(settle))
        .route(&at("trips/plan"), post(plan))
        .route(&at("trips/{id}"), get(trip))
        .route(&at("trips/{id}/start"), post(set_off))
        .route(&at("trips/{id}/cancel"), post(cancel_trip))
        .route(&at("trips/{id}/stops/{stop}"), post(stop))
        .route(&at("duty"), post(duty))
        .route(&at("transfers"), post(send))
        .route(&at("transfers/{id}"), get(transfer))
        .route(&at("transfers/{id}/receive"), post(receive))
        .route(&at("subscriptions"), post(subscribe))
        .route(&at("subscriptions/{id}/cancel"), post(cancel_sub))
        .route(&at("wages/run"), post(run_wages))
        .route(&at("wages/{id}/approve"), post(approve))
        .route(&at("me"), get(me))
        .route(&at("care"), post(care))
        .route(&at("brief"), get(brief))
        .merge(crate::screens::team_router())
}

async fn quote(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Intake>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(orders::quote(&st.records, &org, &i).await?))
}

async fn take_in(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Intake>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    if i.discount > 0.0 {
        d.boss("give a discount")?;
    }
    Ok(Json(orders::take_in(&st.records, &org, &i, &d.who).await?))
}

async fn order(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(orders::page(&st.records, &org, &id).await?))
}

async fn edit_order(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let changes = orders::editable(&vals(body))?;
    Ok(Json(
        patch(&st.records, &org, "orders", &id, &changes, &d.who)
            .await?
            .json(),
    ))
}

async fn pay(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(p): Json<Pay>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        orders::pay(&st.records, &org, &id, &p, &d.who)
            .await?
            .json(),
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Handover {
    unpaid_ok: bool,
}

async fn handover(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Handover>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    if b.unpaid_ok {
        d.boss("hand over an order that is not paid")?;
    }
    Ok(Json(
        orders::hand_over(&st.records, &org, &id, b.unpaid_ok, &d.who).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Why {
    reason: String,
}

async fn cancel_order(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(w): Json<Why>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        orders::cancel(&st.records, &org, &id, &w.reason, &d.who)
            .await?
            .json(),
    ))
}

async fn pickup(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Value>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let mut p = p;
    let customer = p
        .as_object_mut()
        .and_then(|m| m.remove("customer"))
        .and_then(|v| v.as_str().map(str::to_owned));
    let customer = customer.ok_or_else(|| invalid("customer", "Choose a customer."))?;
    let pickup: Pickup = serde_json::from_value(p).map_err(|e| invalid("pickup", e.to_string()))?;
    let c = must(&st.records, &org, "customers", &customer).await?;
    Ok(Json(
        orders::book_pickup(&st.records, &org, &c, &pickup, &d.who)
            .await?
            .json(),
    ))
}

async fn item_history(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(
        json!({ "items": flow::history(&st.records, &org, &id).await? }),
    ))
}

async fn tag(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, tag)): Path<(String, String)>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    let item = flow::by_tag(&st.records, &org, &tag).await?;
    let history = flow::history(&st.records, &org, &item.id).await?;
    let issues = find(&st.records, &org, "issues", json!({ "item": item.id })).await?;
    Ok(Json(
        json!({ "item": item.json(), "history": history, "issues": listing(&issues)["items"] }),
    ))
}

async fn scan(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Scan>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(flow::scan(&st.records, &org, &d.email, &s).await?))
}

async fn queue(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, stage)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    let branch = q.get("branch").map_or("", String::as_str);
    let items = flow::queue(&st.records, &org, &stage, branch).await?;
    Ok(Json(json!({ "total": items.len(), "items": items })))
}

async fn start_batch(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<NewBatch>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        plant::start(&st.records, &org, &b, &d.who).await?.json(),
    ))
}

async fn finish_batch(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(plant::finish(&st.records, &org, &id, &d.who).await?))
}

#[derive(Deserialize)]
struct MachineStatus {
    status: String,
    #[serde(default)]
    note: String,
}

async fn machine_status(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<MachineStatus>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        plant::machine_status(&st.records, &org, &id, &b.status, &b.note, &d.who)
            .await?
            .json(),
    ))
}

async fn load(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(
        plant::load(
            &st.records,
            &org,
            q.get("branch").map_or("", String::as_str),
        )
        .await?,
    ))
}

async fn stock(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<StockChange>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    if s.kind == "count" {
        d.boss("correct a stock count")?;
    }
    Ok(Json(
        plant::change_stock(&st.records, &org, &id, &s, &d.who)
            .await?
            .json(),
    ))
}

async fn report(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(r): Json<Report>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(quality::report(&st.records, &org, &r, &d.who).await?))
}

async fn settle(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(s): Json<Settle>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("settle a claim")?;
    Ok(Json(
        quality::settle(&st.records, &org, &id, &s, &d.who)
            .await?
            .json(),
    ))
}

async fn plan(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Plan>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(trips::plan(&st.records, &org, &p, &d.who).await?))
}

async fn trip(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    let t = must(&st.records, &org, "trips", &id).await?;
    Ok(Json(
        json!({ "trip": t.json(), "stops": trips::stops_of(&st.records, &org, &id).await? }),
    ))
}

async fn set_off(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        trips::set_off(&st.records, &org, &id, d.boss, &d.who)
            .await?
            .json(),
    ))
}

async fn cancel_trip(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        trips::cancel(&st.records, &org, &id, &d.who).await?.json(),
    ))
}

async fn stop(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, stop)): Path<(String, String, String)>,
    Json(s): Json<StopDone>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        trips::stop(&st.records, &org, &id, &stop, &s, d.boss, &d.who).await?,
    ))
}

#[derive(Deserialize)]
struct Duty {
    on: bool,
    #[serde(default)]
    lat: Option<f64>,
    #[serde(default)]
    lng: Option<f64>,
}

/// A worker or rider starts or ends their shift (and says where they are).
async fn duty(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Duty>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let me = find(&st.records, &org, "staff", json!({ "email": d.email })).await?;
    let me = me
        .into_iter()
        .next()
        .ok_or_else(|| invalid("on", "You are not in the list of workers and riders."))?;
    let after = patch(
        &st.records,
        &org,
        "staff",
        &me.id,
        &vals(json!({ "onDuty": b.on })),
        &d.who,
    )
    .await?;
    if let (Some(lat), Some(lng)) = (b.lat, b.lng) {
        trips::locate(&st.records, &org, &d.email, lat, lng).await?;
    }
    Ok(Json(after.json()))
}

async fn send(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Send>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        transfers::send(&st.records, &org, &s, &d.who).await?.json(),
    ))
}

async fn transfer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(transfers::page(&st.records, &org, &id).await?))
}

async fn receive(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(r): Json<Receive>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        transfers::receive(&st.records, &org, &id, &r, &d.who).await?,
    ))
}

async fn subscribe(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Subscribe>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(
        subs::subscribe(&st.records, &org, &s, &d.who).await?.json(),
    ))
}

async fn cancel_sub(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("cancel a package")?;
    Ok(Json(
        subs::cancel(&st.records, &org, &id, &d.who).await?.json(),
    ))
}

async fn run_wages(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Period>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("work out wages")?;
    Ok(Json(wages::run(&st.records, &org, &p, &d.who).await?))
}

async fn approve(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("approve wages")?;
    Ok(Json(
        wages::approve(&st.records, &org, &id, &d.who).await?.json(),
    ))
}

/// The signed-in worker or rider: their record, earnings and today's trip.
async fn me(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let staff = find(&st.records, &org, "staff", json!({ "email": d.email })).await?;
    let earned = wages::mine(&st.records, &org, &d.email).await?;
    let trip = trips::today_of(&st.records, &org, &d.email).await?;
    Ok(Json(json!({
        "staff": staff.first().map(|s| s.json()), "earned": earned, "boss": d.boss,
        "trip": trip.map(|(t, stops)| json!({ "trip": t.json(), "stops": stops })),
    })))
}

async fn care(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(c): Json<ai::Care>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(ai::care(&st.records, &org, &c, &d.email).await?))
}

async fn brief(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    Ok(Json(ai::brief(&st.records, &org, &d.email).await?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn handover_reads_its_flag() {
        let h: super::Handover = serde_json::from_str(r#"{"unpaidOk":true}"#).unwrap();
        assert!(h.unpaid_ok);
        let w: super::Why = serde_json::from_str("{}").unwrap();
        assert!(w.reason.is_empty());
    }
}
