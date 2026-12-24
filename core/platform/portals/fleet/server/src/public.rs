//! The tracking page of a delivery (`/t/{org}/{code}` in the web app), for whoever has its link: how it stands, who brings
//! it and where they are. It holds no address, no phone of a customer and no code.

use crate::jobs::{self, Stars};
use crate::kit::{Get, find, missing};
use crate::ride;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::config::portal_url;
use portal_engine::customer::open;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};

const LOOK: (&str, Limit) = ("fleet.look", Limit::per_minute(60, 6000));
const WRITE: (&str, Limit) = ("fleet.write", Limit::per_minute(10, 600));

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/fleet/{org}/track/{code}", get(track))
        .route("/public/fleet/{org}/track/{code}/rate", post(rate))
}

async fn by_code(records: &Records, org: &str, code: &str) -> ApiResult<RecordView> {
    let url = format!("{}/t/{org}/{code}", portal_url("fleet"));
    let found = find(records, org, "jobs", json!({ "trackUrl": url })).await?;
    found
        .into_iter()
        .next()
        .ok_or_else(|| missing("This delivery"))
}

pub async fn shown(records: &Records, org: &str, job: &RecordView) -> ApiResult<Value> {
    let stops = jobs::stops(records, org, &job.id).await?;
    let left: Vec<&RecordView> = stops
        .iter()
        .filter(|s| ["waiting", "arrived"].contains(&s.s("status")))
        .collect();
    let mut out = json!({
        "number": if job.s("reference").is_empty() { job.s("number") } else { job.s("reference") }, "status": job.s("status"), "dueAt": job.s("dueAt"),
        "closedAt": job.s("closedAt"), "drops": stops.iter().filter(|s| s.s("kind") == "drop").count(), "left": left.len(), "rated": job.f("rating") > 0.0,
        "rider": null,
    });
    let riding = ["assigned", "picked-up"].contains(&job.s("status"));
    if riding && let Some(r) = records.get(org, "riders", job.s("rider")).await? {
        let first = r.s("name").split(' ').next().unwrap_or_default();
        out["rider"] = json!({ "name": first, "phone": r.s("phone"), "vehicle": r.s("vehicle"), "rating": r.f("rating") });
        if job.s("status") == "picked-up" {
            out["rider"]["lat"] = json!(r.values.get("lat"));
            out["rider"]["lng"] = json!(r.values.get("lng"));
            out["rider"]["seenAt"] = json!(r.s("seenAt"));
            out["minutes"] = json!(ride::eta(&r, left.first().copied()));
            // One customer only: with more, each would see where the others live.
            if let [only] = left[..] {
                out["to"] = json!({ "lat": only.values.get("lat"), "lng": only.values.get("lng") });
            }
        }
    }
    Ok(out)
}

async fn track(State(st): St, h: HeaderMap, Path((org, code)): One) -> Answer {
    open(&st, &h, &org, LOOK).await?;
    let job = by_code(&st.records, &org, &code).await?;
    Ok(Json(shown(&st.records, &org, &job).await?))
}

async fn rate(State(st): St, h: HeaderMap, Path((org, code)): One, Json(s): Json<Stars>) -> Answer {
    open(&st, &h, &org, WRITE).await?;
    let job = by_code(&st.records, &org, &code).await?;
    jobs::rate(
        &st.records,
        &org,
        &job.id,
        &s,
        &Actor::person("customer@fleet"),
    )
    .await?;
    Ok(Json(json!({ "rated": true })))
}
