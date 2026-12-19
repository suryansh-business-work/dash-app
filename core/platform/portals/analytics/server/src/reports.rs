//! Saved reports: a name, the dashboards in it, the days it covers and who gets it. It is made when somebody opens it,
//! so it always shows today's figures, and sent by hand or at the organization's send time: daily, weekly or on the
//! first of the month.

use crate::boards;
use crate::mails::{self, Cover, Every};
use crate::metrics::Viewer;
use crate::period::{PeriodQuery, iso};
use crate::readers;
use crate::routes::{self, manager, portal_link};
use crate::store;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::Database;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

pub const MODULE: &str = "reports";
/// The most people one report is sent to.
const MAX_RECIPIENTS: usize = 50;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/reports/{id}", get(view))
        .route("/o/{org}/analytics/reports/{id}/send", post(send))
}

/// How often a report goes out; None for one made only when it is opened.
pub fn every(report: &RecordView) -> Option<Every> {
    match boards::text(&report.values, "schedule").as_str() {
        "daily" => Some(Every::Day),
        "weekly" => Some(Every::Week),
        "monthly" => Some(Every::Month),
        _ => None,
    }
}

fn days_of(report: &RecordView) -> i64 {
    boards::text(&report.values, "days").parse().unwrap_or(30)
}

/// The email addresses on it, once each.
pub fn recipients(report: &RecordView) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let list = report.values.get("recipients").and_then(Value::as_array);
    for r in list.into_iter().flatten().filter_map(Value::as_str) {
        let r = r.trim().to_lowercase();
        if r.contains('@') && !out.contains(&r) {
            out.push(r);
        }
    }
    out.truncate(MAX_RECIPIENTS);
    out
}

pub async fn find(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such report."))
}

/// The report as it reads now: each of its dashboards over its days, against the days before. The ones this person
/// may not open are only named.
pub async fn make(
    db: &Database,
    org: &str,
    viewer: &Viewer,
    report: &RecordView,
) -> ApiResult<Value> {
    let rules = readers::rules_of(db, org).await?;
    let q = PeriodQuery {
        days: Some(days_of(report)),
        ..PeriodQuery::default()
    };
    let mut window = Value::Null;
    let (mut pages, mut closed) = (Vec::new(), Vec::new());
    for area in mails::pages_of(&report.values) {
        if !rules.open(viewer, &area) {
            closed.push(boards::area_label(&area).to_owned());
            continue;
        }
        let b = routes::board_of(db, org, &area, &q, None).await?;
        window = b["window"].clone();
        pages
            .push(json!({ "area": area, "label": boards::area_label(&area), "board": b["board"] }));
    }
    Ok(json!({
        "id": report.id, "name": boards::text(&report.values, "name"),
        "description": boards::text(&report.values, "description"),
        "madeAt": iso(store::now()), "window": window, "pages": pages, "closed": closed,
    }))
}

/// Queues the report for everybody on it; how many mails.
pub async fn deliver(
    records: &Records,
    org: &str,
    report: &RecordView,
    now: i64,
    link: &str,
) -> ApiResult<usize> {
    let to = recipients(report);
    if to.is_empty() {
        return Err(ApiError::bad_request(
            "This report has no email address to go to.",
        ));
    }
    let pages = mails::pages_of(&report.values);
    if pages.is_empty() {
        return Err(ApiError::bad_request(
            "Choose at least one dashboard for this report.",
        ));
    }
    let link = format!("{link}/reports");
    let name = boards::text(&report.values, "name");
    let subject = format!("Report: {name}");
    let cover = Cover {
        title: &name,
        name: "",
        about: &boards::text(&report.values, "description"),
        days: days_of(report),
        areas: &pages,
        summary: boards::flag(&report.values, "aiSummary"),
        open: &link,
        why: "You get this because you are on this report's list. An admin can change or stop it in Reports.",
    };
    let text = mails::write(records, org, &cover, now).await?;
    let source = format!("report:{}", report.id);
    for email in &to {
        mails::queue(records, org, (&subject, &text), email, &source).await?;
    }
    mails::sent(&records.db, org, &report.id, now).await?;
    Ok(to.len())
}

async fn view(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let viewer = Viewer::of(&user, &access);
    let report = find(&state.records, &org, &id).await?;
    Ok(Json(make(&state.records.db, &org, &viewer, &report).await?))
}

async fn send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    manager(&state, &headers, &org, "send reports").await?;
    let report = find(&state.records, &org, &id).await?;
    let link = portal_link(&state, &org);
    let sent = deliver(&state.records, &org, &report, store::now(), &link).await?;
    Ok((StatusCode::CREATED, Json(json!({ "sent": sent }))).into_response())
}
