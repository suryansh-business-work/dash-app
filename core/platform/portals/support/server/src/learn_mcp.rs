//! MCP tools of the Learning console: what a person may watch and how far they got (open to every member, who see only
//! what their audience allows), and the tools that arrange learnings (playlists, audience, chapters) for owners and
//! admins. They call the functions the pages call.

use crate::audience::{Chapter, Placement, Who};
use crate::learn::{self, Ask, ProgressInput};
use crate::playlists::{self, PlaylistInput};
use crate::routes;
use crate::team;
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct LearningArgs {
    /// The learning's id.
    learning: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ProgressArgs {
    /// The learning's id.
    learning: String,
    /// The second the person is at.
    #[serde(default)]
    position_sec: Option<f64>,
    /// true marks it finished, false not finished; leave out to let the position say.
    #[serde(default)]
    done: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
struct PlaylistArgs {
    /// The playlist's id; leave out to make a new one.
    #[serde(default)]
    playlist: Option<String>,
    #[serde(flatten)]
    input: PlaylistInput,
}

#[derive(Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields, default)]
struct TeamArgs {
    /// One colleague's email; leave out for everyone.
    email: String,
    /// The first day, YYYY-MM-DD; the last 30 days without days.
    from: String,
    /// The last day.
    to: String,
    /// A value of the Learning areas list; leave out for all.
    area: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PlaylistOnly {
    /// The playlist's id.
    playlist: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct OrderArgs {
    /// The playlist's id.
    playlist: String,
    /// The ids of its learnings, in the order they are watched. Learnings that were in it and are not named leave it.
    learnings: Vec<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct AudienceArgs {
    /// The learning's id.
    learning: String,
    #[serde(flatten)]
    placement: Placement,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ChaptersArgs {
    /// The learning's id.
    learning: String,
    /// Every chapter, in place of the ones it has; an empty list takes them off. At most 40, each a whole second from the
    /// start and a title of at most 80 characters.
    chapters: Vec<Chapter>,
}

/// Who is asking: the signed-in person, or the operator, who sees what a manager sees.
fn who_of(call: &ToolCall) -> Who {
    match &call.person {
        Some(p) => Who::of(&p.user, &p.access),
        None => Who::operator(&call.actor.email),
    }
}

/// Progress belongs to a person.
fn person_of(call: &ToolCall) -> ApiResult<Who> {
    if call.person.is_none() {
        return Err(routes::refuse(
            "Progress belongs to a person. Connect as a person to keep it.",
        ));
    }
    Ok(who_of(call))
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "support_learning_library",
            "The learning videos the person may watch, as the Learning console shows them: narrowed by words, topic, area, playlist, language and what they have watched (show: todo, started or done), with the filters, what they are in the middle of, what to watch next and how far they got in each.",
            |call: ToolCall, a: Ask| async move {
                learn::library(&call.state.records, &call.org, &who_of(&call), &a).await
            },
        )
        .for_members(),
        McpTool::read(
            "support_watch_learning",
            "One learning video to watch: where it plays, its chapters, subtitles and other languages, where the person stopped, and its playlist with the video before and after.",
            |call: ToolCall, a: LearningArgs| async move {
                learn::watch(&call.state.records, &call.org, &who_of(&call), &a.learning).await
            },
        )
        .for_members(),
        McpTool::write(
            "support_save_learning_progress",
            "Write down how far the person got in a learning video: the second they are at, and optionally that they finished it. From nine tenths on it counts as finished. The first save also counts a play and a view.",
            |call: ToolCall, a: ProgressArgs| async move {
                let who = person_of(&call)?;
                let input = ProgressInput { position_sec: a.position_sec, done: a.done };
                let p = learn::save_progress(&call.state.records, &call.org, &who, &a.learning, &input).await?;
                Ok(json!({ "progress": p }))
            },
        )
        .for_members(),
        McpTool::write(
            "support_restart_learning",
            "Start a learning video again: what the person watched of it is forgotten.",
            |call: ToolCall, a: LearningArgs| async move {
                let who = person_of(&call)?;
                learn::restart(&call.state.records, &call.org, &who, &a.learning).await
            },
        )
        .for_members(),
        McpTool::read(
            "support_team_training",
            "How the team is doing with the learning videos, for owners and admins: for each colleague the videos meant for them, how many are finished, the minutes watched, the active days and the streak. With an email, that one person: every video, how much of it was really played, and the minutes of each day.",
            |call: ToolCall, a: TeamArgs| async move {
                let (records, org) = (&call.state.records, &call.org);
                let ask = team::Ask { from: &a.from, to: &a.to, area: &a.area };
                if a.email.trim().is_empty() {
                    team::report(records, org, &ask).await
                } else {
                    team::one(records, org, a.email.trim(), &ask).await
                }
            },
        ),
        McpTool::read(
            "support_playlists",
            "Every playlist with its learnings in order, and the learnings that are in none.",
            |call: ToolCall, _: Nothing| async move {
                playlists::overview(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "support_save_playlist",
            "Make a playlist (leave out playlist) or change one: its name, a line about it, its area, its place among the playlists and whether the Learning console shows it.",
            |call: ToolCall, a: PlaylistArgs| async move {
                let made = playlists::save_playlist(
                    &call.state.records, &call.org, a.playlist.as_deref(), &a.input, &call.actor.email,
                )
                .await?;
                Ok(json!({ "playlist": made.json() }))
            },
        ),
        McpTool::write(
            "support_delete_playlist",
            "Delete a playlist. It has to be empty: take its learnings out first.",
            |call: ToolCall, a: PlaylistOnly| async move {
                playlists::delete_playlist(&call.state.records, &call.org, &a.playlist, &call.actor.email).await?;
                Ok(json!({ "deleted": true }))
            },
        )
        .confirmed(),
        McpTool::write(
            "support_order_playlist",
            "Put these learnings, in this order, in a playlist. Learnings that were in it and are not named leave it.",
            |call: ToolCall, a: OrderArgs| async move {
                playlists::order(&call.state.records, &call.org, &a.playlist, &a.learnings, &call.actor.email).await
            },
        ),
        McpTool::write(
            "support_set_learning_audience",
            "Say who may watch a learning (everyone, staff, customers, or chosen people and roles), which area it is about and which playlist it is in. What you leave out stays as it is. Other portals hear of it with support.learning-audience.updated.",
            |call: ToolCall, a: AudienceArgs| async move {
                let saved = routes::set_placement(
                    &call.state.records, &call.org, &a.learning, &a.placement, &call.actor.email,
                )
                .await?;
                Ok(json!({ "learning": routes::view(&saved) }))
            },
        ),
        McpTool::write(
            "support_set_learning_chapters",
            "Set the chapters of a learning video, in place of the ones it has: a whole second and a title each. The player lists them beside the video and jumps to them.",
            |call: ToolCall, a: ChaptersArgs| async move {
                let saved = routes::set_chapters(
                    &call.state.records, &call.org, &a.learning, &a.chapters, &call.actor.email,
                )
                .await?;
                Ok::<Value, _>(json!({ "learning": routes::view(&saved) }))
            },
        ),
    ]
}
