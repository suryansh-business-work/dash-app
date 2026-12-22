//! Social work: the publishing calendar (and moving posts on it), approvals, and the social inbox.

use crate::asks::{self, Ask};
use crate::common::{RUNS, conflict, every, live, manager, refuse, save, viewer};
use crate::rules::{self, Move};
use crate::social_campaigns::held;
use crate::util::{DAY_MS, day_key, day_start, instant, now_ms, parse_instant, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/calendar", get(calendar))
        .route("/o/{org}/calendar/posts/{id}/move", post(move_post))
        .route("/o/{org}/posts/{id}/submit", post(submit))
        .route("/o/{org}/approvals/summary", get(approvals_summary))
        .route("/o/{org}/approvals/{id}/decide", post(decide))
        .route("/o/{org}/inbox/summary", get(inbox_summary))
        .route("/o/{org}/notifications/check", post(check_message))
}

#[derive(Deserialize)]
struct RangeQuery {
    from: String,
    to: String,
    tz: Option<i64>,
}

fn in_range(day: &str, from: &str, to: &str) -> bool {
    from <= day && day <= to
}

/// Everything planned or posted between two days: posts, content, campaigns and app messages.
async fn calendar(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<RangeQuery>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    crate::analytics::window(&q.from, &q.to).map_err(refuse)?;
    let tz = q.tz.unwrap_or(330);
    let records = &state.records;
    let mut items = Vec::new();
    for p in every(records, &org, "posts").await? {
        let status = text(&p.values, "status").unwrap_or_default();
        let at = text(&p.values, "publishedAt")
            .filter(|_| status == "published")
            .or_else(|| text(&p.values, "scheduledAt"));
        let Some(ms) = at.as_deref().and_then(parse_instant) else {
            continue;
        };
        let day = day_key(ms, tz);
        if in_range(&day, &q.from, &q.to) {
            items.push(json!({
                "id": p.id, "module": "posts", "title": text(&p.values, "title"), "at": instant(ms), "day": day,
                "labels": crate::util::list(&p.values, "labels"), "status": status, "network": text(&p.values, "network"), "movable": rules::movable(&status),
            }));
        }
    }
    for c in every(records, &org, "content").await? {
        let Some(day) = text(&c.values, "publishDate") else {
            continue;
        };
        if in_range(&day, &q.from, &q.to) {
            items.push(json!({ "id": c.id, "module": "content", "title": text(&c.values, "title"), "day": day, "status": text(&c.values, "status"), "network": text(&c.values, "channel"), "movable": false }));
        }
    }
    for c in every(records, &org, "campaigns").await? {
        let Some(start) = text(&c.values, "startDate") else {
            continue;
        };
        let end = text(&c.values, "endDate").unwrap_or_else(|| start.clone());
        if start <= q.to && end >= q.from {
            items.push(json!({ "id": c.id, "module": "campaigns", "title": text(&c.values, "name"), "day": start, "endDay": end, "status": text(&c.values, "status"), "movable": false }));
        }
    }
    for n in every(records, &org, "notifications").await? {
        let Some(ms) = text(&n.values, "startAt")
            .as_deref()
            .and_then(parse_instant)
        else {
            continue;
        };
        let day = day_key(ms, tz);
        if in_range(&day, &q.from, &q.to) {
            items.push(json!({ "id": n.id, "module": "notifications", "title": text(&n.values, "title"), "at": instant(ms), "day": day, "status": text(&n.values, "status"), "movable": false }));
        }
    }
    items.sort_by(|a, b| {
        (a["day"].as_str(), a["at"].as_str()).cmp(&(b["day"].as_str(), b["at"].as_str()))
    });
    let accounts = every(records, &org, "channels")
        .await?
        .iter()
        .filter(|c| {
            text(&c.values, "network").is_some()
                && text(&c.values, "status").as_deref() == Some("connected")
        })
        .count();
    Ok(Json(
        json!({ "items": items, "connectedAccounts": accounts }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveInput {
    /// A new time.
    to: Option<String>,
    /// Another day, keeping the time.
    day: Option<String>,
    /// A shift.
    amount: Option<i64>,
    unit: Option<String>,
    tz: Option<i64>,
}

async fn move_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<MoveInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let post = live(&state.records, &org, "posts", &id).await?;
    held(&state.records, &org, &post.values).await?;
    let status = text(&post.values, "status").unwrap_or_default();
    let current = text(&post.values, "scheduledAt")
        .as_deref()
        .and_then(parse_instant);
    let tz = input.tz.unwrap_or(330);
    let how = if let Some(to) = &input.to {
        Move::To(parse_instant(to).ok_or_else(|| refuse("Pick a time in the future."))?)
    } else if let Some(day) = &input.day {
        let target = day_start(day, tz).ok_or_else(|| refuse("Pick a day."))?;
        let at = match current {
            Some(c) => rules::move_to_day(c, day_start(&day_key(c, tz), tz).unwrap_or(c), target),
            // No time yet: ten in the morning that day.
            None => target + 10 * 3_600_000,
        };
        Move::To(at)
    } else {
        Move::By(
            input.amount.unwrap_or(0),
            input.unit.clone().unwrap_or_default(),
        )
    };
    let at = rules::reschedule(&status, current, &how, now_ms(), who.manager).map_err(refuse)?;
    let mut set = Map::new();
    set.insert("scheduledAt".into(), json!(instant(at)));
    let post = save(&state.records, &org, "posts", &post, set, &who.email).await?;
    Ok(Json(json!({ "post": post.json() })))
}

#[derive(Deserialize, Default)]
struct SubmitInput {
    reviewer: Option<String>,
    note: Option<String>,
}

/// Sends a draft post for approval.
async fn submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<SubmitInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let post = live(records, &org, "posts", &id).await?;
    let (post, approval) =
        ask_approval(records, &org, post, input.reviewer, input.note, &who.email).await?;
    Ok(Json(
        json!({ "post": post.json(), "approval": approval.json() }),
    ))
}

/// Puts a draft post in the approval queue.
pub async fn ask_approval(
    records: &Records,
    org: &str,
    post: RecordView,
    reviewer: Option<String>,
    note: Option<String>,
    by: &str,
) -> ApiResult<(RecordView, RecordView)> {
    if text(&post.values, "status").as_deref() != Some("draft") {
        return Err(conflict("Only a draft can be sent for approval."));
    }
    held(records, org, &post.values).await?;
    let mut set = Map::new();
    set.insert("status".into(), json!("pending-approval"));
    let post = save(records, org, "posts", &post, set, by).await?;
    let title = text(&post.values, "title").unwrap_or_default();
    let ask = Ask {
        kind: "post",
        title: format!("Post: {title}"),
        reviewer: &reviewer.unwrap_or_default(),
        details: note.unwrap_or_default(),
        about: vec![("post", post.id.clone())],
    };
    let approval = asks::open(records, org, ask, by).await?;
    Ok((post, approval))
}

#[derive(Deserialize)]
struct DecideInput {
    decision: String,
    #[serde(default)]
    note: String,
}

async fn decide(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<DecideInput>,
) -> ApiResult<Json<Value>> {
    let who = manager(&state, &headers, &org).await?;
    let origin = &state.cfg.public_origin;
    Ok(Json(
        settle(
            &state.records,
            &org,
            origin,
            &id,
            &input.decision,
            &input.note,
            &who.email,
        )
        .await?,
    ))
}

/// Approves, rejects or asks for changes. A post it is about moves on (scheduled or queued) or back to draft; a
/// campaign launches or can be edited again; an answer or website campaign does what `asks` says. When the request
/// names a reviewer, only that person decides it.
pub async fn settle(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    decision: &str,
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    let a = live(records, org, "approvals", id).await?;
    if let Some(reviewer) = text(&a.values, "reviewer")
        && !reviewer.eq_ignore_ascii_case(by.trim())
    {
        return Err(ApiError::forbidden(format!(
            "Only {reviewer} decides this request."
        )));
    }
    settled(records, org, origin, a, decision, note, by).await
}

/// The decision itself, for whoever may make it: the reviewer, or whoever asked and takes the request back.
pub async fn settled(
    records: &Records,
    org: &str,
    origin: &str,
    a: RecordView,
    decision: &str,
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    let id = a.id.clone();
    let id = id.as_str();
    let status = text(&a.values, "status").unwrap_or_default();
    let next = rules::decide(&status, decision, note).map_err(refuse)?;
    // The campaign first: if it cannot launch any more, the approval stays open and says why.
    let campaign = match text(&a.values, "campaign") {
        Some(c) => crate::api_campaigns::decided(records, org, origin, &c, next, by).await?,
        None => Value::Null,
    };
    let work = asks::carry_out(records, org, &a, next, note, by).await?;
    // Launching closes the approval already; take the record as it is now.
    let a = live(records, org, "approvals", id).await?;
    let set = asks::said(next, note, by);
    let a = save(records, org, "approvals", &a, set, by).await?;
    let mut post_json = Value::Null;
    if let Some(pid) = text(&a.values, "post")
        && let Ok(post) = live(records, org, "posts", &pid).await
        && text(&post.values, "status").as_deref() == Some("pending-approval")
    {
        let has_time = text(&post.values, "scheduledAt")
            .as_deref()
            .and_then(parse_instant)
            .is_some_and(|t| t > now_ms());
        let mut set = Map::new();
        let mut goes = rules::post_after_decision(next, has_time);
        if goes == "queued" && crate::api_planner::publishing(records, org).await?.paused {
            // It goes out when publishing is on again.
            goes = "scheduled";
            set.insert("scheduledAt".into(), json!(instant(now_ms())));
        }
        set.insert("status".into(), json!(goes));
        post_json = save(records, org, "posts", &post, set, by).await?.json();
    }
    Ok(json!({ "approval": a.json(), "post": post_json, "campaign": campaign, "work": work }))
}

async fn approvals_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let now = now_ms();
    let approvals = every(records, &org, "approvals").await?;
    let awaiting = approvals
        .iter()
        .filter(|a| text(&a.values, "status").as_deref() == Some("pending"))
        .count();
    let hours: Vec<f64> = approvals
        .iter()
        .filter_map(|a| {
            let decided = text(&a.values, "decidedAt")
                .as_deref()
                .and_then(parse_instant)?;
            let asked = parse_instant(&a.created_at)?;
            Some(rules::hours_between(asked, decided))
        })
        .collect();
    let running = every(records, &org, "posts")
        .await?
        .iter()
        .filter(|p| text(&p.values, "status").as_deref() == Some("queued"))
        .count();
    let failed = records
        .db
        .collection::<Document>(RUNS)
        .count_documents(
            doc! { "orgId": &org, "status": "failed", "startedAt": { "$gte": now - 7 * DAY_MS } },
        )
        .await?;
    Ok(Json(json!({
        "awaiting": awaiting, "runningNow": running, "failedThisWeek": failed,
        "medianDecisionHours": if hours.is_empty() { Value::Null } else { json!(crate::util::round1(crate::util::median(&hours))) },
    })))
}

/// The checks of a pop-up or in-app message before it is saved (the engine checks types and patterns).
pub fn message_problems(v: &Map<String, Value>) -> Vec<(&'static str, &'static str)> {
    let kind = text(v, "kind").unwrap_or_default();
    let mut out = Vec::new();
    if text(v, "audience").is_none() && kind == "push" {
        out.push(("audience", "Pick an audience list"));
    }
    if text(v, "body").is_none_or(|b| b.chars().count() < 5) && kind != "popup" {
        out.push(("body", "Message must be at least 5 characters"));
    }
    if kind == "popup" || kind == "in-app" {
        if kind == "popup" && !v.get("image").is_some_and(Value::is_object) {
            out.push(("image", "Upload the popup image"));
        }
        let at = |k: &str| text(v, k).as_deref().and_then(parse_instant);
        out.extend(rules::check_popup(
            at("startAt"),
            at("endAt"),
            text(v, "ctaLabel").as_deref(),
            text(v, "ctaUrl").as_deref(),
        ));
    }
    out
}

async fn check_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(values): Json<Map<String, Value>>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let problems = message_problems(&values);
    if !problems.is_empty() {
        return Err(crate::common::fields(&problems));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Open, flagged, unassigned and mine, counted over open items only.
pub fn inbox_counts(items: &[RecordView], me: &str) -> Value {
    let open: Vec<&RecordView> = items
        .iter()
        .filter(|i| text(&i.values, "status").as_deref() == Some("open"))
        .collect();
    let flagged = open
        .iter()
        .filter(|i| i.values.get("flagged") == Some(&Value::Bool(true)))
        .count();
    let unassigned = open
        .iter()
        .filter(|i| text(&i.values, "assignee").is_none())
        .count();
    let mine = open
        .iter()
        .filter(|i| text(&i.values, "assignee").is_some_and(|a| a.eq_ignore_ascii_case(me)))
        .count();
    json!({ "open": open.len(), "flagged": flagged, "unassigned": unassigned, "mine": mine })
}

async fn inbox_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let items = every(&state.records, &org, "inbox").await?;
    Ok(Json(inbox_counts(&items, &who.email)))
}

/// The longest reply each network takes.
pub fn reply_limit(network: &str) -> (usize, &'static str) {
    match network {
        "instagram" => (2200, "Instagram"),
        "facebook" => (8000, "Facebook"),
        "threads" => (500, "Threads"),
        "youtube" => (10000, "YouTube"),
        "linkedin" => (1250, "LinkedIn"),
        "x" => (280, "X"),
        _ => (2200, "this network"),
    }
}

pub fn check_reply(network: &str, reply: &str) -> Result<(), String> {
    if reply.trim().is_empty() {
        return Err("Write the reply first.".into());
    }
    let (max, name) = reply_limit(network);
    if reply.trim().chars().count() > max {
        return Err(format!("A reply on {name} is at most {max} characters."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(status: &str, assignee: Option<&str>, flagged: bool) -> RecordView {
        let mut values = Map::new();
        values.insert("status".into(), json!(status));
        if let Some(a) = assignee {
            values.insert("assignee".into(), json!(a));
        }
        values.insert("flagged".into(), json!(flagged));
        RecordView::from_doc(
            &doc! { "_id": "x", "values": mongodb::bson::to_bson(&values).unwrap() },
        )
    }

    #[test]
    fn counts_the_inbox_over_open_items() {
        let items = vec![
            item("open", Some("me@example.com"), false),
            item("open", Some("other@example.com"), true),
            item("open", None, true),
            item("spam", None, true),
        ];
        assert_eq!(
            inbox_counts(&items, "me@example.com"),
            json!({ "open": 3, "flagged": 2, "unassigned": 1, "mine": 1 })
        );
    }

    #[test]
    fn checks_app_messages() {
        let v = |j: Value| j.as_object().unwrap().clone();
        let popup = v(
            json!({ "kind": "popup", "title": "Sale", "startAt": "2026-12-01T00:00:00Z", "endAt": "2026-11-01T00:00:00Z", "ctaLabel": "Shop" }),
        );
        assert_eq!(
            message_problems(&popup),
            vec![
                ("image", "Upload the popup image"),
                ("endAt", "End date must be after the start date"),
                ("ctaUrl", "Give the button a link")
            ]
        );
        let push = v(json!({ "kind": "push", "body": "Hey" }));
        assert_eq!(
            message_problems(&push),
            vec![
                ("audience", "Pick an audience list"),
                ("body", "Message must be at least 5 characters")
            ]
        );
        let ok = v(
            json!({ "kind": "in-app", "body": "Welcome back", "startAt": "2026-12-01T00:00:00Z" }),
        );
        assert!(message_problems(&ok).is_empty());
    }

    #[test]
    fn keeps_replies_within_each_network() {
        assert_eq!(
            check_reply("x", "   "),
            Err("Write the reply first.".into())
        );
        assert_eq!(
            check_reply("x", &"a".repeat(281)),
            Err("A reply on X is at most 280 characters.".into())
        );
        assert!(check_reply("x", &"a".repeat(280)).is_ok());
        assert!(check_reply("instagram", &"a".repeat(2200)).is_ok());
        assert_eq!(
            check_reply("threads", &"a".repeat(501)),
            Err("A reply on Threads is at most 500 characters.".into())
        );
    }
}
