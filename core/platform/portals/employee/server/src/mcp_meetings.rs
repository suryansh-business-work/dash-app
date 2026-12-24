//! MCP tools for meetings a note taker joined (see `mcp.rs`): the same rules as the Meetings page.

use super::{IdArgs, me};
use crate::meetings;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;

args!(KindArgs {
    /// general, sales, standup, interview or support; every kind when left out.
    #[serde(default)]
    kind: Option<String>,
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
    /// The work email of one of your own reports, when the meeting is about them; left out, it is about you.
    #[serde(default)]
    about: Option<String>,
});
args!(TickArgs {
    /// The meeting's id, from list_my_meetings.
    id: String,
    /// The number of the action item (its index in get_my_meeting).
    index: usize,
    /// True to tick it, false to take the tick back.
    done: bool,
});

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_my_meetings",
            "Meetings the note taker joined that are yours or about you or the people who report to you, newest first, \
             with the note takers you sent and what they were answered. Nobody else's meetings are shown.",
            |c: ToolCall, a: KindArgs| async move { meetings::list(&me(&c)?, a.kind.as_deref()).await },
        ),
        McpTool::read(
            "list_my_standups",
            "Your standup meetings with what was done, what comes next and what blocks, taken from the notes.",
            |c: ToolCall, _: super::NoArgs| async move {
                meetings::list(&me(&c)?, Some("standup")).await
            },
        ),
        McpTool::read(
            "get_my_meeting",
            "One meeting with its notes: summary, decisions, action items (with the number to tick them by), blockers and follow-ups.",
            |c: ToolCall, a: IdArgs| async move { meetings::page(&me(&c)?, &a.id).await },
        ),
        McpTool::write(
            "send_note_taker",
            "Sends the note taker to a Google Meet. It joins as a guest, listens and writes the notes; the answer \
             (booked, or why not) shows in list_my_meetings. Ask the person first, and never tick consent for them.",
            |c: ToolCall, a: SendArgs| async move {
                let input = meetings::SendInput {
                    title: Some(a.title),
                    meet_url: Some(a.meet_url),
                    scheduled_at: a.scheduled_at,
                    language: a.language,
                    kind: a.kind,
                    consent: Some(a.consent),
                    about: a.about,
                };
                meetings::send(&me(&c)?, &input).await
            },
        )
        .confirmed(),
        McpTool::write(
            "tick_meeting_action",
            "Ticks an action item of a meeting (or takes the tick back). Only the person it was given to, or whoever sent \
             the note taker, can.",
            |c: ToolCall, a: TickArgs| async move {
                meetings::tick(&me(&c)?, &a.id, a.index, a.done).await
            },
        ),
    ]
}
