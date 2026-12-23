//! App pop-ups and in-app messages: which ones an app or site shows on a device, to whom, and what came of them.

use crate::api_audiences::{clock, members_of};
use crate::api_public::{client_ip, header_str, visitor_key};
use crate::common::{POPUP_SEEN, every, live, refuse, viewer};
use crate::engagement::customer;
use crate::rules::{self, Popup};
use crate::util::{DAY_MS, day_key, email_key, now_ms, parse_instant, percent, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

/// What each visitor did with each pop-up: one document for both, forgotten after `KEEP_DAYS`.
pub const PEOPLE: &str = "_popup_people";
const KEEP_DAYS: i64 = 400;
const PLATFORMS: [&str; 3] = ["web", "ios", "android"];
pub const DEVICES: [&str; 3] = ["phone", "tablet", "computer"];

/// What an app tells per client address and per organization (per minute).
const LIMIT: portal_engine::ratelimit::Limit =
    portal_engine::ratelimit::Limit::per_minute(60, 6000);

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/popups/{id}/report", get(report_route))
}

/// The routes an app or another site's pages call from the browser: CORS for any origin and no write guard (the
/// engine's `Extension::public_routes`). They take no session and only anonymous input, rate limited.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/p/{org}/popups", get(popups))
        .route("/p/{org}/popups/{id}/seen", post(seen))
        .route("/p/{org}/popups/{id}/events", post(event))
}

#[derive(Deserialize)]
struct PopupQuery {
    platform: Option<String>,
    visitor: Option<String>,
    device: Option<String>,
    /// Who is signed in to the app, with the signature its server made: needed for messages with an audience.
    #[serde(default)]
    email: String,
    #[serde(default)]
    signature: String,
}

/// The kind of device: what the app says, else what the browser's name tells; an app outside a browser is on a phone.
fn device_of(said: Option<&str>, platform: &str, headers: &HeaderMap) -> ApiResult<&'static str> {
    if let Some(said) = said.filter(|d| !d.is_empty()) {
        return DEVICES
            .into_iter()
            .find(|d| *d == said)
            .ok_or_else(|| ApiError::bad_request("device has to be phone, tablet or computer"));
    }
    let agent = crate::links::parse_agent(header_str(headers, "user-agent").unwrap_or_default());
    Ok(match agent.device {
        "mobile" => "phone",
        "tablet" => "tablet",
        _ if platform != "web" => "phone",
        _ => "computer",
    })
}

fn platform_of(said: Option<&str>) -> ApiResult<&'static str> {
    let said = said.unwrap_or("web");
    PLATFORMS
        .into_iter()
        .find(|p| *p == said)
        .ok_or_else(|| ApiError::bad_request("platform has to be web, ios or android"))
}

/// Whether a pop-up or in-app message shows on this platform and kind of device right now.
fn showing_now(v: &serde_json::Map<String, Value>, client: &str, device: &str, now: i64) -> bool {
    let at = |key: &str| text(v, key).and_then(|s| parse_instant(&s));
    let (kind, platform) = (text(v, "kind"), text(v, "platform"));
    let target = text(v, "device");
    rules::popup_shows(
        &Popup {
            kind: kind.as_deref().unwrap_or_default(),
            enabled: v.get("enabled") != Some(&Value::Bool(false)),
            start: at("startAt"),
            end: at("endAt"),
            platform: platform.as_deref().unwrap_or("all"),
            device: target.as_deref().unwrap_or("any"),
        },
        client,
        device,
        now,
    )
}

/// Whether the signed-in customer is in the audience of a message; nobody is in one that was deleted.
async fn in_audience(
    records: &Records,
    org: &str,
    audience: &str,
    person: Option<&str>,
) -> ApiResult<bool> {
    let Some(person) = person else {
        return Ok(false);
    };
    let Ok(list) = live(records, org, "audiences", audience).await else {
        return Ok(false);
    };
    Ok(members_of(records, org, &list, clock(None))
        .await?
        .iter()
        .any(|c| text(&c.values, "email").is_some_and(|e| email_key(&e) == person)))
}

fn card(org: &str, n: &RecordView) -> Value {
    let v = &n.values;
    json!({
        "id": n.id, "kind": text(v, "kind"), "title": text(v, "title"), "body": text(v, "body"),
        "image": v.get("image").filter(|i| i.is_object()).map(|_| format!("/api/p/{org}/popups/{}/image", n.id)),
        "ctaLabel": text(v, "ctaLabel"), "ctaUrl": text(v, "ctaUrl"), "linkUrl": text(v, "linkUrl"),
        "closeButton": v.get("closeButton") != Some(&Value::Bool(false)),
    })
}

/// Live pop-ups and in-app messages for one app open, newest first: the visitor sees one pop-up (the newest they
/// have not closed) and every in-app message.
async fn popups(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PopupQuery>,
) -> ApiResult<Json<Value>> {
    state.limiter.check(
        "marketing-popup-list",
        client_ip(&headers).as_deref(),
        &org,
        LIMIT,
    )?;
    let records = &state.records;
    let client = platform_of(q.platform.as_deref())?;
    let device = device_of(q.device.as_deref(), client, &headers)?;
    let person = if q.email.is_empty() {
        None
    } else {
        Some(customer(records, &org, &q.email, &q.signature).await?)
    };
    let closed: HashSet<String> = match visitor_key(q.visitor.as_deref()) {
        Some(v) => records
            .db
            .collection::<Document>(POPUP_SEEN)
            .find(doc! { "orgId": &org, "visitor": v })
            .await?
            .try_collect::<Vec<Document>>()
            .await?
            .iter()
            .filter_map(|d| d.get_str("popup").ok().map(str::to_owned))
            .collect(),
        None => HashSet::new(),
    };
    let now = now_ms();
    let mut showing: Vec<(i64, RecordView)> = Vec::new();
    for n in every(records, &org, "notifications").await? {
        let v = &n.values;
        let at = |key: &str| text(v, key).and_then(|s| parse_instant(&s));
        if !showing_now(v, client, device, now) || closed.contains(&n.id) {
            continue;
        }
        let audience = text(v, "audience");
        if let Some(a) = audience
            && !in_audience(records, &org, &a, person.as_deref()).await?
        {
            continue;
        }
        showing.push((at("startAt").unwrap_or(0), n));
    }
    showing.sort_by_key(|(start, _)| -start);
    let of = |kind: &'static str| {
        showing
            .iter()
            .filter(move |(_, n)| text(&n.values, "kind").as_deref() == Some(kind))
            .map(|(_, n)| card(&org, n))
    };
    let popup = of("popup").next();
    let messages: Vec<Value> = of("in-app").collect();
    Ok(Json(json!({ "popup": popup, "messages": messages })))
}

#[derive(Deserialize)]
struct SeenInput {
    visitor: String,
    /// "view", "click" or "close".
    #[serde(default)]
    kind: String,
    platform: Option<String>,
    device: Option<String>,
}

/// Notes what a visitor did. A pop-up closed once never shows again to the same visitor.
async fn note(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    id: &str,
    input: &SeenInput,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(headers);
    state
        .limiter
        .check("marketing-popup-seen", ip.as_deref(), org, LIMIT)?;
    let visitor = visitor_key(Some(&input.visitor)).ok_or_else(|| {
        ApiError::bad_request("visitor has to be 1 to 100 letters, digits, - or _")
    })?;
    let platform = platform_of(input.platform.as_deref())?;
    let device = device_of(input.device.as_deref(), platform, headers)?;
    let records = &state.records;
    // Only what is on show for this kind of device now: nothing is counted for a pop-up that is off, over or not yet.
    let there = live(records, org, "notifications", id)
        .await
        .is_ok_and(|n| showing_now(&n.values, platform, device, now_ms()));
    if !there {
        return Err(ApiError::not_found("This pop-up does not exist."));
    }
    let (count, first) = match input.kind.as_str() {
        "view" => ("views", "viewedAt"),
        "click" => ("clicks", "clickedAt"),
        "close" => ("closes", "closedAt"),
        _ => {
            return Err(ApiError::bad_request("kind has to be view, click or close"));
        }
    };
    let now = now_ms();
    let key = format!("{org}:{id}:{visitor}");
    let people = records.db.collection::<Document>(PEOPLE);
    let forget = DateTime::from_millis(now + KEEP_DAYS * DAY_MS);
    people
        .update_one(
            doc! { "_id": &key },
            doc! {
                "$setOnInsert": { "orgId": org, "popup": id, "platform": platform, "device": device, "at": now, "expireAt": forget },
                "$inc": { count: 1_i64 }, "$min": { first: now },
            },
        )
        .upsert(true)
        .await?;
    if input.kind == "close" {
        records
            .db
            .collection::<Document>(POPUP_SEEN)
            .update_one(
                doc! { "_id": &key },
                doc! { "$setOnInsert": { "orgId": org, "popup": id, "visitor": &visitor, "at": now, "expireAt": forget } },
            )
            .upsert(true)
            .await?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn event(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<SeenInput>,
) -> ApiResult<Json<Value>> {
    note(&state, &headers, &org, &id, &input).await
}

/// "Closed", the way apps said it before there were events.
async fn seen(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(mut input): Json<SeenInput>,
) -> ApiResult<Json<Value>> {
    "close".clone_into(&mut input.kind);
    note(&state, &headers, &org, &id, &input).await
}

/// How many people saw, pressed and closed a pop-up, for each value of `by` (a constant: all of them together).
async fn tally(records: &Records, org: &str, id: &str, by: Value) -> ApiResult<Vec<Value>> {
    let did =
        |key: &str| doc! { "$sum": { "$cond": [{ "$gt": [format!("${key}"), 0] }, 1_i64, 0_i64] } };
    let by = mongodb::bson::to_bson(&by).map_err(|e| ApiError::internal(&e))?;
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(PEOPLE)
        .aggregate([
            doc! { "$match": { "orgId": org, "popup": id } },
            doc! { "$group": {
                "_id": by, "people": { "$sum": 1_i64 }, "shown": { "$sum": { "$ifNull": ["$views", 0_i64] } },
                "clicked": did("clicks"), "closed": did("closes"),
            } },
            doc! { "$sort": { "_id": 1 } },
        ])
        .await?
        .try_collect()
        .await?;
    let n = |d: &Document, key: &str| d.get_i64(key).unwrap_or_default();
    Ok(rows
        .iter()
        .map(|d| {
            let people = n(d, "people");
            let (clicked, closed) = (n(d, "clicked"), n(d, "closed"));
            json!({
                "key": d.get_str("_id").unwrap_or_default(), "people": people, "shown": n(d, "shown"),
                "clicked": clicked, "closed": closed,
                "clickRate": percent(clicked, people), "closeRate": percent(closed, people),
            })
        })
        .collect())
}

/// What came of a pop-up or in-app message: all together, per platform, per device and for the last 30 days it was
/// first seen on (UTC).
pub async fn report(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let n = live(records, org, "notifications", id).await?;
    if text(&n.values, "kind").as_deref() == Some("push") {
        return Err(refuse(
            "A push notification has its own figures in Customer inbox.",
        ));
    }
    let all = tally(records, org, id, json!("all")).await?;
    let day = json!({ "$dateToString": { "date": { "$toDate": "$at" }, "format": "%Y-%m-%d" } });
    let since = day_key(now_ms() - 29 * DAY_MS, 0);
    let days: Vec<Value> = tally(records, org, id, day)
        .await?
        .into_iter()
        .filter(|d| d["key"].as_str().is_some_and(|k| k >= since.as_str()))
        .collect();
    Ok(json!({
        "id": n.id, "title": text(&n.values, "title"),
        "total": all.into_iter().next(), "days": days,
        "platforms": tally(records, org, id, json!("$platform")).await?,
        "devices": tally(records, org, id, json!("$device")).await?,
    }))
}

async fn report_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(report(&st.records, &org, &id).await?))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PopupId {
    /// A `notifications` record of kind "popup" or "in-app".
    id: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![McpTool::read(
        "get_popup_report",
        "How many people saw, pressed and closed an app pop-up or in-app message, by platform, device and day.",
        |c: ToolCall, a: PopupId| async move { report(&c.state.records, &c.org, &a.id).await },
    )]
}
