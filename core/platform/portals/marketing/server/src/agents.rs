//! Marketing agents: each has a goal, a list of what it may do and days on which it works. It looks at what is there,
//! asks AI where words are needed and leaves drafts. Nothing it writes goes out by itself: a person reads, changes
//! and approves every draft, here or in the approval queue, and only then it becomes a post, an answer or a campaign.

use crate::agent_work::{self, Draft};
use crate::common::{RUNS, conflict, fields, live, manager, save, viewer};
use crate::runs::{self, Start, Work};
use crate::store::{self, Kept, Row};
use crate::util::{HOUR_MS, day_key, day_start, instant, now_ms, parse_instant, text};
use crate::{api_planner, asks, jobs, planner};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{add_days, weekday};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub const AGENTS: &str = "_agents";
/// Its runs in Activity.
pub const WORKFLOW: &str = "agents";
const MOST: usize = 10;
/// Who acts when nobody pressed a button.
const CLOCK: &str = "automation";

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct Agent {
    pub name: String,
    /// What it works for, e.g. "More bookings for the evening classes".
    pub goal: String,
    /// What it may do: ideas, posts, replies, email, accounts.
    pub can: Vec<String>,
    /// The networks it writes posts and answers for: instagram, facebook, threads, youtube, linkedin, x.
    pub networks: Vec<String>,
    /// The audience list its email campaigns are for, an `audiences` record's id.
    pub audience: String,
    /// The most drafts of each kind in one run, 1 to 10.
    pub most: usize,
    /// The days it works by itself, 0 for Monday to 6 for Sunday; none when it only runs by hand.
    pub days: Vec<u32>,
    /// The hour of the organization's clock at which it starts, 0 to 23.
    pub hour: i64,
    /// Whether it works on its days.
    pub on: bool,
    /// The email address of who decides its drafts; empty for any owner or admin.
    pub reviewer: String,
    /// When it works next; worked out here.
    #[schemars(skip)]
    pub next: Option<i64>,
}

impl Kept for Agent {
    const COLL: &'static str = AGENTS;
    const GONE: &'static str = "This agent no longer exists.";
}

pub fn cut(s: &str, most: usize) -> String {
    s.trim().chars().take(most).collect()
}

// ---- Its days ----

/// The first start after `after`: the hour `hour` of one of the days, on a clock that is `offset` minutes ahead.
fn next_start(days: &[u32], hour: i64, offset: i64, after: i64) -> Option<i64> {
    let today = day_key(after, offset);
    (0..8)
        .map(|n| add_days(&today, n))
        // The engine counts Sunday as 0; an agent's days count Monday as 0.
        .filter(|d| weekday(d).is_some_and(|w| days.contains(&((w + 6) % 7))))
        .filter_map(|d| Some(day_start(&d, offset)? + hour * HOUR_MS))
        .find(|at| *at > after)
}

async fn timed(records: &Records, org: &str, a: &mut Agent, after: i64) -> ApiResult<()> {
    let offset = api_planner::clock(records, org).await?;
    let next = next_start(&a.days, a.hour, offset, after);
    a.next = next.filter(|_| a.on);
    Ok(())
}

/// Starts the agents whose time has come; called every minute.
pub async fn tick(records: &Records, now: i64) -> ApiResult<()> {
    runs::tidy(records, now).await?;
    for org in jobs::orgs(records).await? {
        let due = doc! { "data.on": true, "data.next": { "$lte": now } };
        for mut a in store::find::<Agent>(records, &org, due).await? {
            timed(records, &org, &mut a.data, now).await?;
            // Whoever writes the next time first starts it: another server leaves it alone.
            if store::put(records, &a).await.is_ok()
                && let Err(e) = start(records, &org, &a.id, "schedule", CLOCK, "").await
            {
                tracing::warn!(org = %org, agent = %a.id, error = %e.message, "an agent did not start");
            }
        }
    }
    Ok(())
}

// ---- Keeping agents ----

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Keep {
    /// The agent to change; left out for a new one.
    #[serde(default)]
    id: Option<String>,
    agent: Agent,
    /// The `rev` it was read with.
    #[serde(default)]
    rev: Option<i64>,
}

async fn check(records: &Records, org: &str, a: &mut Agent) -> ApiResult<()> {
    a.name = cut(&a.name, 120);
    a.goal = a.goal.trim().to_owned();
    a.reviewer = a.reviewer.trim().to_lowercase();
    let may = |k: &str| a.can.iter().any(|c| c == k);
    let known = |c: &String| agent_work::CAN.iter().any(|(k, _)| k == c);
    let network = |n: &String| planner::RULES.iter().any(|r| r.id == n);
    let mut bad: Vec<(&str, &str)> = Vec::new();
    if a.name.is_empty() {
        bad.push(("name", "Give it a name"));
    }
    if a.goal.is_empty() || a.goal.chars().count() > 1500 {
        bad.push(("goal", "Say what it works for, in up to 1,500 characters"));
    }
    if a.can.is_empty() || !a.can.iter().all(known) {
        bad.push(("can", "Pick what it may do"));
    }
    let writes = may("posts") || may("replies");
    if a.networks.is_empty() && writes || !a.networks.iter().all(network) {
        bad.push(("networks", "Pick at least one network"));
    }
    if may("email") && live(records, org, "audiences", &a.audience).await.is_err() {
        bad.push(("audience", "Pick who its emails are for"));
    }
    if !(1..=MOST).contains(&a.most) {
        bad.push(("most", "Pick 1 to 10"));
    }
    if a.days.iter().any(|d| *d > 6) || a.on && a.days.is_empty() {
        bad.push(("days", "Pick the days it works"));
    }
    if !(0..24).contains(&a.hour) {
        bad.push(("hour", "Pick an hour of the day"));
    }
    if !a.reviewer.is_empty() && !is_email(&a.reviewer) {
        bad.push(("reviewer", "Give an email address"));
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(fields(&bad))
    }
}

async fn keep(records: &Records, org: &str, k: Keep, by: &str) -> ApiResult<Value> {
    let mut a = k.agent;
    check(records, org, &mut a).await?;
    timed(records, org, &mut a, now_ms()).await?;
    let row = match k.id {
        Some(id) => {
            let mut row = store::get::<Agent>(records, org, &id).await?;
            store::fresh(&row, k.rev)?;
            row.data = a;
            store::put(records, &row).await?
        }
        None => store::add(records, org, a, by).await?,
    };
    Ok(shown(&row))
}

fn shown(a: &Row<Agent>) -> Value {
    let mut v = a.json();
    v["next"] = json!(a.data.next.map(instant));
    v
}

/// Takes an agent away; what still waits of it is left out, what was approved stays.
async fn remove(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    store::get::<Agent>(records, org, id).await?;
    let note = "The agent was removed";
    let waiting = doc! { "data.agent": id, "data.status": "waiting" };
    for d in store::find::<Draft>(records, org, waiting).await? {
        asks::close(records, org, ("work", &d.id), "rejected", note, by).await?;
        agent_work::decided(records, org, &d.id, "rejected", note, by).await?;
    }
    store::remove(records, org, AGENTS, doc! { "_id": id }).await?;
    Ok(json!({ "removed": id }))
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let runs = records.db.collection::<Document>(RUNS);
    let mut items = Vec::new();
    for a in store::find::<Agent>(records, org, doc! {}).await? {
        let waiting = doc! { "data.agent": &a.id, "data.status": "waiting" };
        let last = runs
            .find_one(doc! { "orgId": org, "agent": &a.id })
            .sort(doc! { "startedAt": -1 })
            .await?;
        let mut v = shown(&a);
        v["waiting"] = json!(store::count::<Draft>(records, org, waiting).await?);
        v["lastRun"] = json!(last.map(|r| {
            let id = r.get_object_id("_id").map(|o| o.to_hex());
            let at = r.get_i64("startedAt").unwrap_or(0);
            json!({ "id": id.unwrap_or_default(), "status": r.get_str("status").unwrap_or_default(), "startedAt": instant(at) })
        }));
        items.push(v);
    }
    Ok(json!({ "items": items }))
}

/// One lock for each agent, so two starts at the same moment cannot both pass the check for a run that is going. It
/// ends when the run does, or after `HELD` if the server stopped on the way.
const LOCKS: &str = "_agent_locks";
const HELD: i64 = 15 * 60 * 1000;

async fn lock(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let free = doc! { "_id": format!("{org}:{id}"), "until": { "$lt": now_ms() } };
    let taken = records
        .db
        .collection::<Document>(LOCKS)
        .find_one_and_update(free, doc! { "$set": { "until": now_ms() + HELD } })
        .upsert(true)
        .await;
    match taken {
        Ok(_) => Ok(()),
        // The lock exists and has not run out: the filter missed and the insert met the same id.
        Err(e) if e.to_string().contains("E11000") => {
            Err(conflict("This agent is at work already."))
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn unlock(records: &Records, org: &str, id: &str) {
    let key = doc! { "_id": format!("{org}:{id}") };
    let open = doc! { "$set": { "until": 0_i64 } };
    let _ = records
        .db
        .collection::<Document>(LOCKS)
        .update_one(key, open)
        .await;
}

/// Starts a run and answers with its id; the work goes on by itself.
pub async fn start(
    records: &Records,
    org: &str,
    id: &str,
    trigger: &str,
    by: &str,
    retry_of: &str,
) -> ApiResult<String> {
    let a = store::get::<Agent>(records, org, id).await?;
    lock(records, org, id).await?;
    let busy = doc! { "orgId": org, "agent": id, "status": "running" };
    let all = records.db.collection::<Document>(RUNS);
    let opened = Start {
        workflow: WORKFLOW,
        name: &a.data.name,
        trigger,
        by,
        agent: id,
        retry_of,
    };
    let run = match all.find_one(busy).await {
        Ok(None) => runs::open(records, org, &opened).await,
        Ok(Some(_)) => Err(conflict("This agent is at work already.")),
        Err(e) => Err(e.into()),
    };
    let run = match run {
        Ok(run) => run,
        Err(e) => {
            unlock(records, org, id).await;
            return Err(e);
        }
    };
    let (records, org, by) = (records.clone(), org.to_owned(), by.to_owned());
    tokio::spawn(async move {
        let here = Arc::new(Work::of_agent(&a.id));
        let job = agent_work::work(&records, &org, &a, run, &here, &by);
        if let Err(e) = runs::within(here.clone(), job).await {
            tracing::warn!(org = %org, error = %e.message, "an agent stopped");
        }
        unlock(&records, &org, &a.id).await;
    });
    Ok(run.to_hex())
}

// ---- Its drafts ----

/// The drafts in one state, newest first, at most 100.
async fn drafts(records: &Records, org: &str, status: &str) -> ApiResult<Value> {
    let of = if status.is_empty() { "waiting" } else { status };
    let (filter, sort) = (doc! { "data.status": of }, doc! { "at": -1, "_id": 1 });
    let found = store::some::<Draft>(records, org, filter, sort, 0, 100).await?;
    Ok(json!({ "items": found.iter().map(Row::json).collect::<Vec<_>>() }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    title: Option<String>,
    /// Of an email.
    subject: Option<String>,
    text: Option<String>,
    /// The public address of a post's picture or video.
    media_url: Option<String>,
    /// When a post goes out, e.g. 2027-01-05T09:30:00Z; empty for the next free time.
    at: Option<String>,
}

/// Changes the words of a draft before somebody decides.
async fn edit(records: &Records, org: &str, id: &str, c: Change, by: &str) -> ApiResult<Value> {
    let mut row = store::get::<Draft>(records, org, id).await?;
    if row.data.status != "waiting" {
        return Err(conflict("This draft was decided already."));
    }
    let d = &mut row.data;
    for (old, new, most) in [
        (&mut d.title, c.title, 200),
        (&mut d.subject, c.subject, 200),
        (&mut d.text, c.text, 20_000),
        (&mut d.media_url, c.media_url, 2000),
        (&mut d.at, c.at, 40),
    ] {
        if let Some(new) = new {
            *old = cut(&new, most);
        }
    }
    let mut bad = Vec::new();
    if d.title.is_empty() {
        bad.push(("title", "Give it a title"));
    }
    if d.text.is_empty() {
        bad.push(("text", "Write the text"));
    }
    if d.kind == "email" && d.subject.is_empty() {
        bad.push(("subject", "Write the subject"));
    }
    if !d.at.is_empty() && parse_instant(&d.at).is_none() {
        bad.push(("at", "Pick a day and a time"));
    }
    if !bad.is_empty() {
        return Err(fields(&bad));
    }
    let mut row = store::put(records, &row).await?;
    let ask = live(records, org, "approvals", &row.data.approval).await?;
    if text(&ask.values, "status").as_deref() == Some("changes-requested") {
        // Changed after somebody asked for changes: it goes back to the queue for a new decision.
        let agent = store::get::<Agent>(records, org, &row.data.agent).await?;
        let again = asks::Ask {
            kind: agent_work::DRAFT,
            title: format!("{}: {}", agent.data.name, row.data.title),
            reviewer: &agent.data.reviewer,
            details: row.data.details(),
            about: vec![("work", row.id.clone())],
        };
        row.data.approval = asks::open(records, org, again, by).await?.id;
        row.data.note.clear();
        return Ok(store::put(records, &row).await?.json());
    }
    let set = Map::from_iter([("details".to_owned(), json!(row.data.details()))]);
    save(records, org, "approvals", &ask, set, by).await?;
    Ok(row.json())
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/agents", get(list_route).post(keep_route))
        .route("/o/{org}/agents/{id}", delete(remove_route))
        .route("/o/{org}/agents/{id}/run", post(run_route))
        .route("/o/{org}/agent-drafts", get(drafts_route))
        .route("/o/{org}/agent-drafts/{id}", put(edit_route))
}

async fn list_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let mut v = list(&st.records, &org).await?;
    v["manager"] = json!(who.manager);
    Ok(Json(v))
}

async fn keep_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(k): Json<Keep>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(keep(&st.records, &org, k, &who.email).await?))
}

async fn remove_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(remove(&st.records, &org, &id, &who.email).await?))
}

async fn run_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    let run = start(&st.records, &org, &id, "manual", &who.email, "").await?;
    Ok(Json(json!({ "run": run })))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Which {
    /// waiting, done or left; waiting when left out.
    #[serde(default)]
    status: String,
}

async fn drafts_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Which>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(drafts(&st.records, &org, &q.status).await?))
}

async fn edit_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(c): Json<Change>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(edit(&st.records, &org, &id, c, &who.email).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct One {
    /// From list_marketing_agents.
    agent_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct EditArgs {
    /// From list_agent_drafts.
    draft_id: String,
    change: Change,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_marketing_agents",
            "The marketing agents: the goal of each, what it may do, its days, its last run and how many drafts wait.",
            |c: ToolCall, _: Nothing| async move { list(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "save_marketing_agent",
            "Makes a marketing agent or changes one. It only leaves drafts; a person approves each before it goes out.",
            |c: ToolCall, k: Keep| async move {
                keep(&c.state.records, &c.org, k, &c.actor.email).await
            },
        ),
        McpTool::write(
            "run_marketing_agent",
            "Lets a marketing agent work now. Answers with the id of the run; get_marketing_run says how it goes.",
            |c: ToolCall, a: One| async move {
                let by = &c.actor.email;
                let run = start(&c.state.records, &c.org, &a.agent_id, "manual", by, "").await?;
                Ok(json!({ "run": run }))
            },
        ),
        McpTool::write(
            "delete_marketing_agent",
            "Deletes a marketing agent. Its waiting drafts are left out; what was approved stays.",
            |c: ToolCall, a: One| async move {
                remove(&c.state.records, &c.org, &a.agent_id, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_agent_drafts",
            "What the marketing agents drafted: ideas, posts, answers, emails and tasks. `approval` is the `approvals` record that decides it.",
            |c: ToolCall, w: Which| async move { drafts(&c.state.records, &c.org, &w.status).await },
        ),
        McpTool::write(
            "update_agent_draft",
            "Changes the words of an agent's draft that still waits for a decision.",
            |c: ToolCall, a: EditArgs| async move {
                edit(
                    &c.state.records,
                    &c.org,
                    &a.draft_id,
                    a.change,
                    &c.actor.email,
                )
                .await
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_starts_at_its_hour_on_its_days() {
        // Saturday 19 December 2026, 08:00 on a clock five and a half hours ahead.
        let now = parse_instant("2026-12-19T02:30:00Z").unwrap();
        let at = |days: &[u32], hour| next_start(days, hour, 330, now);
        let is = parse_instant;
        assert_eq!(at(&[5], 9), is("2026-12-19T03:30:00Z"));
        assert_eq!(at(&[5], 8), is("2026-12-26T02:30:00Z"));
        assert_eq!(at(&[0, 2], 9), is("2026-12-21T03:30:00Z"));
        assert_eq!(at(&[], 9), None);
    }
}
