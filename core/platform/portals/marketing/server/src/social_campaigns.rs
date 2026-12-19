//! Social campaigns: several posts of the planner written as one piece of work, checked and launched together, with
//! their results added up. A campaign of this kind is a `campaigns` record with the channel `social`; its posts are
//! `posts` records that name it, and go out the way every post does.

use crate::api_planner::{RESULTS, free_for, publishing};
use crate::asks::{self, Ask};
use crate::campaign_engine::{ACTOR, set};
use crate::common::{Viewer, conflict, fields, live, picked, refuse, save, viewer};
use crate::planner;
use crate::util::{instant, int, now_ms, parse_instant, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const CHANNEL: &str = "social";
const PENDING: &str = "pending-approval";
/// Statuses of posts that still have something in front of them.
const OPEN: [&str; 4] = ["draft", PENDING, "scheduled", "queued"];
/// Posts one campaign plans or takes in at once.
const MOST: usize = 100;
const FIGURES: [&str; 4] = ["likes", "comments", "shares", "views"];
const NONE: &str = "Add at least one post that did not go out yet.";

pub fn is_social(c: &RecordView) -> bool {
    text(&c.values, "channel").as_deref() == Some(CHANNEL)
}

fn status_of(r: &RecordView) -> String {
    text(&r.values, "status").unwrap_or_default()
}

fn has(r: &RecordView, any: &[&str]) -> bool {
    any.contains(&status_of(r).as_str())
}

fn time_of(p: &RecordView) -> Option<i64> {
    text(&p.values, "scheduledAt")
        .as_deref()
        .and_then(parse_instant)
}

async fn social(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    let c = live(records, org, "campaigns", id).await?;
    if is_social(&c) {
        Ok(c)
    } else {
        Err(ApiError::not_found("That is not a social campaign."))
    }
}

/// Posts stay as they are while their campaign waits for approval: they are what somebody says yes to.
pub async fn held(records: &Records, org: &str, post: &Map<String, Value>) -> ApiResult<()> {
    let Some(id) = text(post, "campaign") else {
        return Ok(());
    };
    let c = records.get(org, "campaigns", &id).await?;
    if c.is_some_and(|c| c.deleted_at.is_none() && is_social(&c) && has(&c, &[PENDING])) {
        return Err(asks::waits());
    }
    Ok(())
}

/// The campaign's posts in the order they go out; those without a time come last, as they were written.
async fn posts_of(records: &Records, org: &str, id: &str) -> ApiResult<Vec<RecordView>> {
    let mine = set(vec![("campaign", json!(id))]);
    let mut posts = records.all(org, "posts", &mine).await?;
    posts.sort_by_key(|p| (time_of(p).unwrap_or(i64::MAX), p.created_at.clone()));
    Ok(posts)
}

/// What keeps a post from going out with the campaign. With `late`, one whose time has passed goes out at once.
fn wrong(p: &RecordView, now: i64, late: bool) -> Vec<String> {
    if has(p, &[PENDING]) {
        return vec!["It waits for approval of its own".into()];
    }
    if !has(p, &["draft"]) {
        return Vec::new();
    }
    let mut out: Vec<String> = planner::problems(&p.values)
        .into_iter()
        .map(|(_, m)| m)
        .collect();
    if !late && time_of(p).is_some_and(|t| t <= now) {
        out.push("Its time has passed".into());
    }
    out
}

fn network(p: &RecordView) -> String {
    let id = text(&p.values, "network").unwrap_or_default();
    planner::rule(&id).map_or(id, |r| r.name.to_owned())
}

/// The drafts that go out next, when nothing is wrong with any of them.
async fn ready(
    records: &Records,
    org: &str,
    id: &str,
    late: bool,
    now: i64,
) -> ApiResult<Vec<RecordView>> {
    let posts = posts_of(records, org, id).await?;
    let mut problems: Vec<(String, String)> = Vec::new();
    for p in &posts {
        let why = wrong(p, now, late);
        if !why.is_empty() {
            let title = text(&p.values, "title").unwrap_or_default();
            let said = format!("{title} ({}): {}", network(p), why.join(", "));
            problems.push((p.id.clone(), said));
        }
    }
    if !problems.is_empty() {
        let said: Vec<(&str, &str)> = problems.iter().map(|(k, m)| (&**k, &**m)).collect();
        return Err(fields(&said));
    }
    Ok(posts.into_iter().filter(|p| has(p, &["draft"])).collect())
}

/// Puts the drafts on their way: at their time, or now without one.
async fn go(
    records: &Records,
    org: &str,
    c: &RecordView,
    drafts: &[RecordView],
    by: &str,
) -> ApiResult<Value> {
    let now = now_ms();
    let next = |p: &RecordView| match time_of(p) {
        Some(t) if t > now => "scheduled",
        _ => "queued",
    };
    let stop = publishing(records, org).await?;
    if stop.paused && drafts.iter().any(|p| next(p) == "queued") {
        return Err(conflict(format!("Publishing is stopped: {}", stop.reason)));
    }
    let mut change = set(vec![("status", json!("active")), ("error", Value::Null)]);
    if text(&c.values, "launchedAt").is_none() {
        change.insert("launchedAt".into(), json!(instant(now)));
        change.insert("launchedBy".into(), json!(by));
    }
    // The campaign first: of two people who launch it, one is told that it changed.
    let c = save(records, org, "campaigns", c, change, by).await?;
    let about = ("campaign", c.id.as_str());
    asks::close(records, org, about, "approved", "Launched", by).await?;
    for p in drafts {
        let change = set(vec![("status", json!(next(p))), ("error", Value::Null)]);
        save(records, org, "posts", p, change, by).await?;
    }
    Ok(json!({ "campaign": c.json(), "posts": drafts.len() }))
}

/// Launch (again, for posts added later), pause, resume, cancel, try failed posts again, or take back from approval.
pub async fn act(
    records: &Records,
    org: &str,
    c: &RecordView,
    action: &str,
    by: &str,
) -> ApiResult<Value> {
    let launched = text(&c.values, "launchedAt").is_some();
    let next = match action {
        "launch" => {
            if launched && has(c, &["paused", "cancelled"]) {
                return Err(conflict(
                    "Resume this campaign, or duplicate it when it was cancelled.",
                ));
            }
            // Whoever says yes a little late does not have to ask for new times.
            let drafts = ready(records, org, &c.id, has(c, &[PENDING]), now_ms()).await?;
            if drafts.is_empty() {
                return Err(refuse(NONE));
            }
            return go(records, org, c, &drafts, by).await;
        }
        "withdraw" => {
            if !has(c, &[PENDING]) {
                return Err(conflict("This campaign does not wait for approval."));
            }
            let about = ("campaign", c.id.as_str());
            asks::close(records, org, about, "rejected", "Taken back", by).await?;
            "planned"
        }
        _ if !launched => {
            return Err(conflict("This campaign was not launched yet."));
        }
        "pause" => {
            if !has(c, &["active"]) {
                return Err(conflict("Only a running campaign can pause."));
            }
            "paused"
        }
        "resume" => {
            if !has(c, &["paused"]) {
                return Err(conflict("This campaign is not paused."));
            }
            let drafts = ready(records, org, &c.id, false, now_ms()).await?;
            return go(records, org, c, &drafts, by).await;
        }
        "cancel" => {
            if !has(c, &["active", "paused"]) {
                return Err(conflict("This campaign is over already."));
            }
            "cancelled"
        }
        "retry" => return retry(records, org, c, by).await,
        _ => return Err(ApiError::not_found("There is no such action.")),
    };
    let change = set(vec![("status", json!(next))]);
    let c = save(records, org, "campaigns", c, change, by).await?;
    if action != "withdraw" {
        // What did not go out yet is a draft again and keeps its time; what is on its way goes on.
        for p in posts_of(records, org, &c.id).await? {
            if has(&p, &["scheduled"]) {
                let draft = set(vec![("status", json!("draft"))]);
                save(records, org, "posts", &p, draft, by).await?;
            }
        }
    }
    Ok(json!({ "campaign": c.json() }))
}

/// The failed posts go out again.
async fn retry(records: &Records, org: &str, c: &RecordView, by: &str) -> ApiResult<Value> {
    if has(c, &["paused", "cancelled"]) {
        return Err(conflict("This campaign does not run."));
    }
    let mut failed = posts_of(records, org, &c.id).await?;
    failed.retain(|p| has(p, &["failed"]));
    if failed.is_empty() {
        return Err(refuse("No post failed, so there is nothing to try again."));
    }
    let who = Viewer {
        email: by.to_owned(),
        manager: true,
    };
    for p in &failed {
        crate::api_planner::act(records, org, &p.id, "publish", &who).await?;
    }
    let change = set(vec![("status", json!("active")), ("error", Value::Null)]);
    let c = save(records, org, "campaigns", c, change, by).await?;
    Ok(json!({ "campaign": c.json(), "retried": failed.len() }))
}

/// Sends the campaign with all its posts to the approval queue; approving it launches it.
pub async fn submit(
    records: &Records,
    org: &str,
    c: &RecordView,
    by: &str,
    reviewer: &str,
    note: &str,
) -> ApiResult<Value> {
    if text(&c.values, "launchedAt").is_some() || !has(c, &["planned"]) {
        return Err(conflict(
            "Only a planned campaign can be sent for approval.",
        ));
    }
    let drafts = ready(records, org, &c.id, false, now_ms()).await?;
    if drafts.is_empty() {
        return Err(refuse(NONE));
    }
    let name = text(&c.values, "name").unwrap_or_default();
    let mut on: Vec<String> = drafts.iter().map(network).collect();
    on.sort();
    on.dedup();
    let many = if drafts.len() == 1 { "post" } else { "posts" };
    let ask = Ask {
        kind: "campaign",
        title: format!("Social campaign: {name}"),
        reviewer,
        details: format!("{} {many} on {}. {note}", drafts.len(), on.join(", ")),
        about: vec![("campaign", c.id.clone())],
    };
    let approval = asks::open(records, org, ask, by).await?;
    let wait = set(vec![("status", json!(PENDING))]);
    let c = save(records, org, "campaigns", c, wait, by).await?;
    Ok(json!({ "campaign": c.json(), "approval": approval.json() }))
}

/// A planned copy with a draft of every post, without times and results.
pub async fn duplicate(records: &Records, org: &str, c: &RecordView, by: &str) -> ApiResult<Value> {
    let actor = Actor::person(by);
    let mut values: Map<String, Value> = ["channel", "goal", "budget", "owner"]
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), c.values.get(*k)?.clone())))
        .collect();
    let name = text(&c.values, "name").unwrap_or_default();
    let name: String = name.chars().take(490).collect();
    values.insert("name".into(), json!(format!("{name} (copy)")));
    values.insert("status".into(), json!("planned"));
    let copy = records
        .create(org, "campaigns", &values, None, &actor)
        .await?;
    for p in posts_of(records, org, &c.id).await? {
        let mut v = p.values;
        v.retain(|k, _| !RESULTS.contains(&k.as_str()));
        v.insert("status".into(), json!("draft"));
        v.insert("campaign".into(), json!(copy.id));
        records.create(org, "posts", &v, None, &actor).await?;
    }
    Ok(json!({ "campaign": copy.json() }))
}

/// Campaigns with nothing left to go out are done.
pub async fn finish(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let running = set(vec![
        ("channel", json!(CHANNEL)),
        ("status", json!("active")),
    ]);
    for c in records.all(org, "campaigns", &running).await? {
        // One without a launch is kept by hand.
        if text(&c.values, "launchedAt").is_none() {
            continue;
        }
        let posts = posts_of(records, org, &c.id).await?;
        if posts.iter().any(|p| has(p, &OPEN)) {
            continue;
        }
        let failed: Vec<&RecordView> = posts.iter().filter(|p| has(p, &["failed"])).collect();
        let error = failed.first().map(|p| {
            let why = text(&p.values, "error").unwrap_or_else(|| "No reason given".into());
            let said = format!(
                "{} of {} posts did not go out: {why}",
                failed.len(),
                posts.len()
            );
            said.chars().take(400).collect::<String>()
        });
        let all = failed.len() == posts.len() && error.is_some();
        let change = set(vec![
            ("status", json!(if all { "failed" } else { "completed" })),
            ("error", json!(error)),
            ("sentAt", json!(instant(now))),
        ]);
        save(records, org, "campaigns", &c, change, ACTOR).await?;
    }
    Ok(())
}

// ---- The page ----

/// Posts by where they are, and what the networks count for them. A figure no network gave is null, not zero.
fn figures(posts: &[&RecordView]) -> Map<String, Value> {
    let count = |any: &[&str]| json!(posts.iter().filter(|p| has(p, any)).count());
    let mut out = set(vec![
        ("posts", json!(posts.len())),
        ("published", count(&["published"])),
        ("waiting", count(&OPEN)),
        ("failed", count(&["failed"])),
    ]);
    for k in FIGURES {
        let known: Vec<i64> = posts.iter().filter_map(|p| int(&p.values, k)).collect();
        let sum = (!known.is_empty()).then(|| known.iter().sum::<i64>());
        out.insert(k.into(), json!(sum));
    }
    out
}

/// The campaign with its posts and what each still needs, its figures, also by network, its short links and approvals.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let c = social(records, org, id).await?;
    let now = now_ms();
    let posts = posts_of(records, org, id).await?;
    let mut by_network: BTreeMap<String, Vec<&RecordView>> = BTreeMap::new();
    for p in &posts {
        let n = text(&p.values, "network").unwrap_or_default();
        by_network.entry(n).or_default().push(p);
    }
    let networks: Vec<Value> = by_network
        .into_iter()
        .map(|(n, own)| {
            let mut f = figures(&own);
            f.insert("network".into(), json!(n));
            json!(f)
        })
        .collect();
    let rows: Vec<Value> = posts
        .iter()
        .map(|p| {
            let mut j = p.json();
            j["problems"] = json!(wrong(p, now, false));
            j
        })
        .collect();
    let of_it = set(vec![("campaign", json!(id))]);
    let links: Vec<Value> = records
        .all(org, "links", &of_it)
        .await?
        .iter()
        .map(|l| {
            json!({ "id": l.id, "label": text(&l.values, "label"), "code": text(&l.values, "code"), "clicks": int(&l.values, "clicks").unwrap_or(0) })
        })
        .collect();
    let approvals = records.all(org, "approvals", &of_it).await?;
    let all: Vec<&RecordView> = posts.iter().collect();
    Ok(json!({
        "campaign": c.json(), "posts": rows, "figures": figures(&all), "networks": networks, "links": links,
        "approvals": approvals.iter().map(RecordView::json).collect::<Vec<_>>(),
    }))
}

/// When the campaign's drafts go out: the first at a time and the rest with a gap, or each at the next free posting
/// time of its network.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    /// The drafts, in the order they go out; left out: all of them, in the order they have now.
    pub ids: Vec<String>,
    /// When the first one goes out, e.g. 2027-01-05T09:30:00Z; empty: the planner's posting times.
    pub at: String,
    /// Hours between one post and the next (0 to 168).
    pub gap_hours: i64,
}

async fn plan(records: &Records, org: &str, id: &str, i: &Plan, by: &str) -> ApiResult<Value> {
    let c = social(records, org, id).await?;
    if has(&c, &[PENDING]) {
        return Err(asks::waits());
    }
    let mut drafts = posts_of(records, org, id).await?;
    drafts.retain(|p| has(p, &["draft"]) && (i.ids.is_empty() || i.ids.contains(&p.id)));
    drafts.sort_by_key(|p| i.ids.iter().position(|x| *x == p.id));
    if drafts.is_empty() {
        return Err(refuse("There is no draft to plan. Add a post first."));
    }
    let times = if i.at.trim().is_empty() {
        let nets: Vec<String> = drafts
            .iter()
            .map(|p| text(&p.values, "network").unwrap_or_default())
            .collect();
        free_for(records, org, &nets).await?
    } else {
        let first = parse_instant(i.at.trim()).filter(|t| *t > now_ms());
        let Some(first) = first else {
            return Err(fields(&[("at", "Pick a time in the future")]));
        };
        if !(0..=168).contains(&i.gap_hours) {
            return Err(fields(&[(
                "gapHours",
                "Leave 0 to 168 hours between two posts",
            )]));
        }
        (0..drafts.len())
            .map(|n| planner::spread(first, i.gap_hours, n))
            .collect()
    };
    for (p, at) in drafts.iter().zip(times) {
        let change = set(vec![("scheduledAt", json!(at))]);
        save(records, org, "posts", p, change, by).await?;
    }
    detail(records, org, id).await
}

/// Posts of the planner that join the campaign, or leave it.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Take {
    /// Up to 100 `posts` records.
    pub ids: Vec<String>,
    /// They leave the campaign; the posts stay in the planner.
    pub out: bool,
}

async fn take(records: &Records, org: &str, id: &str, i: &Take, by: &str) -> ApiResult<Value> {
    let c = social(records, org, id).await?;
    if has(&c, &[PENDING]) {
        return Err(asks::waits());
    }
    let posts = picked(records, org, "posts", &i.ids, MOST).await?;
    for p in &posts {
        let mine = text(&p.values, "campaign").as_deref() == Some(id);
        if mine == i.out {
            held(records, org, &p.values).await?;
        }
    }
    for p in &posts {
        let mine = text(&p.values, "campaign").as_deref() == Some(id);
        if mine == i.out {
            let to = (!i.out).then_some(id);
            let change = set(vec![("campaign", json!(to))]);
            save(records, org, "posts", p, change, by).await?;
        }
    }
    detail(records, org, id).await
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/social-campaigns/{id}", get(detail_route))
        .route("/o/{org}/social-campaigns/{id}/posts", post(take_route))
        .route("/o/{org}/social-campaigns/{id}/times", post(plan_route))
}

type Of = Path<(String, String)>;

async fn detail_route(State(st): State<AppState>, h: HeaderMap, Path((org, id)): Of) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(detail(&st.records, &org, &id).await?))
}

async fn take_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Of,
    Json(i): Json<Take>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(take(&st.records, &org, &id, &i, &who.email).await?))
}

async fn plan_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Of,
    Json(i): Json<Plan>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(plan(&st.records, &org, &id, &i, &who.email).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Which {
    /// A `campaigns` record with the channel `social`.
    campaign_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct TakeArgs {
    /// A `campaigns` record with the channel `social`.
    campaign_id: String,
    #[serde(flatten)]
    take: Take,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct PlanArgs {
    /// A `campaigns` record with the channel `social`.
    campaign_id: String,
    #[serde(flatten)]
    plan: Plan,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_social_campaign",
            "A social campaign with its posts and what each still needs, its figures by network, short links and approvals. Add posts with compose_social_post and the campaign's id; ask for approval, launch, pause or cancel it with the tools of every campaign.",
            |c: ToolCall, a: Which| async move {
                detail(&c.state.records, &c.org, &a.campaign_id).await
            },
        ),
        McpTool::write(
            "set_social_campaign_posts",
            "Takes posts of the planner into a social campaign, or out of it.",
            |c: ToolCall, a: TakeArgs| async move {
                let by = &c.actor.email;
                take(&c.state.records, &c.org, &a.campaign_id, &a.take, by).await
            },
        ),
        McpTool::write(
            "plan_social_campaign",
            "Gives the drafts of a social campaign their times: the first at a time and the rest with a gap, or the planner's free posting times. Nothing goes out before the campaign is launched.",
            |c: ToolCall, a: PlanArgs| async move {
                let by = &c.actor.email;
                plan(&c.state.records, &c.org, &a.campaign_id, &a.plan, by).await
            },
        ),
    ]
}
