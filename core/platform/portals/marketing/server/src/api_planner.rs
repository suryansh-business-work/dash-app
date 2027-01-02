//! The social post planner: one post written for several networks, the list with its queue, single and bulk changes,
//! posting times, weekly goals and hashtag groups, the switch that stops all publishing, posts somebody publishes by
//! hand, and public addresses for files of the media library. Integrations publishes a post once it is `queued`.

use crate::ai_studio::{ANALYSES, CHECKS, kept_reports};
use crate::api_public::{serve_file, signing_key};
use crate::campaign_engine::set;
use crate::common::{
    Viewer, conflict, every, fields, keep_settings, live, manager, opt, refuse, save, settings,
    viewer,
};
use crate::planner::{self, Planner};
use crate::rules::{self, Move};
use crate::social_campaigns::held;
use crate::takedown;
use crate::util::{instant, list, now_ms, parse_instant, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{Json, Router, routing::get, routing::post};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::MEMBERS;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const PLANNER: &str = "planner";
const GUARD: &str = "publishing";
/// Posts one bulk change covers.
const MAX_BULK: usize = 100;
/// What a new copy of a post does not take over.
pub const RESULTS: [&str; 8] = [
    "publishedAt",
    "postUrl",
    "likes",
    "comments",
    "shares",
    "views",
    "error",
    "scheduledAt",
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/planner", get(overview_route).put(settings_route))
        .route("/o/{org}/planner/times", get(times_route))
        .route("/o/{org}/planner/guard", post(guard_route))
        .route(
            "/o/{org}/planner/posts",
            get(posts_route).post(compose_route),
        )
        .route("/o/{org}/planner/bulk", post(bulk_route))
        .route(
            "/o/{org}/planner/posts/{id}",
            get(detail_route).put(edit_route),
        )
        .route(
            "/o/{org}/planner/posts/{id}/do/{action}",
            post(action_route),
        )
        .route("/o/{org}/planner/posts/{id}/by-hand", post(by_hand_route))
        .route("/o/{org}/planner/posts/{id}/posted", post(posted_route))
        .route("/o/{org}/media/{id}/address", post(address_route))
        .route("/p/{org}/media/{id}/{sig}/{name}", get(media))
        .route("/p/{org}/banners/{id}/{sig}/{name}", get(banner))
}

// ---- Settings, goals and times ----

/// The switch that stops all publishing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Guard {
    pub paused: bool,
    pub reason: String,
    pub by: String,
    pub at: String,
}

pub async fn publishing(records: &Records, org: &str) -> ApiResult<Guard> {
    settings(records, org, GUARD).await
}

pub async fn planner_settings(records: &Records, org: &str) -> ApiResult<Planner> {
    settings(records, org, PLANNER).await
}

pub async fn clock(records: &Records, org: &str) -> ApiResult<i64> {
    Ok(crate::campaign_engine::settings(records, org).await?.offset)
}

pub async fn save_planner(
    records: &Records,
    org: &str,
    p: Planner,
    by: &str,
) -> ApiResult<Planner> {
    let mut p = p.tidy();
    let problems = p.problems();
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    if planner_settings(records, org).await?.version != p.version {
        return Err(conflict(
            "Someone changed these settings a moment ago. Reload them.",
        ));
    }
    p.version += 1;
    keep_settings(records, org, PLANNER, &p, by).await?;
    Ok(p)
}

/// Stops or resumes publishing: while it is stopped nothing goes to a network, scheduled posts wait.
pub async fn set_guard(
    records: &Records,
    org: &str,
    paused: bool,
    reason: &str,
    by: &str,
) -> ApiResult<Guard> {
    let reason = reason.trim();
    if paused && reason.is_empty() || reason.chars().count() > 300 {
        return Err(fields(&[(
            "reason",
            "Say why, in up to 300 characters, so the team knows",
        )]));
    }
    let g = Guard {
        paused,
        reason: if paused { reason.into() } else { String::new() },
        by: by.into(),
        at: instant(now_ms()),
    };
    keep_settings(records, org, GUARD, &g, by).await?;
    Ok(g)
}

async fn values_of(records: &Records, org: &str) -> ApiResult<Vec<Map<String, Value>>> {
    Ok(every(records, org, "posts")
        .await?
        .into_iter()
        .map(|p| p.values)
        .collect())
}

/// Settings, the networks' rules, the stop switch, this week's goals, the times that worked, and accounts to post to.
pub async fn overview(records: &Records, org: &str) -> ApiResult<Value> {
    let s = planner_settings(records, org).await?;
    let offset = clock(records, org).await?;
    let posts = values_of(records, org).await?;
    let now = now_ms();
    let accounts: Vec<Value> = every(records, org, "channels")
        .await?
        .iter()
        .filter(|c| {
            text(&c.values, "network").is_some() && c.values.get("active") != Some(&json!(false))
        })
        .map(|c| json!({ "id": c.id, "name": text(&c.values, "name"), "network": text(&c.values, "network"), "status": text(&c.values, "status") }))
        .collect();
    Ok(json!({
        "goals": planner::goal_progress(&s.goals, &posts, now, offset),
        "best": planner::best_times(&posts, now, offset),
        "settings": s, "rules": planner::rules_json(), "guard": publishing(records, org).await?,
        "accounts": accounts, "offset": offset,
    }))
}

async fn free(records: &Records, org: &str, network: &str, count: usize) -> ApiResult<Vec<i64>> {
    let s = planner_settings(records, org).await?;
    let taken: Vec<i64> = values_of(records, org)
        .await?
        .iter()
        .filter(|v| planner::going_out(&text(v, "status").unwrap_or_default()))
        .filter(|v| network.is_empty() || text(v, "network").as_deref() == Some(network))
        .filter_map(|v| text(v, "scheduledAt").as_deref().and_then(parse_instant))
        .collect();
    let offset = clock(records, org).await?;
    Ok(planner::free_times(
        &s.times,
        &taken,
        network,
        now_ms(),
        offset,
        count,
    ))
}

/// The next free posting times of one network (or any, when it is empty).
pub async fn times(records: &Records, org: &str, network: &str, count: usize) -> ApiResult<Value> {
    let next = free(records, org, network, count.clamp(1, 20)).await?;
    Ok(json!({ "times": next.into_iter().map(instant).collect::<Vec<_>>() }))
}

/// A free posting time for a post on each of these networks, in their order.
pub async fn free_for(records: &Records, org: &str, networks: &[String]) -> ApiResult<Vec<String>> {
    let mut left = BTreeMap::new();
    let mut out = Vec::new();
    for n in networks {
        if !left.contains_key(n) {
            let posts = networks.iter().filter(|x| *x == n).count();
            left.insert(n, free(records, org, n, posts).await?.into_iter());
        }
        let next = left.get_mut(n).and_then(Iterator::next).ok_or_else(|| {
            refuse("The planner has too few free posting times. Add some in its settings, or pick a day and a time.")
        })?;
        out.push(instant(next));
    }
    Ok(out)
}

async fn overview_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    let mut o = overview(&st.records, &org).await?;
    o["manager"] = json!(who.manager);
    Ok(Json(o))
}

async fn settings_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Planner>,
) -> ApiResult<Json<Planner>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(save_planner(&st.records, &org, p, &who.email).await?))
}

#[derive(Deserialize)]
struct TimesQuery {
    #[serde(default)]
    network: String,
    count: Option<usize>,
}

async fn times_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<TimesQuery>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        times(&st.records, &org, &q.network, q.count.unwrap_or(5)).await?,
    ))
}

#[derive(Deserialize)]
struct GuardInput {
    paused: bool,
    #[serde(default)]
    reason: String,
}

async fn guard_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<GuardInput>,
) -> ApiResult<Json<Guard>> {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(
        set_guard(&st.records, &org, i.paused, &i.reason, &who.email).await?,
    ))
}

// ---- What may go out ----

/// May this person send posts out (or only for approval), and is publishing on?
async fn may_go(records: &Records, org: &str, who: &Viewer, status: &str) -> ApiResult<()> {
    if !matches!(status, "scheduled" | "queued" | "removing") {
        return Ok(());
    }
    if !who.manager && planner_settings(records, org).await?.approval_required {
        if status == "removing" {
            return Err(ApiError::forbidden(
                "Posts need approval here: ask an owner or admin to delete it at the network.",
            ));
        }
        return Err(ApiError::forbidden(
            "Posts need approval here. Send it for approval instead.",
        ));
    }
    if status == "queued" {
        let g = publishing(records, org).await?;
        if g.paused {
            return Err(conflict(format!("Publishing is stopped: {}", g.reason)));
        }
    }
    Ok(())
}

/// Holds posts written by the generic forms, board, workflows and tools to the same rules as the composer.
pub async fn check_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if draft.module == "posts" && draft.via != Via::Reaction {
        if let Some(c) = &draft.current {
            held(records, &draft.org, &c.values).await?;
        }
        held(records, &draft.org, &draft.values).await?;
    }
    if draft.module != "posts" || !matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let status = draft.text("status").to_owned();
    if draft.via == Via::Reaction {
        if takedown::settled(draft.was("status"), &json!(status)) {
            return Err(conflict("This post is deleted at its network."));
        }
        return Ok(());
    }
    if status == "removing" && draft.was("status") != status {
        return Err(fields(&[(
            "status",
            "Open the post in the planner and pick Delete at the network",
        )]));
    }
    if planner::going_out(&status) {
        let problems = planner::problems(&draft.values);
        if !problems.is_empty() {
            return Err(fields(&problems));
        }
    }
    if status == draft.was("status") {
        return Ok(());
    }
    let member = records
        .db
        .collection::<mongodb::bson::Document>(MEMBERS)
        .count_documents(doc! { "org": &draft.org, "email": &draft.actor, "role": "member" })
        .await?;
    let who = Viewer {
        email: draft.actor.clone(),
        manager: member == 0,
    };
    may_go(records, &draft.org, &who, &status).await
}

// ---- The composer ----

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// instagram, facebook, threads, youtube, linkedin or x.
    pub network: String,
    /// The account's id (a `channels` record), if it matters which.
    #[serde(default)]
    pub account: String,
}

/// One post for one or more networks.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Compose {
    /// For the team's list; YouTube shows it as the video's title.
    pub title: String,
    /// The text for every network without its own.
    pub text: String,
    /// Another text for one network, by network id.
    pub captions: BTreeMap<String, String>,
    pub targets: Vec<Target>,
    /// A public address of an image or video.
    pub media_url: String,
    /// More public addresses, in order: several make a carousel where the network takes one.
    pub media_urls: Vec<String>,
    /// What it is on one network, by network id: "post", "carousel", "reel" or "story". Left out: a carousel when
    /// there are several pictures, a post otherwise. get_post_planner says what each network takes.
    pub formats: BTreeMap<String, String>,
    /// Written under the post once it is out, on networks that take one.
    pub first_comment: String,
    /// What the picture shows, for people who do not see it.
    pub alt_text: String,
    /// Up to three accounts the post is made with, as their names on the network, with or without `@`.
    pub collaborators: Vec<String>,
    /// The AI label, who may reply, who sees it and the like.
    pub settings: planner::Settings,
    pub link: String,
    /// A `campaigns` record's id.
    pub campaign: String,
    pub labels: Vec<String>,
    /// "draft", "approval", "schedule" or "now".
    pub action: String,
    /// When it goes out, e.g. 2027-01-05T09:30:00Z; needed for "schedule", kept as a plan otherwise.
    pub at: String,
}

struct Planned {
    status: &'static str,
    at: Option<i64>,
}

fn planned(i: &Compose) -> Result<Planned, (&'static str, String)> {
    let at = match i.at.trim() {
        "" => None,
        t => Some(parse_instant(t).ok_or(("at", "Pick a day and a time".to_owned()))?),
    };
    let status = match i.action.as_str() {
        "" | "draft" | "approval" => "draft",
        "now" => "queued",
        "schedule" => "scheduled",
        _ => {
            return Err(("action", "Pick draft, approval, schedule or now".to_owned()));
        }
    };
    if status == "scheduled" && at.is_none_or(|a| a < now_ms() - rules::PAST_GRACE_MS) {
        return Err(("at", "Pick a time in the future".into()));
    }
    Ok(Planned {
        status,
        at: if status == "queued" { None } else { at },
    })
}

/// The values of the post for one network, with what is wrong with them.
fn one(i: &Compose, t: &Target, labels: &[String]) -> Map<String, Value> {
    let words = i
        .captions
        .get(&t.network)
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
        .unwrap_or(i.text.trim());
    let format = i.formats.get(&t.network).map_or("", |f| f.trim());
    // One text for every network: those without comments go out without it.
    let comment = planner::rule(&t.network).is_some_and(|r| r.comment) && format != "story";
    let comment = if comment { i.first_comment.trim() } else { "" };
    // Only some networks name who a post was made with.
    let with = if planner::takes_collaborators(&t.network, format) {
        planner::handles(&i.collaborators)
    } else {
        Vec::new()
    };
    let more: Vec<&str> = i.media_urls.iter().map(|m| m.trim()).collect();
    let picture = planner::is_picture(i.media_url.trim());
    let mut values = vec![
        ("title", json!(i.title.trim())),
        ("network", json!(t.network)),
        ("account", json!(opt(&json!(t.account)))),
        ("text", json!(words)),
        ("mediaUrl", json!(opt(&json!(i.media_url)))),
        ("mediaUrls", json!(opt(&json!(more.join("\n"))))),
        ("format", json!(opt(&json!(format)))),
        ("firstComment", json!(opt(&json!(comment)))),
        ("altText", json!(opt(&json!(i.alt_text.trim())))),
        ("collaborators", json!(with)),
        ("link", json!(opt(&json!(i.link)))),
        ("campaign", json!(opt(&json!(i.campaign)))),
        ("labels", json!(labels)),
    ];
    values.extend(i.settings.fields(&t.network, format, picture));
    set(values)
}

/// Checks the whole post for every network before anything is saved. A network's own problem is named `x.text`.
fn checked(i: &Compose) -> ApiResult<(Planned, Vec<Map<String, Value>>)> {
    let mut wrong: Vec<(String, String)> = Vec::new();
    if i.title.trim().is_empty() || i.title.trim().chars().count() > 200 {
        wrong.push((
            "title".into(),
            "Give it a title of up to 200 characters".into(),
        ));
    }
    let mut nets: Vec<(&str, &str)> = i
        .targets
        .iter()
        .map(|t| (t.network.as_str(), t.account.as_str()))
        .collect();
    nets.sort_unstable();
    nets.dedup();
    if i.targets.is_empty() || nets.len() != i.targets.len() || i.targets.len() > 20 {
        wrong.push((
            "targets".into(),
            "Pick one or more networks, each once".into(),
        ));
    }
    let labels = planner::labels(&i.labels).unwrap_or_else(|m| {
        wrong.push(("labels".into(), m));
        Vec::new()
    });
    let plan = planned(i).unwrap_or_else(|(k, m)| {
        wrong.push((k.into(), m));
        Planned {
            status: "draft",
            at: None,
        }
    });
    let strict = plan.status != "draft" || i.action == "approval";
    let rows: Vec<Map<String, Value>> = i.targets.iter().map(|t| one(i, t, &labels)).collect();
    for r in &rows {
        for (k, m) in planner::problems(r) {
            if strict || k == "network" {
                let n = text(r, "network").unwrap_or_default();
                wrong.push((format!("{n}.{k}"), m));
            }
        }
    }
    if !wrong.is_empty() {
        let w: Vec<(&str, &str)> = wrong
            .iter()
            .map(|(k, m)| (k.as_str(), m.as_str()))
            .collect();
        return Err(fields(&w));
    }
    Ok((plan, rows))
}

pub async fn compose(records: &Records, org: &str, i: &Compose, who: &Viewer) -> ApiResult<Value> {
    let (plan, rows) = checked(i)?;
    may_go(records, org, who, plan.status).await?;
    for v in rows.iter().take(1) {
        held(records, org, v).await?;
    }
    let actor = Actor::person(&who.email);
    let mut posts = Vec::new();
    for mut v in rows {
        v.insert("status".into(), json!(plan.status));
        v.insert("scheduledAt".into(), json!(plan.at.map(instant)));
        crate::post_files::open(&mut v, org, &who.email).await?;
        let mut p = records.create(org, "posts", &v, None, &actor).await?;
        if i.action == "approval" {
            p = crate::api_social::ask_approval(records, org, p, None, None, &who.email)
                .await?
                .0;
        }
        posts.push(p.json());
    }
    Ok(json!({ "posts": posts }))
}

async fn compose_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<Compose>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(compose(&st.records, &org, &i, &who).await?))
}

/// Changes one post that did not go out yet; its approval, if it waits for one, stays open.
async fn edit(
    records: &Records,
    org: &str,
    id: &str,
    i: &Compose,
    who: &Viewer,
) -> ApiResult<RecordView> {
    let p = live(records, org, "posts", id).await?;
    let status = text(&p.values, "status").unwrap_or_default();
    if !rules::movable(&status) && status != "failed" {
        return Err(conflict(
            "This post is out or on its way, so it cannot change.",
        ));
    }
    if i.targets.len() != 1 {
        return Err(fields(&[("targets", "Pick one network")]));
    }
    // What was cleared to go out needs somebody who may clear it again.
    may_go(records, org, who, &status).await?;
    let (plan, mut rows) = checked(i)?;
    let mut v = rows.remove(0);
    held(records, org, &p.values).await?;
    held(records, org, &v).await?;
    let waits = status == "pending-approval";
    // No action keeps the status (a failed post is a draft again); asking twice for approval is one request.
    let same = i.action.is_empty() && status != "failed" || i.action == "approval" && waits;
    let next = if same { status.as_str() } else { plan.status };
    may_go(records, org, who, next).await?;
    if planner::going_out(next) {
        let problems = planner::problems(&v);
        if !problems.is_empty() {
            return Err(fields(&problems));
        }
    }
    if next == "scheduled" && plan.at.is_none() {
        return Err(fields(&[("at", "Pick a day and a time")]));
    }
    if waits && !same {
        close_approval(records, org, id, &who.email).await?;
    }
    v.insert("status".into(), json!(next));
    v.insert("scheduledAt".into(), json!(plan.at.map(instant)));
    v.insert("error".into(), Value::Null);
    let p = save(records, org, "posts", &p, v, &who.email).await?;
    if i.action == "approval" && !waits {
        return Ok(
            crate::api_social::ask_approval(records, org, p, None, None, &who.email)
                .await?
                .0,
        );
    }
    Ok(p)
}

async fn edit_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<Compose>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    let p = edit(&st.records, &org, &id, &i, &who).await?;
    Ok(Json(json!({ "post": p.json() })))
}

// ---- Changes of posts that exist ----

/// A post taken out of review does not wait for anybody any more.
async fn close_approval(records: &Records, org: &str, post: &str, by: &str) -> ApiResult<()> {
    let (about, note) = (("post", post), "Taken back to draft");
    crate::asks::close(records, org, about, "changes-requested", note, by).await
}

/// Publishes (again), takes back to draft, sends for approval, deletes at the network, copies or deletes one post.
pub async fn act(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    who: &Viewer,
) -> ApiResult<RecordView> {
    let p = live(records, org, "posts", id).await?;
    let status = text(&p.values, "status").unwrap_or_default();
    let by = who.email.as_str();
    // Also a copy: it joins the same campaign.
    held(records, org, &p.values).await?;
    match action {
        "publish" => {
            if !matches!(status.as_str(), "draft" | "scheduled" | "failed") {
                return Err(conflict(match status.as_str() {
                    "published" => "This post is out already.",
                    "queued" => "This post is on its way already.",
                    "removing" | "removed" => {
                        "This post was deleted at the network. Copy it to publish it again."
                    }
                    _ => "This post waits for approval.",
                }));
            }
            if let Some((_, m)) = planner::problems(&p.values).first() {
                return Err(refuse(m.clone()));
            }
            may_go(records, org, who, "queued").await?;
            let v = set(vec![("status", json!("queued")), ("error", Value::Null)]);
            save(records, org, "posts", &p, v, by).await
        }
        "draft" => {
            if !planner::going_out(&status) && status != "failed" {
                return Err(conflict("Only a post that did not go out can be a draft."));
            }
            if status == "pending-approval" {
                close_approval(records, org, id, by).await?;
            }
            let v = set(vec![("status", json!("draft")), ("error", Value::Null)]);
            save(records, org, "posts", &p, v, by).await
        }
        "approval" => {
            if let Some((_, m)) = planner::problems(&p.values).first() {
                return Err(refuse(m.clone()));
            }
            Ok(
                crate::api_social::ask_approval(records, org, p, None, None, by)
                    .await?
                    .0,
            )
        }
        "take-down" => {
            may_go(records, org, who, "removing").await?;
            takedown::ask(records, org, &p, by).await
        }
        "copy" => {
            let mut v = p.values.clone();
            let title = format!("{} (copy)", text(&v, "title").unwrap_or_default());
            for k in RESULTS {
                v.remove(k);
            }
            v.insert("status".into(), json!("draft"));
            v.insert(
                "title".into(),
                json!(title.chars().take(200).collect::<String>()),
            );
            records
                .create(org, "posts", &v, None, &Actor::person(by))
                .await
        }
        "delete" => {
            if status == "queued" {
                return Err(conflict(
                    "This post is on its way. Take it back to draft first.",
                ));
            }
            if status == "removing" {
                return Err(conflict(
                    "The network is deleting this post. Wait for its answer.",
                ));
            }
            if status == "pending-approval" {
                close_approval(records, org, id, by).await?;
            }
            records
                .set_deleted(org, "posts", id, true, None, &Actor::person(by))
                .await?;
            Ok(p)
        }
        _ => Err(ApiError::not_found("This action does not exist.")),
    }
}

async fn action_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    let p = act(&st.records, &org, &id, &action, &who).await?;
    Ok(Json(json!({ "post": p.json() })))
}

/// One change of many posts.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Bulk {
    /// Ids of `posts` records, at most 100, in the order they should go out.
    pub ids: Vec<String>,
    /// "schedule", "shift", "labels", "publish", "draft", "approval", "copy", "take-down" (delete published posts at their
    /// network) or "delete" (only the entry here).
    pub action: String,
    /// "schedule": when the first one goes out, e.g. 2027-01-05T09:30:00Z.
    pub at: String,
    /// "schedule": hours between one post and the next (0 to 168).
    pub gap_hours: i64,
    /// "shift": how far, may be negative.
    pub amount: i64,
    /// "shift": days, hours or minutes.
    pub unit: String,
    /// "labels": labels to add.
    pub add: Vec<String>,
    /// "labels": labels to take off.
    pub remove: Vec<String>,
}

async fn bulk_one(
    records: &Records,
    org: &str,
    id: &str,
    n: usize,
    b: &Bulk,
    who: &Viewer,
) -> ApiResult<()> {
    let change = |p: RecordView, v: Map<String, Value>| async move {
        save(records, org, "posts", &p, v, &who.email)
            .await
            .map(|_| ())
    };
    match b.action.as_str() {
        "schedule" | "shift" => {
            let p = live(records, org, "posts", id).await?;
            held(records, org, &p.values).await?;
            let status = text(&p.values, "status").unwrap_or_default();
            let current = text(&p.values, "scheduledAt")
                .as_deref()
                .and_then(parse_instant);
            let how = if b.action == "shift" {
                Move::By(b.amount, b.unit.clone())
            } else {
                let first = parse_instant(&b.at).ok_or_else(|| refuse("Pick a day and a time."))?;
                Move::To(parse_instant(&planner::spread(first, b.gap_hours, n)).unwrap_or(first))
            };
            let at =
                rules::reschedule(&status, current, &how, now_ms(), who.manager).map_err(refuse)?;
            let mut v = set(vec![("scheduledAt", json!(instant(at)))]);
            if b.action == "schedule" && status == "draft" {
                if let Some((_, m)) = planner::problems(&p.values).first() {
                    return Err(refuse(m.clone()));
                }
                may_go(records, org, who, "scheduled").await?;
                v.insert("status".into(), json!("scheduled"));
            }
            change(p, v).await
        }
        "labels" => {
            let p = live(records, org, "posts", id).await?;
            let gone: Vec<String> = b.remove.iter().map(|l| l.trim().to_lowercase()).collect();
            let mut all = list(&p.values, "labels");
            all.retain(|l| !gone.contains(&l.to_lowercase()));
            all.extend(b.add.iter().cloned());
            let all = planner::labels(&all).map_err(refuse)?;
            change(p, set(vec![("labels", json!(all))])).await
        }
        other => act(records, org, id, other, who).await.map(|_| ()),
    }
}

/// Changes many posts one by one: one that cannot change says why, the others still do.
pub async fn bulk(records: &Records, org: &str, b: &Bulk, who: &Viewer) -> ApiResult<Value> {
    if b.ids.is_empty() || b.ids.len() > MAX_BULK {
        return Err(refuse("Pick 1 to 100 posts."));
    }
    if !(0..=168).contains(&b.gap_hours) {
        return Err(refuse("Leave 0 to 168 hours between two posts."));
    }
    let mut results = Vec::new();
    let mut done = 0;
    for (n, id) in b.ids.iter().enumerate() {
        let r = bulk_one(records, org, id, n, b, who).await;
        done += usize::from(r.is_ok());
        results.push(json!({ "id": id, "ok": r.is_ok(), "message": r.err().map(|e| e.message) }));
    }
    Ok(json!({ "done": done, "failed": b.ids.len() - done, "results": results }))
}

async fn bulk_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Bulk>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(bulk(&st.records, &org, &b, &who).await?))
}

// ---- Reading posts ----

/// Every post with the score of its last check; `stale` when the post changed since.
async fn posts_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    let checks = kept_reports(&st.records, &org, CHECKS, None).await?;
    let items: Vec<Value> = every(&st.records, &org, "posts")
        .await?
        .iter()
        .map(|p| {
            let mut j = p.json();
            let mark = planner::content_mark(&p.values);
            if let Some(c) = checks.iter().find(|c| c["post"] == p.id.as_str()) {
                j["score"] = c["report"]["score"].clone();
                j["stale"] = json!(c["mark"] != mark.as_str());
            }
            j
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

/// One post with what still has to be filled in, its figures next to the network's average, its last check and
/// analysis, its approvals and the tasks to publish it by hand.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let p = live(records, org, "posts", id).await?;
    let mark = planner::content_mark(&p.values);
    let others: Vec<Map<String, Value>> = every(records, org, "posts")
        .await?
        .into_iter()
        .filter(|o| o.id != p.id)
        .map(|o| o.values)
        .collect();
    let report = |all: Vec<Value>| {
        all.into_iter().next().map(|mut c| {
            c["stale"] = json!(c["mark"] != mark.as_str());
            c
        })
    };
    let check = report(kept_reports(records, org, CHECKS, Some(id)).await?);
    let analysis = report(kept_reports(records, org, ANALYSES, Some(id)).await?);
    let of_post = set(vec![("post", json!(id))]);
    let rows = |all: Vec<RecordView>| all.iter().map(RecordView::json).collect::<Vec<_>>();
    let problems: Map<String, Value> = planner::problems(&p.values)
        .into_iter()
        .map(|(k, m)| (k.to_owned(), json!(m)))
        .collect();
    Ok(json!({
        "post": p.json(),
        "problems": problems,
        "facts": planner::facts(&p.values, &others, clock(records, org).await?),
        "check": check,
        "analysis": analysis,
        "approvals": rows(records.all(org, "approvals", &of_post).await?),
        "tasks": rows(records.all(org, "tasks", &of_post).await?),
    }))
}

async fn detail_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(detail(&st.records, &org, &id).await?))
}

// ---- Publishing by hand ----

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct ByHand {
    /// The team member's email.
    pub assignee: String,
    /// The day it has to be out, YYYY-MM-DD.
    #[serde(default)]
    pub due: String,
    #[serde(default)]
    pub note: String,
}

/// Asks somebody to publish the post on the network themselves; it goes back to draft so it is not also sent.
pub async fn by_hand(
    records: &Records,
    org: &str,
    id: &str,
    i: &ByHand,
    who: &Viewer,
) -> ApiResult<Value> {
    let mut p = live(records, org, "posts", id).await?;
    held(records, org, &p.values).await?;
    let status = text(&p.values, "status").unwrap_or_default();
    if status == "published" {
        return Err(conflict("This post is out already."));
    }
    if !portal_engine::values::is_email(i.assignee.trim()) {
        return Err(fields(&[("assignee", "Pick who publishes it")]));
    }
    if let Some((_, m)) = planner::problems(&p.values).first() {
        return Err(refuse(m.clone()));
    }
    if status != "draft" {
        p = act(records, org, id, "draft", who).await?;
    }
    let network = planner::rule(&text(&p.values, "network").unwrap_or_default())
        .map_or("the network", |r| r.name);
    let title: String = format!(
        "Publish on {network}: {}",
        text(&p.values, "title").unwrap_or_default()
    )
    .chars()
    .take(200)
    .collect();
    let mut words = text(&p.values, "text").unwrap_or_default();
    if let Some(c) = text(&p.values, "firstComment") {
        words = format!("{words}\n\nFirst comment: {c}");
    }
    if let Some(a) = text(&p.values, "altText") {
        words = format!("{words}\n\nWhat the picture shows: {a}");
    }
    let with = planner::handles(&list(&p.values, "collaborators"));
    if !with.is_empty() {
        words = format!("{words}\n\nPosted with: @{}", with.join(", @"));
    }
    let task = set(vec![
        ("title", json!(title)),
        ("kind", json!("todo")),
        ("status", json!("open")),
        ("assignee", json!(i.assignee.trim().to_lowercase())),
        ("dueDate", json!(opt(&json!(i.due)))),
        ("body", json!(words)),
        (
            "link",
            json!(
                planner::media(&p.values)
                    .into_iter()
                    .next()
                    .or_else(|| text(&p.values, "link"))
            ),
        ),
        ("note", json!(i.note.trim())),
        ("post", json!(id)),
    ]);
    let task = records
        .create(org, "tasks", &task, None, &Actor::person(&who.email))
        .await?;
    Ok(json!({ "post": p.json(), "task": task.json() }))
}

/// The post is out: `url` is the proof. Its open tasks are done.
pub async fn posted(
    records: &Records,
    org: &str,
    id: &str,
    address: &str,
    by: &str,
) -> ApiResult<Value> {
    let address = address.trim();
    if !url::Url::parse(address).is_ok_and(|u| ["http", "https"].contains(&u.scheme())) {
        return Err(fields(&[("url", "Paste the post's full https:// link")]));
    }
    let p = live(records, org, "posts", id).await?;
    held(records, org, &p.values).await?;
    let status = text(&p.values, "status").unwrap_or_default();
    if matches!(
        status.as_str(),
        "published" | "queued" | "removing" | "removed"
    ) {
        return Err(conflict("This post is out or on its way already."));
    }
    if status == "pending-approval" {
        return Err(conflict("This post waits for approval."));
    }
    let now = json!(instant(now_ms()));
    let v = set(vec![
        ("status", json!("published")),
        ("publishedAt", now.clone()),
        ("postUrl", json!(address)),
        ("error", Value::Null),
    ]);
    let p = save(records, org, "posts", &p, v, by).await?;
    let open = set(vec![("post", json!(id)), ("status", json!("open"))]);
    for t in records.all(org, "tasks", &open).await? {
        let v = set(vec![
            ("status", json!("done")),
            ("doneAt", now.clone()),
            ("link", json!(address)),
        ]);
        save(records, org, "tasks", &t, v, by).await?;
    }
    Ok(json!({ "post": p.json() }))
}

async fn by_hand_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<ByHand>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(by_hand(&st.records, &org, &id, &i, &who).await?))
}

#[derive(Deserialize)]
struct PostedInput {
    url: String,
}

async fn posted_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<PostedInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(
        posted(&st.records, &org, &id, &i.url, &who.email).await?,
    ))
}

// ---- Public addresses of library files ----

/// The networks fetch a post's picture themselves, so a library file gets an address nobody can guess.
pub async fn media_address(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
) -> ApiResult<Value> {
    let m = live(records, org, "media", id).await?;
    picture_address(records, org, origin, "media", &m).await
}

/// The field with the picture of a library file or a banner.
fn picture_of<'a>(module: &str, r: &'a RecordView) -> Option<&'a Value> {
    r.values
        .get(if module == "banners" { "image" } else { "file" })
}

/// The public address of the picture of a `media` or `banners` record.
pub async fn picture_address(
    records: &Records,
    org: &str,
    origin: &str,
    module: &str,
    m: &RecordView,
) -> ApiResult<Value> {
    let id = &m.id;
    let file = picture_of(module, m).cloned().unwrap_or_default();
    let mime = file["mime"].as_str().unwrap_or_default();
    if !(mime.starts_with("image/") || module == "media" && mime == "application/pdf") {
        return Err(refuse("Pick a picture or a PDF."));
    }
    let sig = rules::sign(
        &signing_key(&records.db).await?,
        org,
        &format!("{module}:{id}"),
    );
    let name: String = file["name"]
        .as_str()
        .unwrap_or("file")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    Ok(
        json!({ "url": format!("{origin}/api/p/{org}/{module}/{id}/{sig}/{name}"), "mime": mime, "name": m.values.get("name") }),
    )
}

async fn address_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(
        media_address(&st.records, &org, &st.cfg.public_origin, &id).await?,
    ))
}

type Signed = Path<(String, String, String, String)>;

async fn media(State(st): State<AppState>, at: Signed) -> ApiResult<Response> {
    picture(&st, "media", at).await
}

async fn banner(State(st): State<AppState>, at: Signed) -> ApiResult<Response> {
    picture(&st, "banners", at).await
}

async fn picture(
    st: &AppState,
    module: &str,
    Path((org, id, sig, _name)): Signed,
) -> ApiResult<Response> {
    let missing = || ApiError::not_found("This file does not exist.");
    let key = signing_key(&st.records.db).await?;
    if !rules::verify(&key, &org, &format!("{module}:{id}"), &sig) {
        return Err(missing());
    }
    let m = live(&st.records, &org, module, &id)
        .await
        .map_err(|_| missing())?;
    serve_file(&st.records.db, &org, picture_of(module, &m))
        .await?
        .ok_or_else(missing)
}
