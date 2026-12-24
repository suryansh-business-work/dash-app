//! The Meetings tab, the Note Taker page and "Already a member or customer": their routes under
//! `/api/o/{org}/crm/…` and their MCP tools. Every member of the organization works leads, so every member may ask
//! for a note taker, read the notes and keep them on a lead.

use super::meetings::{self, Filter, Keep, NoteTaker};
use super::notes::Author;
use super::people;
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get, post};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/crm/leads/{id}/meetings",
            get(lead_meetings).post(send_note_taker),
        )
        .route(
            "/o/{org}/crm/leads/{id}/meetings/{meeting}/keep",
            post(keep),
        )
        .route("/o/{org}/crm/meetings", get(list))
        .route("/o/{org}/crm/meetings/{meeting}", get(one))
        .route("/o/{org}/crm/meeting-requests/{request}", delete(dismiss))
        .route(
            "/o/{org}/crm/leads/{id}/people",
            get(lead_people).put(same_person),
        )
        .route("/o/{org}/crm/people", get(find_people))
}

async fn author(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Author> {
    let (user, access) = state.org(headers, org).await?;
    Ok(Author {
        manager: user.admin || matches!(access.role.as_str(), "owner" | "admin"),
        name: user.name,
        email: user.email,
    })
}

async fn lead_meetings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(meetings::of_lead(&state.records, &org, &id).await?))
}

async fn send_note_taker(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<NoteTaker>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        meetings::send(&state.records, &org, &id, &input, &who.email).await?,
    ))
}

async fn keep(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, meeting)): Path<(String, String, String)>,
    Json(input): Json<Keep>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        meetings::keep(&state.records, &org, &id, &meeting, &input, &who).await?,
    ))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Filter>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        meetings::list(&state.records, &org, &f, &who.email).await?,
    ))
}

async fn one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, meeting)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(meetings::get(&state.records, &org, &meeting).await?))
}

async fn dismiss(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, request)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        meetings::dismiss(&state.records, &org, &request).await?,
    ))
}

async fn lead_people(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(people::of_lead(&state.records, &org, &id).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Same {
    person: String,
    same: bool,
}

async fn same_person(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Same>,
) -> Res {
    let who = author(&state, &headers, &org).await?;
    Ok(Json(
        people::set_same(&state.records, &org, &id, &b.person, b.same, &who.email).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Find {
    q: String,
    limit: Option<i64>,
}

async fn find_people(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Find>,
) -> Res {
    author(&state, &headers, &org).await?;
    Ok(Json(
        people::search(&state.records, &org, &f.q, f.limit).await?,
    ))
}

/* ------------------------------------ MCP ------------------------------------ */

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeadId {
    /// The lead's id.
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeetingId {
    /// The meeting's id (from crm_lead_meetings or crm_list_meetings).
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestId {
    /// The request's id (an item with kind request).
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SendArgs {
    /// The lead the meeting is about.
    pub lead: String,
    #[serde(flatten)]
    pub note_taker: NoteTaker,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeepArgs {
    /// The lead the meeting is about.
    pub lead: String,
    /// The meeting's id.
    pub meeting: String,
    #[serde(flatten)]
    pub keep: Keep,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchPeople {
    /// Part of a name, an email address or a phone number (at least two letters).
    pub q: String,
    /// Up to 30 (default 30).
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SameArgs {
    /// The lead's id.
    pub lead: String,
    /// The person's key, from crm_search_known_people or crm_lead_known_people.
    pub person: String,
    /// True: the lead is this person. False: it is not (a wrong match is hidden).
    pub same: bool,
}

fn operator(call: &ToolCall) -> Author {
    Author {
        email: call.actor.email.clone(),
        name: "AI assistant (MCP)".into(),
        manager: true,
    }
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "crm_lead_meetings",
            "The meetings the Note Taker records about a lead, latest first (also the requests still waiting for an answer or refused, with the reason): title, status, when, who asked, notes status, whether the notes were reviewed, the notes themselves once reviewed (summary, decisions, action items with owner and due, follow-ups, blockers), what was already kept on the lead, and where to open the meeting in the AI portal. Counts per tab and how many finished meetings still need their notes reviewed.",
            |call: ToolCall, a: LeadId| async move { meetings::of_lead(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_list_meetings",
            "Every meeting linked to a lead, as the Note Taker page lists them: tab (bucket upcoming, live, completed or failed), words (q) in the title, the lead's name or who asked, one lead, notes (all, reviewed or pending), mine, page. With the count of every tab.",
            |call: ToolCall, a: Filter| async move {
                meetings::list(&call.state.records, &call.org, &a, &call.actor.email).await
            },
        ),
        McpTool::read(
            "crm_get_meeting_notes",
            "One meeting about a lead with its reviewed notes (summary, decisions, action items with owner and due, follow-ups, blockers; null until a person reviewed them in the Note Taker), its status, the lead and what was kept on the lead.",
            |call: ToolCall, a: MeetingId| async move { meetings::get(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::write(
            "crm_send_note_taker",
            "Asks the Note Taker (AI portal) to join a lead's Google Meet and write the notes. The request is answered later: look at crm_lead_meetings for waiting, accepted or the reason it was refused. consent must be true only when the user says everyone in the meeting was told it is recorded. Show the user the meeting and ask first.",
            |call: ToolCall, a: SendArgs| async move {
                meetings::send(&call.state.records, &call.org, &a.lead, &a.note_taker, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "crm_keep_meeting_notes",
            "Keeps what the user chose of a meeting's reviewed notes on the lead: note true saves them as a manual log, tasks makes a reminder of each listed action item (text exactly as in the notes, dueAt unless the notes name a date, assignedTo optional). Each is kept once. The lead's stage is never moved.",
            |call: ToolCall, a: KeepArgs| async move {
                meetings::keep(&call.state.records, &call.org, &a.lead, &a.meeting, &a.keep, &operator(&call)).await
            },
        ),
        McpTool::write(
            "crm_dismiss_note_taker_request",
            "Takes a note taker request that was refused, or has had no answer for ten minutes, off the lead's list.",
            |call: ToolCall, a: RequestId| async move { meetings::dismiss(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_lead_known_people",
            "The team members, members and customers a lead is the same person as: matched by its email addresses and phone numbers against what Admin, E-commerce and Laundry told the CRM, or said by hand. Also the matches somebody turned down.",
            |call: ToolCall, a: LeadId| async move { people::of_lead(&call.state.records, &call.org, &a.id).await },
        ),
        McpTool::read(
            "crm_search_known_people",
            "Searches the people other portals told the CRM about (team members, members, customers) by a part of their name, email address or phone number.",
            |call: ToolCall, a: SearchPeople| async move {
                people::search(&call.state.records, &call.org, &a.q, a.limit).await
            },
        ),
        McpTool::write(
            "crm_set_lead_same_person",
            "Says a lead is the same person as a known member or customer (same true), or that a match is wrong (same false). Answers the lead's people.",
            |call: ToolCall, a: SameArgs| async move {
                people::set_same(&call.state.records, &call.org, &a.lead, &a.person, a.same, &call.actor.email).await
            },
        ),
    ]
}
