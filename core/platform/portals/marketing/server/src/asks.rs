//! What waits for the yes of an owner or admin: one request in the approval queue for each, whoever asks and whatever
//! it is about. Posts and campaigns do their own part in `api_social::settle`; answers of the social inbox, website
//! campaigns, contests and the drafts of marketing agents do theirs through here.

use crate::common::{
    Viewer, address, conflict, fields, keep_settings, live, manager, refuse, save, settings, viewer,
};
use crate::contests;
use crate::util::{instant, now_ms, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const KIND: &str = "approvals";
/// An answer to a comment or a direct message.
pub const REPLY: &str = "reply";
pub const WEBSITE: &str = "web-campaign";

/// Which work of members waits for a yes. Website campaigns always do: they change what everybody sees.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    /// Members' answers to comments and direct messages go out after an owner or admin approved them.
    pub replies: bool,
}

pub async fn rules(records: &Records, org: &str) -> ApiResult<Rules> {
    settings(records, org, KIND).await
}

/// What somebody asks for, and who should decide if it is not just any manager.
pub struct Ask<'a> {
    pub kind: &'a str,
    pub title: String,
    pub reviewer: &'a str,
    pub details: String,
    /// The fields that say what it is about; empty ones are left out.
    pub about: Vec<(&'a str, String)>,
}

/// Puts a request in the approval queue.
pub async fn open(records: &Records, org: &str, a: Ask<'_>, by: &str) -> ApiResult<RecordView> {
    let short = |s: &str, most: usize| s.trim().chars().take(most).collect::<String>();
    let reviewer = a.reviewer.trim();
    if !reviewer.is_empty() && !is_email(reviewer) {
        return Err(fields(&[("reviewer", "Give an email address")]));
    }
    let mut v = Map::new();
    v.insert("title".into(), json!(short(&a.title, 300)));
    v.insert("kind".into(), json!(a.kind));
    v.insert("status".into(), json!("pending"));
    v.insert("requestedBy".into(), address(by));
    let more = [
        ("reviewer", reviewer.to_owned()),
        ("details", short(&a.details, 5000)),
    ];
    for (key, value) in a.about.into_iter().chain(more) {
        if !value.is_empty() {
            v.insert(key.into(), json!(value));
        }
    }
    let by = Actor::person(by);
    records.create(org, "approvals", &v, None, &by).await
}

/// Decides every request that still waits for one piece of work, when the work itself was taken back or went on.
pub async fn close(
    records: &Records,
    org: &str,
    about: (&str, &str),
    status: &str,
    note: &str,
    by: &str,
) -> ApiResult<()> {
    let waiting = Map::from_iter([
        ("status".to_owned(), json!("pending")),
        (about.0.to_owned(), json!(about.1)),
    ]);
    for a in records.all(org, "approvals", &waiting).await? {
        let set = said(status, note, by);
        save(records, org, "approvals", &a, set, by).await?;
    }
    Ok(())
}

/// What a decision writes on a request.
pub fn said(status: &str, note: &str, by: &str) -> Map<String, Value> {
    Map::from_iter([
        ("status".to_owned(), json!(status)),
        ("note".to_owned(), json!(note.trim())),
        ("decidedBy".to_owned(), address(by)),
        ("decidedAt".to_owned(), json!(instant(now_ms()))),
    ])
}

/// What the decision does to an answer, a website campaign or a contest; an error leaves the request open and says why.
pub async fn carry_out(
    records: &Records,
    org: &str,
    a: &RecordView,
    decision: &str,
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    match text(&a.values, "kind").as_deref() {
        Some(REPLY) => crate::social::decided(records, org, &a.id, decision, note, by).await,
        Some(WEBSITE) => {
            let id = text(&a.values, "work").unwrap_or_default();
            crate::website::decided(records, org, &id, decision, by).await
        }
        Some(crate::agent_work::DRAFT) => {
            let id = text(&a.values, "work").unwrap_or_default();
            crate::agent_work::decided(records, org, &id, decision, note, by).await
        }
        Some(contests::START) => {
            let id = text(&a.values, "work").unwrap_or_default();
            contests::decided(records, org, &id, decision, by).await
        }
        Some(contests::RESULT) => {
            let get = |k: &str| text(&a.values, k).unwrap_or_default();
            contests::result_decided(records, org, &get("work"), decision, &get("details"), by)
                .await
        }
        _ => Ok(Value::Null),
    }
}

/// Whoever asked may take it back while nobody decided.
async fn withdraw(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    who: &Viewer,
) -> ApiResult<Value> {
    let a = live(records, org, "approvals", id).await?;
    let mine = text(&a.values, "requestedBy").is_some_and(|m| m.eq_ignore_ascii_case(&who.email));
    if !mine && !who.manager {
        return Err(ApiError::forbidden(
            "Only who asked, or an owner or admin, takes a request back.",
        ));
    }
    let note = "Taken back";
    // Taking it back is not a decision of the reviewer: whoever asked, or an owner or admin, may.
    crate::api_social::settled(records, org, origin, a, "rejected", note, &who.email).await
}

async fn keep(records: &Records, org: &str, r: &Rules, by: &str) -> ApiResult<Value> {
    keep_settings(records, org, KIND, r, by).await?;
    Ok(json!(r))
}

/// The answer to changing work that waits.
pub fn waits() -> ApiError {
    conflict("It waits for approval. Decide the request or take it back first.")
}

/// The answer to approving work that is gone.
pub fn gone(what: &str) -> ApiError {
    refuse(format!("{what} is not there any more. Reject the request."))
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/approvals/rules", get(rules_route).put(keep_route))
        .route("/o/{org}/approvals/{id}/withdraw", post(withdraw_route))
}

async fn rules_route(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(json!(rules(&st.records, &org).await?)))
}

async fn keep_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(r): Json<Rules>,
) -> Res {
    let who = manager(&st, &h, &org).await?;
    Ok(Json(keep(&st.records, &org, &r, &who.email).await?))
}

async fn withdraw_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let origin = &st.cfg.public_origin;
    Ok(Json(withdraw(&st.records, &org, origin, &id, &who).await?))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AskArgs {
    /// A website campaign that is a draft, from list_web_campaigns.
    web_campaign_id: String,
    /// The email address of who should decide; empty for any owner or admin.
    #[serde(default)]
    reviewer: String,
    /// What they should know.
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct BackArgs {
    /// An `approvals` record that is pending.
    approval_id: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_approval_rules",
            "Whether members' answers to comments and direct messages wait for an owner or admin.",
            |c: ToolCall, _: Nothing| async move { Ok(json!(rules(&c.state.records, &c.org).await?)) },
        ),
        McpTool::write(
            "update_approval_rules",
            "Says whether members' answers to comments and direct messages wait for an owner or admin.",
            |c: ToolCall, r: Rules| async move {
                keep(&c.state.records, &c.org, &r, &c.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "submit_web_campaign_for_approval",
            "Sends a draft website campaign to the approval queue; approving it puts it on the website.",
            |c: ToolCall, a: AskArgs| async move {
                let (records, by) = (&c.state.records, &c.actor.email);
                let id = &a.web_campaign_id;
                crate::website::ask(records, &c.org, id, &a.reviewer, &a.note, by).await
            },
        ),
        McpTool::write(
            "withdraw_approval",
            "Takes back a request nobody decided yet: what it is about can be changed again.",
            |c: ToolCall, a: BackArgs| async move {
                let who = Viewer {
                    email: c.actor.email.clone(),
                    manager: true,
                };
                let origin = &c.state.cfg.public_origin;
                withdraw(&c.state.records, &c.org, origin, &a.approval_id, &who).await
            },
        ),
    ]
}
