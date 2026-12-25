//! The routes and MCP tools of the team's meetings (see `meetings.rs`): every member of the portal reads and works
//! them, under `/api/o/{org}/tech/meetings`.

use crate::meetings::{self, SendInput};
use crate::routes::member;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/meetings";
    Router::new()
        .route(t, get(all).post(ask))
        .route(&format!("{t}/{{id}}"), get(one))
        .route(&format!("{t}/{{id}}/actions/{{index}}"), post(tick))
        .route(&format!("{t}/{{id}}/actions/{{index}}/issue"), post(issue))
}

#[derive(Deserialize)]
struct About {
    about: Option<String>,
}

#[derive(Deserialize)]
struct Ticked {
    done: bool,
}

async fn all(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<About>,
) -> ApiResult<Json<Value>> {
    member(&s, &headers, &org).await?;
    let found = meetings::list(&s.records, &org, q.about.as_deref()).await?;
    Ok(Json(found))
}

async fn ask(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SendInput>,
) -> ApiResult<Response> {
    let (user, _) = member(&s, &headers, &org).await?;
    let sent = meetings::send(&s.records, &org, &input, &user.email).await?;
    Ok((StatusCode::CREATED, Json(json!({ "request": sent }))).into_response())
}

async fn one(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&s, &headers, &org).await?;
    Ok(Json(meetings::page(&s.records, &org, &id).await?))
}

async fn tick(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id, index)): Path<(String, String, usize)>,
    Json(input): Json<Ticked>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&s, &headers, &org).await?;
    let page = meetings::tick(&s.records, &org, &id, index, input.done, &user.email).await?;
    Ok(Json(page))
}

async fn issue(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id, index)): Path<(String, String, usize)>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&s, &headers, &org).await?;
    let made = meetings::make_issue(&s.records, &org, &id, index, &user.email).await?;
    Ok(Json(made))
}

macro_rules! args {
    ($name:ident { $($(#[$doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$doc])* $field: $kind,)* }
    };
}

args!(ListArgs {
    /// An incident, release or issue as `module:id`, for the meetings about it; every meeting when left out.
    #[serde(default)]
    about: Option<String>,
});
args!(MeetingArgs {
    /// The meeting's id, from list_tech_meetings.
    id: String,
});
args!(ActionArgs {
    /// The meeting's id.
    id: String,
    /// The number of the action item (its index in get_tech_meeting).
    index: usize,
});
args!(TickArgs {
    /// The meeting's id.
    id: String,
    /// The number of the action item (its index in get_tech_meeting).
    index: usize,
    /// True to tick it, false to take the tick back.
    done: bool,
});
args!(AboutArgs {
    /// incidents, releases or issues.
    module: String,
    id: String,
});
args!(SendArgs {
    /// The meeting's name.
    title: String,
    /// A Google Meet link, like https://meet.google.com/abc-defg-hij.
    meet_url: String,
    /// When it starts, as an ISO date and time with its zone; left out, the note taker joins now.
    #[serde(default)]
    scheduled_at: Option<String>,
    /// auto, mixed, hi or en; the organization's default when left out.
    #[serde(default)]
    language: Option<String>,
    /// general, sales, standup, interview or support; general when left out.
    #[serde(default, rename = "use")]
    kind: Option<String>,
    /// True only when the person told you that everyone in the meeting was told it is recorded. Ask them.
    consent: bool,
    /// The incident, release or issue it is about; left out, it is a team meeting.
    #[serde(default)]
    about: Option<AboutArgs>,
});

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_tech_meetings",
            "The team's meetings the note taker joined, newest first, with the note takers asked for and their answers. \
             Give about as module:id (incidents, releases or issues) for the meetings about one record, such as an incident's post-mortem.",
            |c: ToolCall, a: ListArgs| async move {
                meetings::list(&c.state.records, &c.org, a.about.as_deref()).await
            },
        )
        .for_members(),
        McpTool::read(
            "get_tech_meeting",
            "One meeting with its notes: summary, decisions, action items (with the number to tick them by), blockers and follow-ups.",
            |c: ToolCall, a: MeetingArgs| async move {
                meetings::page(&c.state.records, &c.org, &a.id).await
            },
        )
        .for_members(),
        McpTool::write(
            "send_tech_note_taker",
            "Sends the note taker to a Google Meet of the team. It joins as a guest, listens and writes the notes; the answer \
             shows in list_tech_meetings. Ask the person first, and never tick consent for them.",
            |c: ToolCall, a: SendArgs| async move {
                let input = SendInput {
                    title: Some(a.title),
                    meet_url: Some(a.meet_url),
                    scheduled_at: a.scheduled_at,
                    language: a.language,
                    kind: a.kind,
                    consent: Some(a.consent),
                    about: a.about.map(|x| meetings::AboutInput { module: x.module, id: x.id }),
                };
                meetings::send(&c.state.records, &c.org, &input, &c.actor.email).await
            },
        )
        .confirmed()
        .for_members(),
        McpTool::write(
            "tick_tech_meeting_action",
            "Ticks an action item of a meeting, or takes the tick back.",
            |c: ToolCall, a: TickArgs| async move {
                let by = &c.actor.email;
                meetings::tick(&c.state.records, &c.org, &a.id, a.index, a.done, by).await
            },
        )
        .for_members(),
        McpTool::write(
            "make_issue_from_meeting_action",
            "Makes an issue (a to-do task) of an action item of a meeting. One item makes one issue.",
            |c: ToolCall, a: ActionArgs| async move {
                let by = &c.actor.email;
                meetings::make_issue(&c.state.records, &c.org, &a.id, a.index, by).await
            },
        )
        .for_members(),
    ]
}
